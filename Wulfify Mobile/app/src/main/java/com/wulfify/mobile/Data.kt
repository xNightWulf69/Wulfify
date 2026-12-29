package com.wulfify.mobile

import android.app.Application
import android.os.Build
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.UUID

// ---------------------------------------------------------------------------------------------
// Data model. Track keys: "jf:<serverId>:<itemId>", "sub:<serverId>:<itemId>", "loc:<mediaStoreId>".
// ---------------------------------------------------------------------------------------------

data class Server(
    val id: String,
    val kind: String, // "jellyfin" or "subsonic"
    var name: String,
    var url: String,
    var user: String,
    var pass: String,
    var token: String = "",
    var userId: String = "",
)

data class Track(
    val key: String,
    val title: String,
    val artist: String,
    val album: String,
    val albumArtist: String,
    val year: String,
    val release: String,
    val dur: Double,
    val added: Long,
    val folder: String,
    val coverId: String,
    val gain: Float,
) {
    val kind: String get() = key.substringBefore(':')
    val serverId: String get() = if (kind == "loc") "" else key.split(':', limit = 3).getOrElse(1) { "" }
    val itemId: String get() = if (kind == "loc") key.substringAfter(':') else key.split(':', limit = 3).getOrElse(2) { "" }
    val isRemote: Boolean get() = kind != "loc"
    val releaseYear: String get() = (release.ifBlank { year }).take(4)
    val source: String get() = when (kind) { "jf" -> "Jellyfin"; "sub" -> "Subsonic"; else -> "This phone" }
}

data class Playlist(
    val id: String,
    val name: String,
    val keys: List<String>,
    val remoteServer: String = "",
    val remoteId: String = "",
)

data class Settings(
    val skipSilence: Boolean = false,
    val fade: Boolean = false,
    val fadeSecs: Float = 6f,
    val normalize: Boolean = true,
    val noSplit: String = "Tyler, The Creator",
    val volume: Float = 1f,
    val shuffle: Boolean = false,
    val repeatOne: Boolean = false,
    val repeatAll: Boolean = false,
    val lyricsFont: Float = 24f,
    val discord: Boolean = false,
    val discordAppId: String = "",
    val discordImgbb: String = "",
    // A "Find on Spotify" button on the Discord status.
    val discordSpotify: Boolean = true,
    // When the playlist order last changed (ms) on any device; the newest order wins.
    val plOrderAt: Long = 0L,
)

fun trackToJson(t: Track) = JSONObject().apply {
    put("key", t.key); put("title", t.title); put("artist", t.artist); put("album", t.album)
    put("aa", t.albumArtist); put("year", t.year); put("rel", t.release); put("dur", t.dur)
    put("added", t.added); put("folder", t.folder); put("cover", t.coverId); put("gain", t.gain.toDouble())
}

fun trackFromJson(o: JSONObject) = Track(
    key = o.getString("key"), title = o.optString("title"), artist = o.optString("artist"),
    album = o.optString("album"), albumArtist = o.optString("aa"), year = o.optString("year"),
    release = o.optString("rel"), dur = o.optDouble("dur", 0.0), added = o.optLong("added", 0),
    folder = o.optString("folder"), coverId = o.optString("cover"), gain = o.optDouble("gain", 1.0).toFloat(),
)

private fun settingsToJson(s: Settings) = JSONObject().apply {
    put("skipSilence", s.skipSilence); put("fade", s.fade); put("fadeSecs", s.fadeSecs.toDouble())
    put("normalize", s.normalize); put("noSplit", s.noSplit); put("volume", s.volume.toDouble())
    put("shuffle", s.shuffle); put("repeatOne", s.repeatOne); put("repeatAll", s.repeatAll); put("lyricsFont", s.lyricsFont.toDouble())
    put("discord", s.discord); put("discordAppId", s.discordAppId); put("discordImgbb", s.discordImgbb); put("plOrderAt", s.plOrderAt); put("discordSpotify", s.discordSpotify)
}

