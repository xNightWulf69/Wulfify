package com.wulfify.mobile

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest
import java.util.UUID
import java.util.concurrent.TimeUnit

class ApiError(val code: Int, msg: String) : Exception(msg)

object Http {
    val client: OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(8, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .writeTimeout(20, TimeUnit.SECONDS)
        .build()
    val jsonType = "application/json; charset=utf-8".toMediaType()

    fun getText(url: String, headers: Map<String, String> = emptyMap()): String? = runCatching {
        val b = Request.Builder().url(url)
        headers.forEach { (k, v) -> b.header(k, v) }
        client.newCall(b.build()).execute().use { r -> if (r.isSuccessful) r.body?.string() else null }
    }.getOrNull()

    fun getBytes(url: String, max: Long = 20_000_000): ByteArray? = runCatching {
        client.newCall(Request.Builder().url(url).build()).execute().use { r ->
            if (!r.isSuccessful) null else {
                val b = r.body?.bytes()
                if (b != null && b.size.toLong() <= max) b else null
            }
        }
    }.getOrNull()
}

fun md5Hex(s: String): String =
    MessageDigest.getInstance("MD5").digest(s.toByteArray()).joinToString("") { "%02x".format(it) }

fun normUrl(u: String): String {
    var s = u.trim().trimEnd('/')
    if (!s.startsWith("http://") && !s.startsWith("https://")) s = "http://$s"
    return s
}

// ---------------------------------------------------------------------------------------------
// Jellyfin
// ---------------------------------------------------------------------------------------------

class RemotePl(val id: String, val name: String, val itemIds: List<String>)

object JF {
    private fun safe(s: String) = s.filter { it.code in 32..126 && it != '"' }

    // Jellyfin 12 only accepts the standard Authorization header (not X-Emby-Authorization).
    fun authHeader(token: String): String {
        val base = "MediaBrowser Client=\"Wulfify\", Device=\"${safe(Store.deviceName)}\", DeviceId=\"${safe(Store.deviceId)}\", Version=\"0.3.0\""
        return if (token.isEmpty()) base else "$base, Token=\"${safe(token)}\""
    }

    fun raw(
        s: Server, method: String, path: String, query: List<Pair<String, String>> = emptyList(),
        body: String? = null, retry: Boolean = true,
    ): String {
        if (s.token.isEmpty() && path != "/Users/AuthenticateByName") synchronized(loginLock) { if (s.token.isEmpty()) login(s) }
        val used = s.token
        val ub: HttpUrl.Builder = (s.url + path).toHttpUrl().newBuilder()
        query.forEach { ub.addQueryParameter(it.first, it.second) }
        val rb = when {
            body != null -> body.toRequestBody(Http.jsonType)
            method == "GET" || method == "DELETE" -> null
            else -> "".toRequestBody(null)
        }
        val req = Request.Builder().url(ub.build()).header("Authorization", authHeader(s.token)).method(method, rb).build()
        Http.client.newCall(req).execute().use { r ->
            if (r.code == 401 && retry && path != "/Users/AuthenticateByName") {
                // Every login replaces the device's token. If another thread already logged in, just use its token.
                synchronized(loginLock) { if (s.token == used) login(s) }
                return raw(s, method, path, query, body, false)
            }
            val text = r.body?.string() ?: ""
            if (!r.isSuccessful) throw ApiError(r.code, "HTTP ${r.code} ${text.take(200)}")
            return text
        }
    }

    private val loginLock = Any()

    fun login(s: Server) = synchronized(loginLock) { loginInner(s) }

    private fun loginInner(s: Server) {
        val body = JSONObject().put("Username", s.user).put("Pw", s.pass).toString()
        s.token = ""
        val text = raw(s, "POST", "/Users/AuthenticateByName", body = body, retry = false)
        val o = JSONObject(text)
        s.token = o.getString("AccessToken")
        s.userId = o.getJSONObject("User").getString("Id")
        Store.saveLater()
    }

    private fun str(o: JSONObject, k: String) = if (o.isNull(k)) "" else o.optString(k, "")

    fun syncTracks(s: Server, progress: (Int) -> Unit = {}): List<Track> {
        if (s.token.isEmpty()) login(s)
        val out = ArrayList<Track>()
        var start = 0
        while (true) {
            val v = JSONObject(raw(s, "GET", "/Items", listOf(
                "userId" to s.userId, "IncludeItemTypes" to "Audio", "Recursive" to "true", "Fields" to "Path",
                "StartIndex" to "$start", "Limit" to "500",
            )))
            val items = v.optJSONArray("Items") ?: JSONArray()
            val n = items.length()
            for (i in 0 until n) {
                val it = items.getJSONObject(i)
                val id = str(it, "Id")
                if (id.isEmpty()) continue
                val arts = it.optJSONArray("Artists")
                val artist = (0 until (arts?.length() ?: 0)).map { j -> arts!!.getString(j) }.joinToString(", ")
                    .ifEmpty { str(it, "AlbumArtist") }
                val albumId = str(it, "AlbumId")
                val cover = when {
                    albumId.isNotEmpty() && it.has("AlbumPrimaryImageTag") && !it.isNull("AlbumPrimaryImageTag") -> albumId
                    it.optJSONObject("ImageTags")?.has("Primary") == true -> id
                    else -> ""
                }
                val gainDb = if (it.has("NormalizationGain") && !it.isNull("NormalizationGain")) it.optDouble("NormalizationGain", 0.0) else 0.0
                out.add(Track(
                    key = "jf:${s.id}:$id", title = str(it, "Name"), artist = artist, album = str(it, "Album"),
                    albumArtist = str(it, "AlbumArtist"), year = if (it.has("ProductionYear")) it.optInt("ProductionYear").toString() else "",
                    release = str(it, "PremiereDate").take(10), dur = it.optDouble("RunTimeTicks", 0.0) / 10_000_000.0,
                    added = 0, folder = str(it, "Path").trimEnd('/', '\\').let { p -> val i = maxOf(p.lastIndexOf('/'), p.lastIndexOf('\\')); if (i > 0) p.substring(0, i) else "" }, coverId = cover, gain = Math.pow(10.0, gainDb / 20.0).toFloat(),
                ))
            }
            val total = v.optInt("TotalRecordCount", 0)
            start += n
            progress(out.size)
            if (n == 0 || start >= total) break
        }
        return out
    }

