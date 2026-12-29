package com.wulfify.mobile

import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import java.io.IOException

// One search result. `artist` is the channel for a regular video.
data class Hit(
    val id: String, val title: String, val artist: String, val album: String = "", val dur: Double = 0.0,
    val explicit: Boolean = false, val music: Boolean = true,
) {
    val thumb: String get() = "https://i.ytimg.com/vi/$id/mqdefault.jpg"

    fun json(): JSONObject = JSONObject().put("id", id).put("title", title).put("artist", artist).put("album", album).put("dur", dur).put("explicit", explicit).put("music", music)

    companion object {
        fun of(o: JSONObject) = Hit(o.optString("id"), o.optString("title"), o.optString("artist"), o.optString("album"), o.optDouble("dur", 0.0), o.optBoolean("explicit"), o.optBoolean("music", true))
    }
}

// `cut`: Spotify stops at 100 songs, so there may be more.
class WantList(val name: String, val songs: List<Want>, val cut: Boolean)

// Finding music to add: YouTube searches, and reading a Spotify playlist. The same sources as the desktop app
// (spotlink.rs). Everything here goes over the network or reads big texts, so call it on Dispatchers.IO.
object MusicFinder {
    private const val UA = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36"

    // ---- YouTube ----

    private fun ask(host: String, client: String, version: String, query: String, params: String): JSONObject {
        val body = JSONObject()
            .put("context", JSONObject().put("client", JSONObject().put("clientName", client).put("clientVersion", version).put("hl", "en")))
            .put("query", query).put("params", params)
        val req = Request.Builder().url("https://$host/youtubei/v1/search?prettyPrint=false&alt=json")
            .header("User-Agent", UA).header("Origin", "https://$host").header("Referer", "https://$host/").header("Cookie", "SOCS=CAI")
            .post(body.toString().toRequestBody(Http.jsonType)).build()
        return Http.client.newCall(req).execute().use { r ->
            if (!r.isSuccessful) throw IOException("YouTube answered with error ${r.code}")
            JSONObject(r.body?.string() ?: "{}")
        }
    }

    // Songs of YouTube Music.
    fun songs(query: String): List<Hit> = parseSongs(ask("music.youtube.com", "WEB_REMIX", "1.20260601.01.00", query, "EgWKAQIIAWoMEA4QChADEAQQCRAF"))

    // Any video of YouTube itself.
    fun videos(query: String): List<Hit> = parseVideos(ask("www.youtube.com", "WEB", "2.20260601.00.00", query, "EgIQAQ=="))

    // Every object under `key`, wherever it is: the layout around them changes often.
    private fun findAll(v: Any?, key: String, out: MutableList<JSONObject>) {
        when (v) {
            is JSONObject -> for (k in v.keys()) { val x = v.opt(k); if (k == key && x is JSONObject) out.add(x) else findAll(x, key, out) }
            is JSONArray -> for (i in 0 until v.length()) findAll(v.opt(i), key, out)
        }
    }

    private fun at(o: JSONObject?, vararg path: String): Any? {
        var v: Any? = o
        for (p in path) v = when (v) { is JSONObject -> v.opt(p); is JSONArray -> p.toIntOrNull()?.let { (v as JSONArray).opt(it) }; else -> null }
        return if (v === JSONObject.NULL) null else v
    }

    private fun list(v: Any?): List<JSONObject> = if (v is JSONArray) (0 until v.length()).mapNotNull { v.optJSONObject(it) } else emptyList()

    fun clean(s: String) = s.replace('\u00a0', ' ').split(' ', '\n', '\t').filter { it.isNotEmpty() }.joinToString(" ")

    // "3:45" in seconds.
    private fun clock(s: String): Double? {
        val p = s.trim().split(':')
        if (p.size !in 2..3 || p.any { it.isEmpty() || it.length > 2 || !it.all { c -> c in '0'..'9' } }) return null
        return p.fold(0.0) { t, x -> t * 60 + x.toDouble() }
    }