private fun settingsFromJson(o: JSONObject): Settings {
    val d = Settings()
    return Settings(
        skipSilence = o.optBoolean("skipSilence", d.skipSilence), fade = o.optBoolean("fade", d.fade),
        fadeSecs = o.optDouble("fadeSecs", d.fadeSecs.toDouble()).toFloat(),
        normalize = o.optBoolean("normalize", d.normalize), noSplit = o.optString("noSplit", d.noSplit),
        volume = o.optDouble("volume", d.volume.toDouble()).toFloat(),
        shuffle = o.optBoolean("shuffle", d.shuffle), repeatOne = o.optBoolean("repeatOne", d.repeatOne), repeatAll = o.optBoolean("repeatAll", d.repeatAll),
        lyricsFont = o.optDouble("lyricsFont", d.lyricsFont.toDouble()).toFloat(),
        discord = o.optBoolean("discord", d.discord),
        discordAppId = o.optString("discordAppId", d.discordAppId),
        discordImgbb = o.optString("discordImgbb", d.discordImgbb),
        plOrderAt = o.optLong("plOrderAt", d.plOrderAt),
        discordSpotify = o.optBoolean("discordSpotify", d.discordSpotify),
    )
}

// ---------------------------------------------------------------------------------------------
// Store: everything that is saved on the phone. Fields are Compose state so screens update.
// ---------------------------------------------------------------------------------------------

object Store {
    lateinit var app: Application
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    var servers by mutableStateOf(listOf<Server>())
    var tracks by mutableStateOf(listOf<Track>())
    var playlists by mutableStateOf(listOf<Playlist>())
    var liked by mutableStateOf(mapOf<String, Long>())
    var artistImages by mutableStateOf(mapOf<String, String>())
    var settings by mutableStateOf(Settings())
    var downloaded by mutableStateOf(setOf<String>())
    var offsets by mutableStateOf(mapOf<String, Double>())

    var deviceId = ""
    var deviceName = ""

    private var saveJob: Job? = null
    private val dir: File get() = app.filesDir

    fun init(application: Application) {
        app = application
        val idFile = File(dir, "device_id.txt")
        deviceId = runCatching { idFile.readText().trim() }.getOrDefault("")
        if (deviceId.length < 8) {
            deviceId = "wulfify-m-" + UUID.randomUUID().toString().replace("-", "").take(12)
            runCatching { idFile.writeText(deviceId) }
        }
        val model = Build.MODEL?.takeIf { it.isNotBlank() } ?: "Phone"
        deviceName = "Wulfify ($model)"
        runCatching {
            servers = JSONArray(File(dir, "servers.json").readText()).let { a ->
                (0 until a.length()).map { i ->
                    val o = a.getJSONObject(i)
                    Server(o.getString("id"), o.optString("kind", "jellyfin"), o.optString("name"), o.optString("url"),
                        o.optString("user"), o.optString("pass"), o.optString("token"), o.optString("userId"))
                }
            }
        }
        runCatching {
            val o = JSONObject(File(dir, "library.json").readText())
            tracks = o.getJSONArray("tracks").let { a -> (0 until a.length()).map { trackFromJson(a.getJSONObject(it)) } }
            playlists = o.optJSONArray("playlists")?.let { a ->
                (0 until a.length()).map { i ->
                    val p = a.getJSONObject(i)
                    val k = p.getJSONArray("keys")
                    Playlist(p.getString("id"), p.optString("name"), (0 until k.length()).map { k.getString(it) },
                        p.optString("rs"), p.optString("rid"))
                }
            } ?: emptyList()
            liked = o.optJSONObject("liked")?.let { l -> l.keys().asSequence().associateWith { l.optLong(it) } } ?: emptyMap()
        }
        runCatching { settings = settingsFromJson(JSONObject(File(dir, "settings.json").readText())) }
        runCatching {
            val o = JSONObject(File(dir, "artist_images.json").readText())
            artistImages = o.keys().asSequence().associateWith { o.getString(it) }.filter { File(it.value).exists() }
        }
        runCatching {
            val o = JSONObject(File(dir, "offsets.json").readText())
            offsets = o.keys().asSequence().associateWith { o.getDouble(it) }
        }
        downloaded = Downloads.scan()
        com.wulfify.mobile.ui.Style.init(dir)
    }