    // ---- playlists ----
    fun playlistItemIds(s: Server, plId: String): List<String> = entries(s, plId).map { it.first }

    // (item id, playlist entry id) for every entry
    fun entries(s: Server, plId: String): List<Pair<String, String>> {
        val out = ArrayList<Pair<String, String>>()
        var start = 0
        while (true) {
            val v = JSONObject(raw(s, "GET", "/Playlists/$plId/Items", listOf("userId" to s.userId, "StartIndex" to "$start", "Limit" to "500")))
            val items = v.optJSONArray("Items") ?: JSONArray()
            for (i in 0 until items.length()) {
                val o = items.getJSONObject(i)
                out.add(str(o, "Id") to str(o, "PlaylistItemId"))
            }
            start += items.length()
            if (items.length() == 0 || start >= v.optInt("TotalRecordCount", 0)) break
        }
        return out
    }

    fun playlists(s: Server): List<RemotePl> {
        val v = JSONObject(raw(s, "GET", "/Items", listOf("userId" to s.userId, "IncludeItemTypes" to "Playlist", "Recursive" to "true")))
        val items = v.optJSONArray("Items") ?: JSONArray()
        return (0 until items.length()).map { i ->
            val o = items.getJSONObject(i)
            val id = str(o, "Id")
            RemotePl(id, str(o, "Name"), runCatching { playlistItemIds(s, id) }.getOrDefault(emptyList()))
        }
    }

    fun createPlaylist(s: Server, name: String, ids: List<String>): String {
        val body = JSONObject().put("Name", name).put("Ids", JSONArray(ids)).put("UserId", s.userId).put("MediaType", "Audio").toString()
        return JSONObject(raw(s, "POST", "/Playlists", body = body)).getString("Id")
    }

    fun addToPlaylist(s: Server, plId: String, ids: List<String>) {
        raw(s, "POST", "/Playlists/$plId/Items", listOf("ids" to ids.joinToString(","), "userId" to s.userId))
    }

    fun removeFromPlaylist(s: Server, plId: String, entryIds: List<String>) {
        raw(s, "DELETE", "/Playlists/$plId/Items", listOf("entryIds" to entryIds.joinToString(",")))
    }

    fun renamePlaylist(s: Server, plId: String, name: String) {
        raw(s, "POST", "/Playlists/$plId", body = JSONObject().put("Name", name).toString())
    }

    fun deletePlaylist(s: Server, plId: String) {
        raw(s, "DELETE", "/Items/$plId")
    }

    // Ids of the songs this user has marked as a favourite on the server.
    fun favorites(s: Server): Set<String> {
        val v = JSONObject(raw(s, "GET", "/Items", listOf(
            "userId" to s.userId, "IncludeItemTypes" to "Audio", "Recursive" to "true",
            "Filters" to "IsFavorite", "Limit" to "20000",
        )))
        val items = v.optJSONArray("Items") ?: JSONArray()
        return (0 until items.length()).map { str(items.getJSONObject(it), "Id") }.filter { it.isNotEmpty() }.toSet()
    }

    // Lyric timing offsets live in the user's display preferences on the server, so every device sees the same ones.
    private const val OFFSETS_ID = "wulfify-lyrics"

    private fun offsetsDoc(s: Server): JSONObject =
        JSONObject(raw(s, "GET", "/DisplayPreferences/$OFFSETS_ID", listOf("userId" to s.userId, "client" to "wulfify")))

    // A device's plays for one year (Your Wrapped across devices, see PlaySync.kt).
    private fun playsId(dev: String, year: Int) = "wulfify-plays-" + dev.filter { it.isLetterOrDigit() || it == '-' || it == '_' } + "-" + year

    fun getPlays(s: Server, dev: String, year: Int): String = getText(s, playsId(dev, year))

    fun putPlays(s: Server, dev: String, year: Int, body: String) = putText(s, playsId(dev, year), body)

    // One text in a preferences record of its own.
    fun getText(s: Server, id: String): String {
        val doc = JSONObject(raw(s, "GET", "/DisplayPreferences/$id", listOf("userId" to s.userId, "client" to "wulfify")))
        return doc.optJSONObject("CustomPrefs")?.optString("p") ?: ""
    }

    fun putText(s: Server, id: String, body: String) {
        val doc = JSONObject().put("Id", id).put("Client", "wulfify").put("CustomPrefs", JSONObject().put("p", body))
        raw(s, "POST", "/DisplayPreferences/$id", listOf("userId" to s.userId, "client" to "wulfify"), body = doc.toString())
    }