    fun parseSongs(v: JSONObject): List<Hit> {
        val rows = ArrayList<JSONObject>()
        findAll(v, "musicResponsiveListItemRenderer", rows)
        val out = ArrayList<Hit>()
        for (r in rows) {
            fun runs(i: Int) = list(at(r, "flexColumns", "$i", "musicResponsiveListItemFlexColumnRenderer", "text", "runs"))
            val name = runs(0)
            val title = clean(name.joinToString("") { it.optString("text") })
            val id = (at(r, "playlistItemData", "videoId") ?: at(name.firstOrNull(), "navigationEndpoint", "watchEndpoint", "videoId")) as? String ?: ""
            if (id.length != 11 || title.isEmpty() || out.any { it.id == id }) continue
            val artist = ArrayList<String>()
            var album = ""; var dur = 0.0
            val groups = arrayListOf("")
            for (x in runs(1)) {
                val t = x.optString("text")
                if (t.trim() == "\u2022") { groups.add(""); continue }
                groups[groups.size - 1] += t
                val page = at(x, "navigationEndpoint", "browseEndpoint", "browseId") as? String ?: ""
                if (page.startsWith("UC")) artist.add(clean(t)) else if (page.startsWith("MPRE")) album = clean(t)
                clock(t)?.let { dur = it }
            }
            // Artists without a page of their own have no link: the first group that isn't "Song" or the length.
            if (artist.isEmpty()) groups.map { clean(it) }.firstOrNull { it.isNotEmpty() && it != "Song" && it != "Video" && clock(it) == null }?.let { artist.add(it) }
            out.add(Hit(id, title, artist.joinToString(", "), album, dur, (r.opt("badges")?.toString() ?: "").contains("EXPLICIT")))
        }
        return out
    }

    fun parseVideos(v: JSONObject): List<Hit> {
        val rows = ArrayList<JSONObject>()
        findAll(v, "videoRenderer", rows)
        val out = ArrayList<Hit>()
        for (r in rows) {
            fun text(k: String): String = (at(r, k, "simpleText") as? String) ?: list(at(r, k, "runs")).joinToString("") { it.optString("text") }
            val id = r.optString("videoId")
            val title = clean(text("title"))
            // Without a length it is a live stream, which can't be downloaded.
            val dur = clock(text("lengthText")) ?: continue
            if (id.length != 11 || title.isEmpty() || out.any { it.id == id }) continue
            out.add(Hit(id, title, clean(text("ownerText").ifEmpty { text("longBylineText") }), "", dur, music = false))
        }
        return out
    }

    // Finds one wanted song: YouTube Music first (studio versions), the rest of YouTube when that has nothing.
    // Best first; empty = nothing found.
    fun lookUp(w: Want): List<Hit> {
        val k = SongMatch.Key(w)
        val query = "${w.artist.replace(',', ' ')} ${w.title}"
        val res = songs(query).toMutableList()
        fun good() = res.any { SongMatch.doubt(k, it.title, it.artist, it.dur).isEmpty() }
        if (!good()) {
            // Once more with only the first artist and the title up to its first bracket or dash.
            val t = w.title.split(" - ")[0]
            val cut = t.indexOfFirst { it == '(' || it == '[' }
            val simple = "${w.artist.substringBefore(',').trim()} ${(if (cut > 1) t.substring(0, cut) else t).trim()}"
            if (simple != query) for (h in runCatching { songs(simple) }.getOrDefault(emptyList())) if (res.none { it.id == h.id }) res.add(h)
        }
        if (!good()) for (h in runCatching { videos(query) }.getOrDefault(emptyList()).take(8)) if (res.none { it.id == h.id }) res.add(h)
        return res.sortedByDescending { SongMatch.score(k, it.title, it.artist, it.dur) }.take(8)
    }

    // A video's title taken apart: "Artist - Title (Official Video)" becomes title and artist.
    fun namesOf(h: Hit): Pair<String, String> {
        if (h.music) return h.title to h.artist
        val topic = h.artist.endsWith(" - Topic")
        var artist = h.artist.removeSuffix(" - Topic").removeSuffix("VEVO").trim().ifEmpty { h.artist }
        val junk = Regex("[(\\[][^()\\[\\]]*(official|lyric|audio|video|visuali[sz]er|\\bhd\\b|4k)[^()\\[\\]]*[)\\]]", RegexOption.IGNORE_CASE)
        var t = clean(h.title.replace(junk, " "))
        val i = t.indexOf(" - ")
        if (!topic && i > 0 && t.length > i + 3) { artist = t.substring(0, i).trim(); t = t.substring(i + 3).trim() }
        return t.ifEmpty { h.title } to artist
    }

    // ---- Spotify ----