    // Writes everything to disk shortly after the last change.
    fun saveLater() {
        saveJob?.cancel()
        saveJob = scope.launch {
            delay(600)
            val snapshot = SaveSnapshot(servers, tracks, playlists, liked, artistImages, settings, offsets)
            launch(Dispatchers.IO) { writeAll(snapshot) }
        }
    }

    private class SaveSnapshot(
        val servers: List<Server>, val tracks: List<Track>, val playlists: List<Playlist>, val liked: Map<String, Long>,
        val images: Map<String, String>, val settings: Settings, val offsets: Map<String, Double>,
    )

    private fun writeAll(s: SaveSnapshot) {
        runCatching {
            File(dir, "servers.json").writeText(JSONArray().apply {
                s.servers.forEach { v ->
                    put(JSONObject().put("id", v.id).put("kind", v.kind).put("name", v.name).put("url", v.url)
                        .put("user", v.user).put("pass", v.pass).put("token", v.token).put("userId", v.userId))
                }
            }.toString())
            File(dir, "library.json").writeText(JSONObject().apply {
                put("tracks", JSONArray().apply { s.tracks.forEach { put(trackToJson(it)) } })
                put("playlists", JSONArray().apply {
                    s.playlists.forEach { p ->
                        put(JSONObject().put("id", p.id).put("name", p.name).put("keys", JSONArray(p.keys))
                            .put("rs", p.remoteServer).put("rid", p.remoteId))
                    }
                })
                put("liked", JSONObject().apply { s.liked.forEach { (k, v) -> put(k, v) } })
            }.toString())
            File(dir, "settings.json").writeText(settingsToJson(s.settings).toString())
            File(dir, "artist_images.json").writeText(JSONObject().apply { s.images.forEach { (k, v) -> put(k, v) } }.toString())
            File(dir, "offsets.json").writeText(JSONObject().apply { s.offsets.forEach { (k, v) -> put(k, v) } }.toString())
        }
    }

    fun updateSettings(f: (Settings) -> Settings) {
        settings = f(settings)
        saveLater()
        Engine.applySettings()
    }

    fun nowSecs(): Long = System.currentTimeMillis() / 1000

    fun trackByKey(): Map<String, Track> = tracks.associateBy { it.key }

    fun server(id: String): Server? = servers.firstOrNull { it.id == id }

    fun firstJellyfin(): Server? = servers.firstOrNull { it.kind == "jellyfin" }

    // Replaces every track of one source (a server or the phone) and keeps the "date added" of known tracks.
    fun replaceTracks(prefix: String, fresh: List<Track>) {
        val old = tracks.filter { it.key.startsWith(prefix) }.associateBy { it.key }
        val now = nowSecs()
        val merged = fresh.map { t ->
            val was = old[t.key]
            // While Jellyfin reads a file again (after its details changed) it has no length for a moment.
            t.copy(added = was?.added?.takeIf { it > 0 } ?: now, dur = if (t.dur > 0.5) t.dur else was?.dur ?: t.dur)
        }
        val freshKeys = merged.map { it.key }.toSet()
        tracks = tracks.filterNot { it.key.startsWith(prefix) } + merged
        // Drop references to tracks that no longer exist on that source.
        playlists = playlists.map { p -> p.copy(keys = p.keys.filter { !it.startsWith(prefix) || it in freshKeys }) }
        liked = liked.filterKeys { !it.startsWith(prefix) || it in freshKeys }
        saveLater()
    }

    fun removeServer(id: String) {
        servers = servers.filter { it.id != id }
        val kinds = listOf("jf:$id:", "sub:$id:")
        tracks = tracks.filterNot { t -> kinds.any { t.key.startsWith(it) } }
        playlists = playlists.filterNot { it.remoteServer == id }
            .map { p -> p.copy(keys = p.keys.filterNot { k -> kinds.any { k.startsWith(it) } }) }
        liked = liked.filterKeys { k -> kinds.none { k.startsWith(it) } }
        saveLater()
    }