    // The whole shared preferences of this user (lyric offsets, and the PC's Discord settings as dc|...).
    fun sharedPrefs(s: Server): JSONObject = offsetsDoc(s).optJSONObject("CustomPrefs") ?: JSONObject()

    fun setSharedPref(s: Server, key: String, v: String) {
        val doc = offsetsDoc(s)
        val prefs = doc.optJSONObject("CustomPrefs") ?: JSONObject().also { doc.put("CustomPrefs", it) }
        if (prefs.optString(key) == v) return
        prefs.put(key, v)
        doc.put("Id", OFFSETS_ID); doc.put("Client", "wulfify")
        raw(s, "POST", "/DisplayPreferences/$OFFSETS_ID", listOf("userId" to s.userId, "client" to "wulfify"), body = doc.toString())
    }

    fun offsets(s: Server): Map<String, Double> {
        val prefs = offsetsDoc(s).optJSONObject("CustomPrefs") ?: return emptyMap()
        val out = HashMap<String, Double>()
        for (k in prefs.keys()) if (k.startsWith("lo|")) prefs.optString(k).toDoubleOrNull()?.let { out[k] = it }
        return out
    }

    fun setOffset(s: Server, key: String, v: Double) {
        val doc = offsetsDoc(s)
        val prefs = doc.optJSONObject("CustomPrefs") ?: JSONObject().also { doc.put("CustomPrefs", it) }
        prefs.put(key, "%.1f".format(java.util.Locale.US, v))
        doc.put("Id", OFFSETS_ID); doc.put("Client", "wulfify")
        raw(s, "POST", "/DisplayPreferences/$OFFSETS_ID", listOf("userId" to s.userId, "client" to "wulfify"), body = doc.toString())
    }

    // Tells the other Wulfify devices on this account to look at likes / playlists again, so a change
    // shows up there at once. Other apps (the Jellyfin web page, for example) are left alone.
    fun pingOthers(s: Server, text: String, header: String = "wulfify-sync") {
        val list = runCatching { JSONArray(raw(s, "GET", "/Sessions", listOf("ControllableByUserId" to s.userId))) }.getOrNull() ?: return
        for (i in 0 until list.length()) {
            val o = list.getJSONObject(i)
            if (o.optString("Client") != "Wulfify" || o.optString("DeviceId") == Store.deviceId) continue
            val id = o.optString("Id")
            if (id.isEmpty()) continue
            val body = JSONObject().put("Header", header).put("Text", text).put("TimeoutMs", 1).toString()
            runCatching { raw(s, "POST", "/Sessions/$id/Message", body = body) }
        }
    }

    // Changes a song's details on the server (same fields as the desktop app's Edit details).
    // Jellyfin writes them into the file too when its library is set to save metadata into media files.
    fun updateItem(s: Server, item: String, title: String, artists: List<String>, album: String, albumArtist: String, year: Int?) {
        if (s.token.isEmpty()) login(s)
        val v = JSONObject(raw(s, "GET", "/Users/${s.userId}/Items/$item"))
        val aa = albumArtist.trim().ifEmpty { artists.firstOrNull() ?: "" }
        v.put("Name", title)
        v.put("Album", album)
        v.put("Artists", JSONArray(artists))
        v.put("ArtistItems", JSONArray().apply { artists.forEach { put(JSONObject().put("Name", it)) } })
        v.put("AlbumArtist", aa)
        v.put("AlbumArtists", JSONArray().put(JSONObject().put("Name", aa)))
        v.put("ProductionYear", year ?: JSONObject.NULL)
        raw(s, "POST", "/Items/$item", body = v.toString())
    }

    // Deletes a song from the server and its disk. Needs "Allow media deletion" for this user in Jellyfin.
    fun deleteItem(s: Server, item: String) {
        raw(s, "DELETE", "/Items/$item")
    }

    fun setFavorite(s: Server, item: String, on: Boolean) {
        val m = if (on) "POST" else "DELETE"
        try {
            raw(s, m, "/UserFavoriteItems/$item", listOf("userId" to s.userId))
        } catch (e: ApiError) {
            raw(s, m, "/Users/${s.userId}/FavoriteItems/$item")
        }
    }

    // ---- URLs (built when needed so they always carry the current token) ----
    fun streamUrl(s: Server, item: String) = "${s.url}/Audio/$item/stream?static=true&api_key=${s.token}&DeviceId=${Store.deviceId}"
    fun coverUrl(s: Server, id: String, size: Int) = "${s.url}/Items/$id/Images/Primary?maxWidth=$size&quality=90&api_key=${s.token}"
    // Smaller copy for songs above the download limit: Opus at 128 kbps (Vorbis 128 if the server can't make Opus).
    fun downloadUrl(s: Server, item: String, codec: String = "opus") =
        "${s.url}/Audio/$item/stream?container=ogg&audioCodec=$codec&audioBitRate=128000&maxAudioChannels=2&static=false&api_key=${s.token}"

