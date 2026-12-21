package com.wulfify.mobile

import android.content.Context
import android.content.ContentUris
import android.media.MediaMetadataRetriever
import java.io.File
import android.os.Build
import android.provider.MediaStore
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.UUID

// Library syncing: Jellyfin / Subsonic servers and music stored on the phone.
object Library {
    var syncing by mutableStateOf(setOf<String>())
    var messages by mutableStateOf(mapOf<String, Pair<String, Boolean>>()) // server id -> (text, is error)

    fun prefix(s: Server) = (if (s.kind == "jellyfin") "jf:" else "sub:") + s.id + ":"

    fun startBackgroundWork() {
        Store.scope.launch {
            delay(800)
            Store.servers.forEach { sync(it, quiet = true) }
            while (true) {
                delay(300_000)
                Store.firstJellyfin()?.let { s ->
                    withContext(Dispatchers.IO) { runCatching { PlaylistSync.pull(s) } }
                }
            }
        }
    }

    // Another device (or the Jellyfin page) changed likes or playlists: look again right away.
    fun onDataChanged(all: Boolean) {
        val s = Store.firstJellyfin() ?: return
        if (all) { syncSoon(); return }
        Store.scope.launch {
            repeat(4) {
                if (PlaylistSync.busy > 0) delay(1500) else return@repeat
            }
            withContext(Dispatchers.IO) { runCatching { if (all) PlaylistSync.pull(s) else PlaylistSync.pullFavsOnly(s) } }
        }
    }

    // Songs were added, changed or removed on the server: sync the song list quietly 20 seconds after the
    // last change (Jellyfin sends several while it scans), same as the desktop app.
    private var syncAt = 0L
    private var syncWaiting = false

    private fun syncSoon() {
        syncAt = System.currentTimeMillis() + 20_000
        if (syncWaiting) return
        syncWaiting = true
        Store.scope.launch {
            while (System.currentTimeMillis() < syncAt) delay(1000)
            syncWaiting = false
            Store.servers.filter { it.kind == "jellyfin" }.forEach { sync(it, quiet = true) }
        }
    }

    // Another device changed a lyric timing offset.
    fun onOffsetsChanged() {
        val s = Store.firstJellyfin() ?: return
        Store.scope.launch { withContext(Dispatchers.IO) { runCatching { PlaylistSync.pullOffsets(s) } } }
    }

    fun sync(s: Server, quiet: Boolean = false) {
        if (s.id in syncing) return
        syncing = syncing + s.id
        messages = messages - s.id
        if (!quiet) Engine.toast("Syncing ${s.name}...")
        Store.scope.launch {
            try {
                val tracks = withContext(Dispatchers.IO) {
                    if (s.kind == "jellyfin") JF.syncTracks(s) else Sub.syncTracks(s)
                }
                Store.replaceTracks(prefix(s), tracks)
                Downloads.refresh()
                Downloads.fillCovers()
                messages = messages + (s.id to ("Synced ${tracks.size} track(s)" to false))
                if (!quiet) Engine.toast("Synced ${tracks.size} track(s) from ${s.name}")
                if (s.kind == "jellyfin") {
                    Sync.ensureStarted()
                    withContext(Dispatchers.IO) { runCatching { PlaylistSync.pull(s) } }
                }
                ArtistImages.refresh(false)
            } catch (e: Exception) {
                val msg = "Sync failed: ${e.message?.take(120)}"
                messages = messages + (s.id to (msg to true))
                if (!quiet) Engine.toast(msg)
            } finally {
                syncing = syncing - s.id
            }
        }
    }

    // Adds a server after checking that the login works.
    suspend fun addServer(kind: String, name: String, url: String, user: String, pass: String): String? {
        val s = Server(UUID.randomUUID().toString().replace("-", "").take(10), kind, name.ifBlank { url }, normUrl(url), user.trim(), pass)
        return try {
            withContext(Dispatchers.IO) { if (kind == "jellyfin") JF.login(s) else Sub.json(s, "ping") }
            Store.servers = Store.servers + s
            Store.saveLater()
            sync(s)
            null
        } catch (e: Exception) {
            e.message ?: "Could not connect"
        }
    }

    fun removeServer(id: String) {
        val wasJf = Store.server(id)?.kind == "jellyfin"
        Store.removeServer(id)
        Downloads.refresh()
        if (wasJf) Sync.ensureStarted()
    }