    // ---- liked songs ----
    fun isLiked(key: String) = liked.containsKey(key)
    fun toggleLike(key: String) {
        liked = if (liked.containsKey(key)) liked - key else liked + (key to nowSecs())
        saveLater()
        if (key.startsWith("jf:")) PlaylistSync.push(PlaylistSync.Op.Fav(key, liked.containsKey(key)))
    }

    // ---- playlists ----
    fun playlist(id: String) = playlists.firstOrNull { it.id == id }

    fun createPlaylist(name: String, keys: List<String>): Playlist {
        val p = Playlist(UUID.randomUUID().toString(), name.ifBlank { "New playlist" }, keys.distinct())
        playlists = playlists + p
        saveLater()
        PlaylistSync.push(PlaylistSync.Op.Create(p.id))
        return p
    }

    fun addToPlaylist(id: String, keys: List<String>) {
        val p = playlist(id) ?: return
        val add = keys.filter { it !in p.keys }.distinct()
        if (add.isEmpty()) return
        playlists = playlists.map { if (it.id == id) it.copy(keys = it.keys + add) else it }
        saveLater()
        PlaylistSync.push(PlaylistSync.Op.Add(id, add))
    }

    fun removeFromPlaylist(id: String, keys: Set<String>) {
        val p = playlist(id) ?: return
        playlists = playlists.map { if (it.id == id) it.copy(keys = it.keys.filter { k -> k !in keys }) else it }
        saveLater()
        PlaylistSync.push(PlaylistSync.Op.Remove(id, p.remoteServer, p.remoteId, keys.toList()))
    }

    fun renamePlaylist(id: String, name: String) {
        if (name.isBlank()) return
        playlists = playlists.map { if (it.id == id) it.copy(name = name.trim()) else it }
        saveLater()
        PlaylistSync.push(PlaylistSync.Op.Rename(id, name.trim()))
    }

    // ---- playlist order (shared with the PC through the server: "pl|order" = time, then one key per line) ----
    fun playlistKey(p: Playlist) = if (p.remoteId.isNotEmpty()) p.remoteId else "n:" + p.name.lowercase()

    // True while a playlist is being dragged, so an order arriving from the PC doesn't move it mid-drag.
    var reordering = false

    fun movePlaylist(from: Int, to: Int) {
        if (from !in playlists.indices || to !in playlists.indices || from == to) return
        val l = playlists.toMutableList()
        l.add(to, l.removeAt(from))
        playlists = l
    }

    fun playlistOrderChanged() {
        val at = System.currentTimeMillis()
        updateSettings { it.copy(plOrderAt = at) }
        saveLater()
        val v = (listOf(at.toString()) + playlists.map { playlistKey(it) }).joinToString("\n")
        val s = firstJellyfin() ?: return
        scope.launch(Dispatchers.IO) {
            runCatching { JF.setSharedPref(s, "pl|order", v); JF.pingOthers(s, "offsets") }
        }
    }

    // Puts the playlists in the order another device saved, if it is newer. Playlists that device doesn't
    // know keep their place; the others fill the remaining places in that order.
    fun applyPlaylistOrder(v: String) {
        val lines = v.split('\n')
        val at = lines.firstOrNull()?.trim()?.toLongOrNull() ?: return
        if (at <= settings.plOrderAt || reordering) return
        val pos = lines.drop(1).filter { it.isNotEmpty() }.withIndex().associate { it.value to it.index }
        val slots = playlists.indices.filter { playlistKey(playlists[it]) in pos }
        val known = slots.map { playlists[it] }.sortedBy { pos[playlistKey(it)] ?: Int.MAX_VALUE }
        val l = playlists.toMutableList()
        slots.forEachIndexed { n, slot -> l[slot] = known[n] }
        if (l != playlists) playlists = l
        updateSettings { it.copy(plOrderAt = at) }
        saveLater()
    }

    fun deletePlaylist(id: String) {
        val p = playlist(id) ?: return
        playlists = playlists.filter { it.id != id }
        saveLater()
        PlaylistSync.push(PlaylistSync.Op.Delete(p.remoteServer, p.remoteId))
    }
}