    // The song's bitrate in kbps (0 if unknown), from the server's file details.
    fun bitrateKbps(s: Server, item: String, dur: Double): Int {
        val o = JSONObject(raw(s, "GET", "/Users/${s.userId}/Items/$item"))
        val src = o.optJSONArray("MediaSources")?.optJSONObject(0) ?: return 0
        val br = src.optLong("Bitrate", 0L)
        if (br > 0) return (br / 1000).toInt()
        val size = src.optLong("Size", 0L)
        return if (size > 0 && dur > 1) (size * 8 / dur / 1000).toInt() else 0
    }
}

// ---------------------------------------------------------------------------------------------
// Subsonic / Navidrome (library, playback, covers; cross-device control needs Jellyfin)
// ---------------------------------------------------------------------------------------------

object Sub {
    private fun auth(s: Server): List<Pair<String, String>> {
        val salt = UUID.randomUUID().toString().replace("-", "").take(10)
        return listOf("u" to s.user, "t" to md5Hex(s.pass + salt), "s" to salt, "v" to "1.16.1", "c" to "wulfify", "f" to "json")
    }

    fun url(s: Server, endpoint: String, params: List<Pair<String, String>> = emptyList()): String {
        val b = "${s.url}/rest/$endpoint".toHttpUrl().newBuilder()
        (auth(s) + params).forEach { b.addQueryParameter(it.first, it.second) }
        return b.build().toString()
    }

    fun json(s: Server, endpoint: String, params: List<Pair<String, String>> = emptyList()): JSONObject {
        val text = Http.client.newCall(Request.Builder().url(url(s, endpoint, params)).build()).execute().use { r ->
            if (!r.isSuccessful) throw ApiError(r.code, "HTTP ${r.code}")
            r.body?.string() ?: ""
        }
        val r = JSONObject(text).optJSONObject("subsonic-response") ?: throw ApiError(0, "Not a Subsonic server response")
        if (r.optString("status") != "ok") throw ApiError(0, r.optJSONObject("error")?.optString("message") ?: "request failed")
        return r
    }

    fun syncTracks(s: Server, progress: (Int) -> Unit = {}): List<Track> {
        json(s, "ping")
        val out = ArrayList<Track>()
        var offset = 0
        while (true) {
            val r = json(s, "search3", listOf("query" to "", "artistCount" to "0", "albumCount" to "0", "songCount" to "500", "songOffset" to "$offset"))
            val songs = r.optJSONObject("searchResult3")?.optJSONArray("song") ?: JSONArray()
            val n = songs.length()
            for (i in 0 until n) {
                val so = songs.getJSONObject(i)
                val id = so.optString("id")
                if (id.isEmpty()) continue
                out.add(Track(
                    key = "sub:${s.id}:$id", title = so.optString("title"), artist = so.optString("artist"),
                    album = so.optString("album"), albumArtist = so.optString("albumArtist"),
                    year = if (so.has("year")) so.optInt("year").toString() else "",
                    release = so.optJSONObject("releaseDate")?.let { d ->
                        "%04d-%02d-%02d".format(d.optInt("year"), d.optInt("month", 1).coerceAtLeast(1), d.optInt("day", 1).coerceAtLeast(1))
                    } ?: "",
                    dur = so.optDouble("duration", 0.0), added = 0, folder = "",
                    coverId = so.optString("coverArt"), gain = 1f,
                ))
            }
            progress(out.size)
            if (n < 500) break
            offset += n
        }
        return out
    }

    fun streamUrl(s: Server, item: String) = url(s, "stream", listOf("id" to item))
    // Original file, or a 128 kbps copy in the given format for songs above the download limit.
    fun originalUrl(s: Server, item: String) = url(s, "download", listOf("id" to item))
    fun downloadUrl(s: Server, item: String, format: String) = url(s, "stream", listOf("id" to item, "format" to format, "maxBitRate" to "128"))

    // The song's bitrate in kbps (0 if unknown).
    fun bitrateKbps(s: Server, item: String): Int =
        json(s, "getSong", listOf("id" to item)).optJSONObject("song")?.optInt("bitRate", 0) ?: 0
    fun coverUrl(s: Server, id: String, size: Int) = url(s, "getCoverArt", listOf("id" to id, "size" to "$size"))
}

// ---------------------------------------------------------------------------------------------
// Where to play / show things from
// ---------------------------------------------------------------------------------------------

object Media {
    // Downloaded copies win, so offline playback works without the server.
    fun streamUri(t: Track): String? {
        Downloads.file(t)?.takeIf { it.exists() && it.length() > 0 }?.let { return "file://${it.absolutePath}" }
        return when (t.kind) {
            "jf" -> Store.server(t.serverId)?.let { JF.streamUrl(it, t.itemId) }
            "sub" -> Store.server(t.serverId)?.let { Sub.streamUrl(it, t.itemId) }
            "loc" -> "content://media/external/audio/media/${t.itemId}"
            else -> null
        }
    }

