package com.wulfify.mobile

import android.util.Base64
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.FormBody
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.io.IOException
import java.net.URLEncoder
import java.util.zip.InflaterInputStream
import javax.crypto.Cipher
import javax.crypto.spec.SecretKeySpec

class LyricWord(val t: Double, val d: Double, val text: String)

// `words` is empty when the lyrics are only synced line by line.
class LyricLine(val t: Double, val text: String, val words: List<LyricWord> = emptyList())

sealed class LyricsState {
    object Loading : LyricsState()
    class Synced(val lines: List<LyricLine>) : LyricsState()
    class Plain(val text: String) : LyricsState()
    object NotFound : LyricsState()
    class Failed(val msg: String) : LyricsState()
}

// Lyrics from several free services that need no API key, all asked at the same time:
//   1. word by word (karaoke) lyrics from NetEase or Kugou
//   2. line by line synced lyrics from LRCLIB (or NetEase)
//   3. plain lyrics from LRCLIB or lyrics.ovh
// Same rules as the desktop app. A service that is down or has nothing is simply skipped.
object Lyrics {
    private val cache = HashMap<String, LyricsState>()
    private const val APP_UA = "Wulfify/0.3 (mobile music player)"
    private const val BROWSER_UA = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36"

    private class Found(val lines: List<LyricLine>, val word: Boolean)

    // ---------- matching helpers ----------

    private fun norm(s: String) = s.lowercase().filter { it.isLetterOrDigit() }

    private fun stripBrackets(s: String): String {
        val sb = StringBuilder()
        var depth = 0
        for (c in s) {
            when (c) {
                '(', '[' -> depth++
                ')', ']' -> if (depth > 0) depth--
                else -> if (depth == 0) sb.append(c)
            }
        }
        return sb.toString().split(" - ")[0].trim()
    }

    private fun cleanTitle(s: String) = norm(stripBrackets(s))

    // The same key on every device for the same song, used to share lyric timing offsets.
    fun syncKey(t: com.wulfify.mobile.Track) = "lo|" + cleanTitle(t.title) + "|" + norm(t.artist)

    private fun titleMatches(want: String, found: String): Boolean {
        val t = cleanTitle(found)
        return t.isNotEmpty() && (t == want || (want.length >= 4 && (t.contains(want) || want.contains(t))))
    }

    private fun artistOk(local: String, found: String): Boolean {
        val f = norm(found)
        val all = norm(local)
        if (all.isEmpty() || f.isEmpty()) return false
        if (f.contains(all) || all.contains(f)) return true
        val lower = local.lowercase().replace(" feat.", ",").replace(" feat ", ",").replace(" ft.", ",").replace(" ft ", ",")
            .replace(" and ", ",").replace(" x ", ",")
        return lower.split(',', ';', '&', '/', '+').map { norm(it) }.any { it.length >= 2 && f.contains(it) }
    }

    private fun primaryArtist(a: String): String {
        val lower = a.lowercase()
        var cut = a.length
        for (sep in listOf(",", ";", " & ", " feat", " ft.", " ft ", " x ", "/", " and ")) {
            val i = lower.indexOf(sep)
            if (i in 0 until cut) cut = i
        }
        return a.substring(0, cut.coerceAtMost(a.length)).trim()
    }

    private fun enc(s: String) = URLEncoder.encode(s, "UTF-8").replace("+", "%20")

    // ---------- plain LRC ----------

    fun parseLrc(src: String): List<LyricLine> {
        val out = ArrayList<LyricLine>()
        for (raw in src.lines()) {
            var rest = raw.trim()
            val stamps = ArrayList<Double>()
            while (rest.startsWith("[")) {
                val end = rest.indexOf(']')
                if (end < 0) break
                val tag = rest.substring(1, end)
                val m = tag.substringBefore(':').trim().toDoubleOrNull()
                val s = tag.substringAfter(':', "").trim().toDoubleOrNull()
                if (m != null && s != null) stamps.add(m * 60 + s)
                rest = rest.substring(end + 1)
            }
            val text = rest.trim()
            stamps.forEach { out.add(LyricLine(it, text)) }
        }
        return out.sortedBy { it.t }
    }

    // ---------- word by word formats ----------
    // NetEase "yrc": [start,len](time,len,0)word ...   word times are absolute, in milliseconds
    // Kugou "krc":   [start,len]<offset,len,0>word ... word times are relative to the line start

    private class Tag(val at: Int, val textStart: Int, val t: Double, val d: Double)