    // ---- music stored on the phone: every folder is an album ----
    suspend fun importLocal(ctx: Context): Int {
        val list = withContext(Dispatchers.IO) { queryLocal(ctx) }
        Store.replaceTracks("loc:", list)
        return list.size
    }

    // cover.png (or similar) in the folder wins, then the picture embedded in the first song of the folder.
    private fun folderCover(ctx: Context, dir: File, folder: String, dataDir: String, sample: android.net.Uri): String {
        val out = File(dir, md5Hex(folder) + ".img")
        if (dataDir.isNotEmpty()) {
            for (n in listOf("cover.png", "cover.jpg", "cover.jpeg", "folder.jpg", "folder.png", "front.jpg", "front.png")) {
                val f = File(dataDir, n)
                if (runCatching { f.canRead() && f.length() > 0 }.getOrDefault(false) && runCatching { f.copyTo(out, true) }.isSuccess) return out.absolutePath
            }
        }
        val pic = runCatching {
            val r = MediaMetadataRetriever()
            try { r.setDataSource(ctx, sample); r.embeddedPicture } finally { r.release() }
        }.getOrNull()
        if (pic != null && pic.size > 200 && runCatching { out.writeBytes(pic) }.isSuccess) return out.absolutePath
        return ""
    }

    private fun queryLocal(ctx: Context): List<Track> {
        val out = ArrayList<Track>()
        val uri = MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
        val cols = mutableListOf(
            MediaStore.Audio.Media._ID, MediaStore.Audio.Media.TITLE, MediaStore.Audio.Media.ARTIST,
            MediaStore.Audio.Media.ALBUM_ID, MediaStore.Audio.Media.DURATION, MediaStore.Audio.Media.DATE_ADDED,
            MediaStore.Audio.Media.YEAR,
        )
        val pathCol = if (Build.VERSION.SDK_INT >= 29) MediaStore.Audio.Media.RELATIVE_PATH else MediaStore.Audio.Media.DATA
        cols.add(pathCol)
        if (pathCol != MediaStore.Audio.Media.DATA) cols.add(MediaStore.Audio.Media.DATA)
        val covers = HashMap<String, String>()
        val coverDir = File(ctx.filesDir, "local_covers").also { it.deleteRecursively(); it.mkdirs() }
        ctx.contentResolver.query(uri, cols.toTypedArray(), "${MediaStore.Audio.Media.IS_MUSIC} != 0", null, null)?.use { c ->
            val iId = c.getColumnIndexOrThrow(MediaStore.Audio.Media._ID)
            val iTitle = c.getColumnIndexOrThrow(MediaStore.Audio.Media.TITLE)
            val iArtist = c.getColumnIndexOrThrow(MediaStore.Audio.Media.ARTIST)
            val iAlbumId = c.getColumnIndexOrThrow(MediaStore.Audio.Media.ALBUM_ID)
            val iDur = c.getColumnIndexOrThrow(MediaStore.Audio.Media.DURATION)
            val iAdded = c.getColumnIndexOrThrow(MediaStore.Audio.Media.DATE_ADDED)
            val iYear = c.getColumnIndexOrThrow(MediaStore.Audio.Media.YEAR)
            val iPath = c.getColumnIndexOrThrow(pathCol)
            val iData = c.getColumnIndexOrThrow(MediaStore.Audio.Media.DATA)
            while (c.moveToNext()) {
                var folder = c.getString(iPath) ?: ""
                if (Build.VERSION.SDK_INT < 29) folder = folder.substringBeforeLast('/')
                folder = folder.trim('/')
                val albumName = folder.substringAfterLast('/').ifEmpty { "Music" }
                val artist = c.getString(iArtist)?.takeIf { it != "<unknown>" } ?: "Unknown artist"
                val id = c.getLong(iId)
                val dataDir = (c.getString(iData) ?: "").substringBeforeLast('/', "")
                val cover = covers.getOrPut(folder) {
                    folderCover(ctx, coverDir, folder, dataDir, ContentUris.withAppendedId(uri, id))
                }
                out.add(Track(
                    key = "loc:$id", title = c.getString(iTitle) ?: "Unknown track", artist = artist,
                    album = albumName, albumArtist = "", year = c.getInt(iYear).takeIf { it > 0 }?.toString() ?: "", release = "",
                    dur = c.getLong(iDur) / 1000.0, added = c.getLong(iAdded), folder = folder.lowercase(),
                    coverId = cover.ifEmpty { "album:" + c.getLong(iAlbumId) }, gain = 1f,
                ))
            }
        }
        return out
    }
}