    // ("playlist" or "album", id) from a link or a spotify: address.
    fun parseLink(s: String): Pair<String, String>? {
        for (kind in listOf("playlist", "album")) for (mark in listOf("/$kind/", ":$kind:")) {
            val i = s.indexOf(mark)
            if (i < 0) continue
            val id = s.substring(i + mark.length).takeWhile { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' }
            if (id.length >= 16) return kind to id
        }
        return null
    }

    private fun get(url: String): Pair<String, String> {
        val r = try {
            Http.client.newCall(Request.Builder().url(url).header("User-Agent", UA).header("Accept-Language", "en").build()).execute()
        } catch (e: IOException) { throw IOException("Could not reach Spotify. Check your internet connection.") }
        return r.use {
            if (it.code == 404) throw IOException("Spotify can't find that playlist. If it is private, make it public first (3 dots > Make public).")
            if (!it.isSuccessful) throw IOException("Spotify answered with error ${it.code}. Try again in a moment.")
            it.request.url.toString() to (it.body?.string() ?: "")
        }
    }

    fun fetch(link: String): WantList {
        var found = parseLink(link)
        val l = link.trim()
        // Short share links lead to the full one.
        if (found == null && (l.contains("spotify.link/") || l.contains("spotify.app.link/"))) {
            val (url, body) = get(if (l.startsWith("http")) l else "https://$l")
            found = parseLink(url) ?: parseLink(body)
        }
        val (kind, id) = found ?: throw IOException("That isn't a Spotify playlist link. In Spotify, use Share > Copy link.")
        return parsePage(get("https://open.spotify.com/embed/$kind/$id").second)
    }

    fun parsePage(html: String): WantList {
        val changed = "Spotify's page looks different now, so the songs could not be read. Open a CSV file of the playlist instead."
        val i = html.indexOf("id=\"__NEXT_DATA__\"")
        val a = if (i < 0) -1 else html.indexOf('>', i)
        val b = if (a < 0) -1 else html.indexOf("</script>", a)
        if (b < 0) throw IOException(changed)
        val v = runCatching { JSONObject(html.substring(a + 1, b)) }.getOrNull() ?: throw IOException(changed)
        val e = at(v, "props", "pageProps", "state", "data", "entity") as? JSONObject
            ?: throw IOException("Spotify didn't give any songs for that link. If the playlist is private, make it public first.")
        fun text(o: JSONObject, k: String) = clean((o.opt(k) as? String) ?: "")
        val name = text(e, "name").ifEmpty { text(e, "title") }
        val album = if (e.optString("type") == "album") name else ""
        val rows = e.optJSONArray("trackList") ?: throw IOException(changed)
        val songs = list(rows).mapNotNull { t ->
            // Podcast episodes can sit in a playlist too.
            val title = text(t, "title")
            if (t.optString("uri").contains(":episode:") || title.isEmpty()) null
            else Want(title, text(t, "subtitle"), album, t.optDouble("duration", 0.0) / 1000.0)
        }
        if (songs.isEmpty()) throw IOException("There are no songs in that playlist.")
        return WantList(name, songs, rows.length() >= 100)
    }

    private fun csvRows(s: String): List<List<String>> {
        val first = s.lineSequence().firstOrNull() ?: ""
        val sep = if (first.count { it == ';' } > first.count { it == ',' }) ';' else ','
        val rows = ArrayList<List<String>>()
        var row = ArrayList<String>()
        val cell = StringBuilder()
        var quoted = false
        val t = s.removePrefix("\uFEFF")
        var i = 0
        while (i < t.length) {
            val c = t[i]
            when {
                c == '"' && quoted && t.getOrNull(i + 1) == '"' -> { cell.append('"'); i++ }
                c == '"' -> quoted = !quoted
                c == sep && !quoted -> { row.add(cell.toString()); cell.setLength(0) }
                c == '\r' && !quoted -> {}
                c == '\n' && !quoted -> { row.add(cell.toString()); cell.setLength(0); rows.add(row); row = ArrayList() }
                else -> cell.append(c)
            }
            i++
        }
        if (cell.isNotEmpty() || row.isNotEmpty()) { row.add(cell.toString()); rows.add(row) }
        return rows
    }

    fun parseCsv(name: String, body: String): WantList {
        val rows = csvRows(body)
        val head = rows.firstOrNull()?.map { it.trim().lowercase() } ?: emptyList()
        fun col(vararg names: String) = names.map { head.indexOf(it) }.firstOrNull { it >= 0 } ?: -1
        val title = col("track name", "title", "name", "track", "song")
        val artist = col("artist name(s)", "artist name", "artists", "artist")
        if (title < 0) throw IOException("That CSV has no song title column (Track Name).")
        if (artist < 0) throw IOException("That CSV has no artist column (Artist Name).")
        val album = col("album name", "album")
        val ms = col("duration (ms)", "track duration (ms)", "duration_ms", "duration")
        val songs = rows.drop(1).mapNotNull { r ->
            fun cell(i: Int) = clean(r.getOrNull(i) ?: "")
            val t = cell(title)
            if (t.isEmpty()) return@mapNotNull null
            val d = cell(ms)
            val dur = if (':' in d) (d.substringBefore(':').toDoubleOrNull() ?: 0.0) * 60 + (d.substringAfter(':').toDoubleOrNull() ?: 0.0)
            else (d.toDoubleOrNull() ?: 0.0).let { if (it > 3000) it / 1000 else it }
            // Several artists are separated by ; or , depending on the exporter.
            Want(t, cell(artist).split(';').map { it.trim() }.filter { it.isNotEmpty() }.joinToString(", "), cell(album), dur)
        }
        if (songs.isEmpty()) throw IOException("There are no songs in that file.")
        return WantList(name, songs, false)
    }
}