    private fun tagAt(s: String, i: Int, open: Char, close: Char): Tag? {
        if (i >= s.length || s[i] != open) return null
        var j = i + 1
        val nums = ArrayList<Double>()
        val cur = StringBuilder()
        while (j < s.length) {
            val c = s[j]
            when {
                c == close -> {
                    if (cur.isEmpty()) return null
                    nums.add(cur.toString().toDoubleOrNull() ?: return null)
                    if (nums.size != 3) return null
                    return Tag(i, j + 1, nums[0] / 1000.0, nums[1] / 1000.0)
                }
                c == ',' -> {
                    if (cur.isEmpty()) return null
                    nums.add(cur.toString().toDoubleOrNull() ?: return null)
                    cur.setLength(0)
                }
                c in '0'..'9' || c == '-' -> cur.append(c)
                else -> return null
            }
            j++
        }
        return null
    }

    private fun parseWords(rest: String, open: Char, close: Char, base: Double): List<LyricWord> {
        val tags = ArrayList<Tag>()
        var i = 0
        while (i < rest.length) {
            if (rest[i] == open) {
                val tg = tagAt(rest, i, open, close)
                if (tg != null) { tags.add(tg); i = tg.textStart; continue }
            }
            i++
        }
        val out = ArrayList<LyricWord>()
        for (k in tags.indices) {
            val end = if (k + 1 < tags.size) tags[k + 1].at else rest.length
            if (tags[k].textStart > end) continue
            val text = rest.substring(tags[k].textStart, end)
            if (text.isEmpty()) continue
            out.add(LyricWord(base + tags[k].t, tags[k].d, text))
        }
        return out
    }

    private fun parseWordLines(src: String, krc: Boolean): List<LyricLine> {
        val open = if (krc) '<' else '('
        val close = if (krc) '>' else ')'
        val out = ArrayList<LyricLine>()
        for (r in src.lines()) {
            val raw = r.trimStart('\uFEFF').trim()
            if (!raw.startsWith("[")) continue
            val end = raw.indexOf(']')
            if (end < 0) continue
            val hdr = raw.substring(1, end)
            if (!hdr.contains(',')) continue
            val ms = hdr.substringBefore(',').trim().toDoubleOrNull() ?: continue
            val start = ms / 1000.0
            val words = parseWords(raw.substring(end + 1), open, close, if (krc) start else 0.0)
            if (words.isEmpty()) continue
            out.add(LyricLine(start, words.joinToString("") { it.text }.trim(), words))
        }
        return out.sortedBy { it.t }
    }

    // ---------- network helpers ----------

    private fun getOrThrow(url: String, headers: Map<String, String> = emptyMap()): String =
        Http.getText(url, headers) ?: throw IOException("could not reach $url")

    private fun postForm(url: String, form: Map<String, String>, headers: Map<String, String>): String {
        val fb = FormBody.Builder()
        form.forEach { (k, v) -> fb.add(k, v) }
        val rb = Request.Builder().url(url).post(fb.build())
        headers.forEach { (k, v) -> rb.header(k, v) }
        return Http.client.newCall(rb.build()).execute().use { r ->
            if (!r.isSuccessful) throw IOException("HTTP ${r.code}")
            r.body?.string() ?: ""
        }
    }

    // ---------- LRCLIB (line synced and plain) ----------

    private fun lrclibSearch(params: List<Pair<String, String>>): JSONArray? {
        val b = "https://lrclib.net/api/search".toHttpUrl().newBuilder()
        params.forEach { b.addQueryParameter(it.first, it.second) }
        val text = Http.getText(b.build().toString(), mapOf("User-Agent" to APP_UA)) ?: return null
        return runCatching { JSONArray(text) }.getOrNull()
    }

    // (true, lrc text) when synced, (false, text) when plain, null when nothing matches.
    private fun lrclib(t: Track): Pair<Boolean, String>? {
        val want = cleanTitle(t.title)
        val artist = t.artist
        var bestSynced: Pair<Double, String>? = null
        var bestPlain: Pair<Double, String>? = null
        var gotAny = false
        val attempts = listOf(
            listOf("track_name" to t.title, "artist_name" to artist),
            listOf("q" to "${t.title} $artist"),
        )
        for (params in attempts) {
            val list = lrclibSearch(params)
            if (list != null) gotAny = true
            for (i in 0 until (list?.length() ?: 0)) {
                val o = list!!.getJSONObject(i)
                val synced = o.optString("syncedLyrics", "")
                val plain = o.optString("plainLyrics", "")
                if (synced.isBlank() && plain.isBlank()) continue
                if (!titleMatches(want, o.optString("trackName")) || !artistOk(artist, o.optString("artistName"))) continue
                val d = o.optDouble("duration", 0.0)
                val diff = if (t.dur > 0 && d > 0) Math.abs(d - t.dur) else 0.0
                if (diff > 10) continue
                if (synced.isNotBlank()) {
                    if (bestSynced == null || diff < bestSynced!!.first) bestSynced = diff to synced
                } else if (bestPlain == null || diff < bestPlain!!.first) bestPlain = diff to plain
            }
            if (bestSynced != null) break
        }
        if (!gotAny) throw IOException("could not reach LRCLIB")
        return when {
            bestSynced != null -> true to bestSynced!!.second
            bestPlain != null -> false to bestPlain!!.second
            else -> null
        }
    }