    // A value Coil can load: an https/http url or a content uri.
    fun cover(t: Track?, size: Int = 500): String? {
        if (t == null || t.coverId.isEmpty()) return null
        Downloads.hasCover(t)?.let { return "file://${it.absolutePath}" }
        return when (t.kind) {
            "jf" -> Store.server(t.serverId)?.let { JF.coverUrl(it, t.coverId, size) }
            "sub" -> Store.server(t.serverId)?.let { Sub.coverUrl(it, t.coverId, size) }
            "loc" -> if (t.coverId.startsWith("/")) "file://${t.coverId}" else "content://media/external/audio/albumart/${t.coverId.removePrefix("album:")}"
            else -> null
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Jellyfin playlist changes, run one after the other on a background worker
// ---------------------------------------------------------------------------------------------

object PlaylistSync {
    sealed class Op {
        class Create(val id: String) : Op()
        class Add(val id: String, val keys: List<String>) : Op()
        class Remove(val id: String, val server: String, val remoteId: String, val keys: List<String>) : Op()
        class Rename(val id: String, val name: String) : Op()
        class Delete(val server: String, val remoteId: String) : Op()
        class Fav(val key: String, val on: Boolean) : Op()
        class Offset(val key: String, val v: Double) : Op()
        class OwnLyric(val key: String) : Op()
        // The covers this phone uploaded for the Discord status (CoverShare).
        object Covers : Op()
    }

    private val queue = Channel<Op>(Channel.UNLIMITED)
    private var started = false
    @Volatile var busy = 0
    private val createdWith = HashMap<String, Set<String>>()

    // Songs liked or unliked here a moment ago: the server may still answer with the old state, which must not undo them.
    private val favRecent = java.util.concurrent.ConcurrentHashMap<String, Long>()

    private fun favId(key: String): String {
        val p = key.split(':', limit = 3)
        return if (p.size == 3) "${p[1]}:${p[2].replace("-", "").lowercase()}" else key
    }

    fun push(op: Op) {
        if (op is Op.Fav) favRecent[favId(op.key)] = System.currentTimeMillis()
        if (Store.firstJellyfin() == null) return
        if (!started) {
            started = true
            Store.scope.launch(Dispatchers.IO) {
                for (o in queue) {
                    try {
                        run(o)
                        if (o !is Op.Fav || o.key.startsWith("jf:")) {
                            Store.firstJellyfin()?.let { sv -> runCatching { JF.pingOthers(sv, if (o is Op.Fav) "favs" else if (o is Op.Offset || o is Op.OwnLyric || o is Op.Covers) "offsets" else "playlists") } }
                        }
                    } catch (e: Exception) { if (o !is Op.Covers) Engine.toast("Playlist sync failed: ${e.message?.take(80)}") }
                    busy--
                }
            }
        }
        busy++
        queue.trySend(op)
    }

    private fun jfIds(keys: List<String>, sid: String) = keys.filter { it.startsWith("jf:$sid:") }.map { it.substringAfter("jf:$sid:") }

    private fun run(op: Op) {
        when (op) {
            is Op.Create -> {
                val s = Store.firstJellyfin() ?: return
                val p = Store.playlist(op.id) ?: return
                if (p.remoteId.isNotEmpty()) return
                val ids = jfIds(p.keys, s.id)
                val rid = JF.createPlaylist(s, p.name, ids)
                createdWith[op.id] = p.keys.toSet()
                Store.playlists = Store.playlists.map { if (it.id == op.id) it.copy(remoteServer = s.id, remoteId = rid) else it }
                Store.saveLater()
            }
            is Op.Add -> {
                val p = Store.playlist(op.id) ?: return
                val s = Store.server(p.remoteServer) ?: return
                if (p.remoteId.isEmpty()) return
                val done = createdWith[op.id] ?: emptySet()
                val ids = jfIds(op.keys.filter { it !in done }, s.id)
                if (ids.isNotEmpty()) JF.addToPlaylist(s, p.remoteId, ids)
            }
            is Op.Remove -> {
                val s = Store.server(op.server) ?: return
                if (op.remoteId.isEmpty()) return
                val wanted = jfIds(op.keys, s.id).toMutableList()
                val entryIds = ArrayList<String>()
                for ((item, entry) in JF.entries(s, op.remoteId)) {
                    if (wanted.remove(item)) entryIds.add(entry)
                }
                if (entryIds.isNotEmpty()) JF.removeFromPlaylist(s, op.remoteId, entryIds)
            }
            is Op.Rename -> {
                val p = Store.playlist(op.id) ?: return
                val s = Store.server(p.remoteServer) ?: return
                if (p.remoteId.isNotEmpty()) JF.renamePlaylist(s, p.remoteId, op.name)
            }
            is Op.Delete -> {
                val s = Store.server(op.server) ?: return
                if (op.remoteId.isNotEmpty()) JF.deletePlaylist(s, op.remoteId)
            }
            is Op.Offset -> {
                val s = Store.firstJellyfin() ?: return
                JF.setOffset(s, op.key, op.v)
            }
            is Op.Covers -> CoverShare.push(Store.firstJellyfin() ?: return)
            is Op.OwnLyric -> OwnLyrics.push(Store.firstJellyfin() ?: return, op.key)
            is Op.Fav -> {
                val s = Store.firstJellyfin() ?: return
                if (op.key.startsWith("jf:${s.id}:")) JF.setFavorite(s, op.key.substringAfter("jf:${s.id}:"), op.on)
            }
        }
    }

    private fun nid(x: String) = x.replace("-", "").lowercase()

    @Synchronized
    fun pullFavsOnly(s: Server) {
        if (busy > 0) return
        runCatching { pullFavs(s) }
    }

    // Brings the favourites of the server into the liked songs. The first time, likes that only exist
    // here are sent to the server instead of being removed.
    private fun pullFavs(s: Server) {
        if (busy > 0) return
        val fav = JF.favorites(s).map { nid(it) }.toSet()
        if (busy > 0) return
        val prefs = Store.app.getSharedPreferences("wulfify_sync", 0)
        val seededKey = "favs_seeded_${s.id}"
        val seeded = prefs.getBoolean(seededKey, false)
        val pre = "jf:${s.id}:"
        var liked = Store.liked
        val toPush = ArrayList<String>()
        for (t in Store.tracks) {
            if (!t.key.startsWith(pre)) continue
            if (System.currentTimeMillis() - (favRecent[favId(t.key)] ?: 0L) < 45_000) continue
            val on = nid(t.itemId) in fav
            val has = t.key in liked
            if (on && !has) liked = liked + (t.key to Store.nowSecs())
            else if (!on && has) { if (seeded) liked = liked - t.key else toPush.add(t.itemId) }
        }
        if (busy > 0) return
        if (liked != Store.liked) { Store.liked = liked; Store.saveLater() }
        for (id in toPush) runCatching { JF.setFavorite(s, id, true) }
        if (!seeded) prefs.edit().putBoolean(seededKey, true).apply()
    }

    // Brings the playlists of a Jellyfin server into the app. The server is the source of truth for linked playlists.
    @Synchronized
    fun pull(s: Server) {
        if (busy > 0) return
        val remote = JF.playlists(s)
        if (busy > 0) return
        val known = remote.map { it.id }.toSet()
        val have = Store.tracks.map { it.key }.toSet()
        var list = Store.playlists.filter { it.remoteServer != s.id || it.remoteId.isEmpty() || it.remoteId in known }
        for (rp in remote) {
            val keys = rp.itemIds.map { "jf:${s.id}:$it" }.filter { it in have }
            val idx = list.indexOfFirst { it.remoteServer == s.id && it.remoteId == rp.id }
            if (idx >= 0) {
                val ex = list[idx]
                val localOnly = ex.keys.filter { !it.startsWith("jf:${s.id}:") }
                list = list.toMutableList().also { it[idx] = ex.copy(name = rp.name, keys = keys + localOnly) }
            } else {
                list = list + Playlist(UUID.randomUUID().toString(), rp.name, keys, s.id, rp.id)
            }
        }
        if (list != Store.playlists) {
            Store.playlists = list
            Store.saveLater()
        }
        runCatching { pullFavs(s) }
        runCatching { pullOffsets(s) }
    }

    private val offsetJobs = HashMap<String, kotlinx.coroutines.Job>()

    // Sets the lyric timing of a song here and shares it (a moment after the last tap, so +/- taps do not flood the server).
    fun setOffset(t: Track, v: Double) {
        val key = Lyrics.syncKey(t)
        Store.offsets = Store.offsets + (key to v)
        Store.saveLater()
        offsetJobs[key]?.cancel()
        offsetJobs[key] = Store.scope.launch {
            kotlinx.coroutines.delay(1500)
            push(Op.Offset(key, v))
        }
    }

    // Brings the lyric offsets of the server here. Ones only this phone has are sent up once.
    fun pullOffsets(s: Server) {
        syncDiscord(s)
        val remote = JF.offsets(s)
        val local = Store.offsets
        val merged = local.toMutableMap()
        var changed = false
        for ((k, v) in remote) if (merged[k]?.let { Math.abs(it - v) > 0.001 } != false) { merged[k] = v; changed = true }
        if (changed) Store.scope.launch { Store.offsets = merged; Store.saveLater() }
        for ((k, v) in local) if (k.startsWith("lo|") && k !in remote && Math.abs(v) > 0.001) push(Op.Offset(k, v))
    }

    // The PC's Discord application ID and ImgBB key (it keeps them in the same shared preferences), so the
    // phone's Discord status works without typing them again. Also tells the PC whether the phone sets
    // its own status, so the PC stops showing the phone's song for it.
    fun syncDiscord(s: Server) {
        val prefs = runCatching { JF.sharedPrefs(s) }.getOrNull() ?: return
        runCatching { PlaySync.run(s, prefs) }
        runCatching { OwnLyrics.run(s, prefs) }
        runCatching { CoverShare.run(s, prefs) }
        Requests.checkSoon()
        prefs.optString("pl|order").takeIf { it.isNotEmpty() }?.let { o -> Store.scope.launch { Store.applyPlaylistOrder(o) } }
        val pcId = prefs.optString("dc|client").trim()
        val pcKey = if (prefs.has("dc|imgbb")) prefs.optString("dc|imgbb").trim() else null
        Store.scope.launch {
            DiscordPresence.fromPc(pcId, pcKey)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Offline downloads: re-encoded by the server at 96 kbps to save space
// ---------------------------------------------------------------------------------------------

object Downloads {
    private fun safe(s: String) = s.filter { it.isLetterOrDigit() || it == '-' || it == '_' }

    fun file(t: Track): File? {
        if (!t.isRemote) return null
        return File(Store.app.filesDir, "downloads/${safe(t.serverId)}/${safe(t.itemId)}.dl")
    }

    private fun root() = File(Store.app.filesDir, "downloads")

    // Saved cover picture for a downloaded song, so covers show without the server.
    fun coverFile(t: Track): File? {
        if (!t.isRemote || t.coverId.isEmpty()) return null
        return File(root(), "${safe(t.serverId)}/c_${safe(t.coverId)}.jpg")
    }

    // Cover files known to exist (checked once, then kept up to date), so lists don't touch the disk.
    @Volatile private var covers: Set<String> = emptySet()
    fun hasCover(t: Track): File? = coverFile(t)?.takeIf { it.path in covers }

    // Songs whose file sits in another server folder (for example after the server was removed and added
    // again, which gives it a new id) are moved to where the library expects them. Jellyfin and Navidrome
    // song ids don't repeat, so the file name alone finds the song.
    private fun adopt() {
        val byName = HashMap<String, File>()
        for (t in Store.tracks) { val f = file(t) ?: continue; byName[f.name] = f }
        root().listFiles()?.forEach { sd ->
            sd.listFiles()?.forEach { f ->
                if (f.extension == "dl" && f.length() > 0) {
                    val want = byName[f.name]
                    if (want != null && want.path != f.path && !want.exists()) {
                        want.parentFile?.mkdirs()
                        if (!f.renameTo(want)) runCatching { f.copyTo(want); f.delete() }
                    }
                }
            }
        }
    }

    private fun listCovers(): Set<String> =
        root().walkTopDown().filter { it.isFile && it.name.startsWith("c_") && it.length() > 0 }.map { it.path }.toSet()

    fun scan(): Set<String> {
        runCatching { adopt() }
        covers = runCatching { listCovers() }.getOrDefault(emptySet())
        return Store.tracks.filter { t -> file(t)?.let { it.exists() && it.length() > 0 } == true }.map { it.key }.toSet()
    }

    fun refresh() {
        Store.downloaded = scan()
    }

    // Downloaded files that don't belong to any song in the library (shown in Settings).
    fun unmatched(): Pair<Int, Long> {
        val known = Store.tracks.mapNotNull { file(it)?.path }.toHashSet()
        val stray = root().walkTopDown().filter { it.isFile && it.extension == "dl" && it.path !in known }.toList()
        return stray.size to stray.sumOf { it.length() }
    }

    fun deleteUnmatched() {
        val known = Store.tracks.mapNotNull { file(it)?.path }.toHashSet()
        root().walkTopDown().filter { it.isFile && it.extension == "dl" && it.path !in known }.toList().forEach { it.delete() }
    }

    // Saves covers for downloaded songs that don't have one yet (needs the server; quietly skips otherwise).
    fun fillCovers() {
        Store.scope.launch(Dispatchers.IO) {
            val todo = Store.tracks.filter { it.key in Store.downloaded }.mapNotNull { t -> coverFile(t)?.let { t to it } }
                .filter { (_, f) -> !f.exists() }.distinctBy { it.second.path }
            var got = false
            for ((t, f) in todo) if (runCatching { saveCover(t, f) }.getOrDefault(false)) got = true
            if (got) covers = runCatching { listCovers() }.getOrDefault(covers)
            // Lyrics for songs downloaded before lyrics were saved with them.
            for (t in Store.tracks.filter { it.key in Store.downloaded }) runCatching { Lyrics.saveForOffline(t) }
        }
    }

    private fun saveCover(t: Track, dest: File): Boolean {
        val s = Store.server(t.serverId) ?: return false
        val url = when (t.kind) { "jf" -> JF.coverUrl(s, t.coverId, 500); "sub" -> Sub.coverUrl(s, t.coverId, 500); else -> return false }
        Http.client.newCall(Request.Builder().url(url).build()).execute().use { r ->
            if (!r.isSuccessful) return false
            val bytes = r.body?.bytes() ?: return false
            if (bytes.size < 200) return false
            dest.parentFile?.mkdirs()
            val tmp = File(dest.parentFile, dest.name + ".part")
            tmp.writeBytes(bytes)
            return tmp.renameTo(dest)
        }
    }

    // Asks before removing downloads (shown by MainScreen).
    var confirmRemove by mutableStateOf<List<Track>?>(null)
    fun askRemove(tracks: List<Track>) { if (tracks.isNotEmpty()) confirmRemove = tracks }

    // Asks before downloading a list or a selection (shown by MainScreen), with a rough size.
    var confirmDownload by mutableStateOf<List<Track>?>(null)
    fun askDownload(tracks: List<Track>) {
        val todo = tracks.filter { it.isRemote && it.key !in Store.downloaded }
        if (todo.isNotEmpty()) confirmDownload = todo
    }

    // About 128 kbps (16 KB a second): most libraries are 128 kbps files, and bigger songs are saved at 128.
    fun estimateBytes(tracks: List<Track>): Long = tracks.sumOf { (it.dur.coerceAtLeast(0.0) * 16_000).toLong() }

    fun isDownloaded(t: Track) = t.key in Store.downloaded

    // Space taken by the offline copies.
    fun usedBytes(): Long = File(Store.app.filesDir, "downloads").walkTopDown().filter { it.isFile && it.extension == "dl" }.sumOf { it.length() }

    fun removeAll() = remove(Store.tracks.filter { it.key in Store.downloaded })

    private val busy = java.util.Collections.synchronizedSet(HashSet<String>())
    // Songs waiting or downloading. Shown as a pulsing icon, and as "Stop downloading" on list pages.
    var active by mutableStateOf(setOf<String>())
    // Raised by "Stop downloading": queued songs are dropped and running ones stop reading.
    @Volatile private var gen = 0
    // Songs removed while they were still waiting in a running "Download all".
    private val dropped = java.util.Collections.synchronizedSet(HashSet<String>())

    private fun onMain(f: () -> Unit) { Store.scope.launch { f() } }

    // Downloads every downloaded song again with the current rule (original file up to 160 kbps). The old
    // file keeps playing until its new copy has finished.
    fun redownloadAll() = download(Store.tracks.filter { it.key in Store.downloaded }, again = true)

    fun download(tracks: List<Track>, again: Boolean = false) {
        val todo = tracks.filter { it.isRemote && (again || it.key !in Store.downloaded) && it.key !in busy }
        if (todo.isEmpty()) return
        val myGen = gen
        todo.forEach { busy.add(it.key); dropped.remove(it.key) }
        active = active + todo.map { it.key }
        Engine.toast("Downloading ${todo.size} track(s) for offline use...")
        Store.scope.launch(Dispatchers.IO) {
            var ok = 0
            var fail = 0
            for (t in todo) {
                if (gen != myGen) break
                // Its download was removed while it waited here: not wanted any more.
                if (dropped.remove(t.key)) continue
                val good = runCatching { downloadOne(t, myGen) }.getOrDefault(false)
                busy.remove(t.key)
                if (gen != myGen || dropped.remove(t.key)) {
                    // Finished just as it was stopped or removed: don't leave the file behind.
                    if (good && !again) runCatching { file(t)?.delete() }
                    if (gen != myGen) break else continue
                }
                if (good) coverFile(t)?.let { f ->
                    if (!f.exists() && runCatching { saveCover(t, f) }.getOrDefault(false)) covers = covers + f.path
                }
                if (good) runCatching { Lyrics.saveForOffline(t) }
                onMain {
                    active = active - t.key
                    if (good) Store.downloaded = Store.downloaded + t.key
                }
                if (good) ok++ else fail++
            }
            if (gen == myGen) Engine.toast(if (fail == 0) "Downloaded $ok track(s)" else "Downloaded $ok, $fail failed")
        }
    }

    // Stops every download: the ones waiting are dropped, the one in progress is cut off and its part file removed.
    fun stopAll(quiet: Boolean = false) {
        val n = active.size
        gen++
        busy.clear()
        dropped.clear()
        active = emptySet()
        if (n > 0 && !quiet) Engine.toast("Stopped downloading ($n cancelled)")
    }

    private fun fetch(url: String, dest: File, ogg: Boolean, myGen: Int): Boolean {
        val req = Request.Builder().url(url).build()
        Http.client.newBuilder().readTimeout(120, TimeUnit.SECONDS).build().newCall(req).execute().use { r ->
            if (!r.isSuccessful) return false
            val body = r.body ?: return false
            val tmp = File(dest.parentFile, dest.name + ".part")
            dest.parentFile?.mkdirs()
            var cancelled = false
            tmp.outputStream().use { out ->
                val inp = body.byteStream()
                val buf = ByteArray(64 * 1024)
                while (true) {
                    if (gen != myGen) { cancelled = true; break }
                    val n = inp.read(buf)
                    if (n < 0) break
                    out.write(buf, 0, n)
                }
            }
            if (cancelled) { tmp.delete(); return false }
            val okSize = tmp.length() > 8192
            val okType = !ogg || tmp.inputStream().use { i -> val h = ByteArray(4); i.read(h); String(h) == "OggS" }
            if (!okSize || !okType) { tmp.delete(); return false }
            return tmp.renameTo(dest)
        }
    }

    // Songs at or under this bitrate are downloaded as the original file (no quality lost to converting).
    // Bigger ones (FLAC, 256/320 kbps) are converted to a 128 kbps copy to save space.
    const val ORIGINAL_MAX_KBPS = 160

    private fun downloadOne(t: Track, myGen: Int): Boolean {
        val s = Store.server(t.serverId) ?: return false
        val dest = file(t) ?: return false
        if (t.kind == "jf") {
            if (s.token.isEmpty()) JF.login(s)
            val kbps = runCatching { JF.bitrateKbps(s, t.itemId, t.dur) }.getOrDefault(0)
            if (kbps in 1..ORIGINAL_MAX_KBPS) {
                if (fetch(JF.streamUrl(s, t.itemId), dest, false, myGen)) return true
                if (gen != myGen) return false
            }
            // Too big (or size unknown): a smaller copy, then the original as a last resort.
            for (codec in listOf("opus", "vorbis")) {
                if (fetch(JF.downloadUrl(s, t.itemId, codec), dest, true, myGen)) return true
                if (gen != myGen) return false
            }
            return fetch(JF.streamUrl(s, t.itemId), dest, false, myGen)
        }
        val kbps = runCatching { Sub.bitrateKbps(s, t.itemId) }.getOrDefault(0)
        if (kbps in 1..ORIGINAL_MAX_KBPS) {
            if (fetch(Sub.originalUrl(s, t.itemId), dest, false, myGen)) return true
            if (gen != myGen) return false
        }
        for (format in listOf("opus", "mp3")) {
            if (fetch(Sub.downloadUrl(s, t.itemId, format), dest, false, myGen)) return true
            if (gen != myGen) return false
        }
        return fetch(Sub.streamUrl(s, t.itemId), dest, false, myGen)
    }

    // Removing downloads also takes those songs out of a "Download all" that is still running. Before, the
    // rest of it carried on, so the songs came straight back until "Stop downloading" was pressed. Removing
    // everything (or a whole list) stops the running download altogether.
    fun remove(tracks: List<Track>) {
        val keys = tracks.map { it.key }.toHashSet()
        val stopped = active.isNotEmpty() && (tracks.size > 1 || Store.downloaded.all { it in keys })
        if (stopped) stopAll(quiet = true)
        else keys.filter { it in active }.forEach { k -> dropped.add(k); busy.remove(k); active = active - k }
        var n = 0
        for (t in tracks) {
            val f = file(t) ?: continue
            if (f.exists() && f.delete()) n++
        }
        Store.downloaded = Store.downloaded - keys
        if (n > 0) Engine.toast(if (stopped) "Removed $n download(s) and stopped downloading" else "Removed $n download(s)")
    }
}