    // ---------- NetEase Cloud Music ----------

    private fun neSearch(t: Track): String? {
        val want = cleanTitle(t.title)
        val q = "${stripBrackets(t.title)} ${primaryArtist(t.artist)}"
        val body = postForm(
            "https://music.163.com/api/search/get/",
            mapOf("s" to q, "type" to "1", "limit" to "10", "offset" to "0"),
            mapOf("User-Agent" to BROWSER_UA, "Referer" to "https://music.163.com/"),
        )
        val songs = JSONObject(body).optJSONObject("result")?.optJSONArray("songs") ?: return null
        var best: Pair<Double, String>? = null
        for (i in 0 until songs.length()) {
            val s = songs.getJSONObject(i)
            if (!titleMatches(want, s.optString("name"))) continue
            val artists = s.optJSONArray("artists") ?: s.optJSONArray("ar") ?: JSONArray()
            if ((0 until artists.length()).none { artistOk(t.artist, artists.getJSONObject(it).optString("name")) }) continue
            val ms = s.optDouble("duration", s.optDouble("dt", 0.0))
            val diff = if (t.dur > 0 && ms > 0) Math.abs(ms / 1000.0 - t.dur) else 0.0
            if (diff > 4) continue
            val id = s.optLong("id", 0L).takeIf { it > 0 }?.toString() ?: continue
            if (best == null || diff < best!!.first) best = diff to id
        }
        return best?.second
    }

    // NetEase's own apps ask for lyrics through an encrypted request ("eapi"); it is what returns the
    // word by word version.
    private fun neEapi(id: String): JSONObject? = runCatching {
        val path = "/api/song/lyric/v1"
        val text = JSONObject().put("id", id.toLong()).put("cp", false).put("tv", 0).put("lv", 0).put("rv", 0)
            .put("kv", 0).put("yv", 0).put("ytv", 0).put("yrv", 0)
            .put("header", JSONObject().put("os", "pc").put("appver", "3.0.18.203152").put("requestId", "0")).toString()
        val digest = md5Hex("nobody${path}use${text}md5forencrypt")
        val msg = "$path-36cd479b6b5-$text-36cd479b6b5-$digest"
        val c = Cipher.getInstance("AES/ECB/PKCS5Padding")
        c.init(Cipher.ENCRYPT_MODE, SecretKeySpec("e82ckenh8dichen8".toByteArray(), "AES"))
        val params = c.doFinal(msg.toByteArray()).joinToString("") { "%02X".format(it) }
        val body = postForm(
            "https://interface3.music.163.com/eapi/song/lyric/v1",
            mapOf("params" to params),
            mapOf("User-Agent" to BROWSER_UA, "Referer" to "https://music.163.com/", "Cookie" to "os=pc; appver=3.0.18.203152"),
        )
        JSONObject(body)
    }.getOrNull()

    private fun netease(t: Track): Found? {
        val id = neSearch(t) ?: return null
        var yrc = ""
        var lrc = ""
        neEapi(id)?.let {
            yrc = it.optJSONObject("yrc")?.optString("lyric", "") ?: ""
            lrc = it.optJSONObject("lrc")?.optString("lyric", "") ?: ""
        }
        if (yrc.isBlank() && lrc.isBlank()) {
            val body = getOrThrow("https://music.163.com/api/song/lyric?id=$id&lv=1&kv=1&tv=-1&yv=1", mapOf("User-Agent" to BROWSER_UA, "Referer" to "https://music.163.com/"))
            val v = JSONObject(body)
            yrc = v.optJSONObject("yrc")?.optString("lyric", "") ?: ""
            lrc = v.optJSONObject("lrc")?.optString("lyric", "") ?: ""
        }
        if (yrc.isNotBlank()) {
            val lines = parseWordLines(yrc, false)
            if (lines.size >= 3) return Found(lines, true)
        }
        if (lrc.isNotBlank()) {
            val lines = parseLrc(lrc)
            if (lines.size >= 3) return Found(lines, false)
        }
        return null
    }

    // ---------- Kugou (word by word) ----------

    private val KRC_KEY = intArrayOf(64, 71, 97, 119, 94, 50, 116, 71, 81, 54, 49, 45, 206, 210, 110, 105)

    private fun krcDecode(b64: String): String {
        val raw = Base64.decode(b64.trim(), Base64.DEFAULT)
        if (raw.size <= 4) throw IOException("empty lyrics")
        val data = ByteArray(raw.size - 4) { i -> (raw[i + 4].toInt() xor KRC_KEY[i % 16]).toByte() }
        return InflaterInputStream(ByteArrayInputStream(data)).use { String(it.readBytes(), Charsets.UTF_8) }
    }

    private fun kugou(t: Track): Found? {
        val want = cleanTitle(t.title)
        val kw = "${primaryArtist(t.artist)} - ${stripBrackets(t.title)}"
        val ms = if (t.dur > 0) (t.dur * 1000).toLong().toString() else ""
        val body = getOrThrow("https://lyrics.kugou.com/search?ver=1&man=yes&client=pc&keyword=${enc(kw)}&duration=$ms&hash=", mapOf("User-Agent" to BROWSER_UA))
        val cands = JSONObject(body).optJSONArray("candidates") ?: return null
        var best: Triple<Double, String, String>? = null
        for (i in 0 until cands.length()) {
            val c = cands.getJSONObject(i)
            if (!titleMatches(want, c.optString("song"))) continue
            val singer = c.optString("singer")
            if (singer.isNotEmpty() && !artistOk(t.artist, singer)) continue
            val d = c.optDouble("duration", 0.0)
            val diff = if (t.dur > 0 && d > 0) Math.abs(d / 1000.0 - t.dur) else 0.0
            if (diff > 4) continue
            val id = c.optString("id")
            val key = c.optString("accesskey")
            if (id.isEmpty() || key.isEmpty()) continue
            if (best == null || diff < best!!.first) best = Triple(diff, id, key)
        }
        val b = best ?: return null
        val dl = getOrThrow(
            "https://lyrics.kugou.com/download?ver=1&client=pc&id=${enc(b.second)}&accesskey=${enc(b.third)}&fmt=krc&charset=utf8",
            mapOf("User-Agent" to BROWSER_UA),
        )
        val content = JSONObject(dl).optString("content", "")
        if (content.isEmpty()) return null
        val lines = parseWordLines(krcDecode(content), true)
        return if (lines.size >= 3) Found(lines, true) else null
    }

    // ---------- lyrics.ovh (plain text fallback) ----------

    private fun ovh(t: Track): String? {
        val url = "https://api.lyrics.ovh/v1/${enc(primaryArtist(t.artist))}/${enc(stripBrackets(t.title))}"
        val body = Http.getText(url, mapOf("User-Agent" to APP_UA)) ?: return null
        val txt = JSONObject(body).optString("lyrics", "").replace("\r\n", "\n").replace('\r', '\n')
        val lines = txt.lines().toMutableList()
        if (lines.firstOrNull()?.startsWith("Paroles de la chanson") == true) lines.removeAt(0)
        val out = lines.joinToString("\n").trim()
        return if (out.length > 20) out else null
    }

    // ---------- saved on the phone ----------
    // Found lyrics are kept with the song so the next play opens them at once. "Nothing found" is kept for
    // three days, so songs without lyrics do not wait on every service each time.

    private const val NONE_KEEP_SECS = 3 * 24 * 3600L
    private val prefetching = java.util.Collections.synchronizedSet(HashSet<String>())

    private fun cacheFile(t: Track): java.io.File = java.io.File(Store.app.filesDir, "lyrics/" + md5Hex(t.key) + ".json")

    private fun readDisk(t: Track): LyricsState? = runCatching {
        val f = cacheFile(t)
        if (!f.exists()) return null
        val o = JSONObject(f.readText())
        when (o.optString("k")) {
            "synced" -> {
                val a = o.getJSONArray("lines")
                LyricsState.Synced((0 until a.length()).map { i ->
                    val l = a.getJSONObject(i)
                    val wa = l.optJSONArray("w")
                    val words = (0 until (wa?.length() ?: 0)).map { j ->
                        val w = wa!!.getJSONArray(j)
                        LyricWord(w.getDouble(0), w.getDouble(1), w.getString(2))
                    }
                    LyricLine(l.getDouble("t"), l.optString("x"), words)
                })
            }
            "plain" -> LyricsState.Plain(o.optString("text"))
            "none" -> if (Store.nowSecs() - o.optLong("at", 0) < NONE_KEEP_SECS) LyricsState.NotFound else null
            else -> null
        }
    }.getOrNull()

    private fun writeDisk(t: Track, st: LyricsState) {
        val o = when (st) {
            is LyricsState.Synced -> JSONObject().put("k", "synced").put("lines", JSONArray().apply {
                st.lines.forEach { l ->
                    val w = JSONArray().apply { l.words.forEach { put(JSONArray().put(it.t).put(it.d).put(it.text)) } }
                    put(JSONObject().put("t", l.t).put("x", l.text).put("w", w))
                }
            })
            is LyricsState.Plain -> JSONObject().put("k", "plain").put("text", st.text)
            is LyricsState.NotFound -> JSONObject().put("k", "none").put("at", Store.nowSecs())
            else -> return
        }
        runCatching {
            val f = cacheFile(t)
            f.parentFile?.mkdirs()
            f.writeText(o.toString())
        }
    }

    fun dropFromMemory(t: Track) { synchronized(cache) { cache.remove(t.key) } }
    fun clearMemory() { synchronized(cache) { cache.clear() } }

    // Retry: forget what is saved and look again.
    fun forget(t: Track) {
        cache.remove(t.key)
        runCatching { cacheFile(t).delete() }
    }

    // Saves lyrics to the phone for a downloaded song, so they show offline. Kept on disk only (not in
    // memory) unless the song is already open, so downloading a whole library doesn't use extra RAM.
    suspend fun saveForOffline(t: Track) {
        if (cacheFile(t).exists()) return
        val had = synchronized(cache) { cache.containsKey(t.key) }
        runCatching { get(t) }
        if (!had && Engine.current?.key != t.key) synchronized(cache) { cache.remove(t.key) }
    }

    // Looks the lyrics up in the background (when a song starts, and for the next one).
    fun prefetch(t: Track) {
        if (cache.containsKey(t.key) || !prefetching.add(t.key)) return
        Store.scope.launch(Dispatchers.IO) {
            try {
                if (!cacheFile(t).exists()) {
                    get(t)
                }
            } finally {
                prefetching.remove(t.key)
            }
            Unit
        }
    }

    // ---------- entry point ----------

    suspend fun get(t: Track): LyricsState = withContext(Dispatchers.IO) {
        synchronized(cache) { cache[t.key] }?.let { return@withContext it }
        // Lyrics you added yourself come first.
        OwnLyrics.stateFor(t)?.let { own -> synchronized(cache) { cache[t.key] = own }; return@withContext own }
        readDisk(t)?.let { d -> synchronized(cache) { cache[t.key] = d }; return@withContext d }
        val (ne, kg, lr) = coroutineScope {
            val a = async { runCatching { netease(t) } }
            val b = async { runCatching { kugou(t) } }
            val c = async { runCatching { lrclib(t) } }
            Triple(a.await(), b.await(), c.await())
        }
        var result: LyricsState? = null
        // 1. word by word
        ne.getOrNull()?.takeIf { it.word }?.let { result = LyricsState.Synced(it.lines) }
        if (result == null) kg.getOrNull()?.takeIf { it.word }?.let { result = LyricsState.Synced(it.lines) }
        // 2. line by line
        if (result == null) lr.getOrNull()?.takeIf { it.first }?.let { p ->
            val l = parseLrc(p.second)
            if (l.isNotEmpty()) result = LyricsState.Synced(l)
        }
        if (result == null) ne.getOrNull()?.let { result = LyricsState.Synced(it.lines) }
        // 3. plain text
        if (result == null) lr.getOrNull()?.takeIf { !it.first }?.let { result = LyricsState.Plain(it.second) }
        var ovhFailed = false
        if (result == null) {
            val o = runCatching { ovh(t) }
            ovhFailed = o.isFailure
            o.getOrNull()?.let { result = LyricsState.Plain(it) }
        }
        val out: LyricsState = result
            ?: if (ne.isFailure && kg.isFailure && lr.isFailure) LyricsState.Failed("Could not reach the lyrics services") else LyricsState.NotFound
        if (out !is LyricsState.Failed) {
            synchronized(cache) { cache[t.key] = out }
            writeDisk(t, out)
        }
        out
    }
}
