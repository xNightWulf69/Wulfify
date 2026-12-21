package com.wulfify.mobile

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.HttpUrl.Companion.toHttpUrl
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

// Artist pictures: the Jellyfin server first, then Deezer and TheAudioDB for artists the server has no picture for.
object ArtistImages {
    var fetching by mutableStateOf(false)
    private val tried = HashMap<String, Long>() // failed lookups are only remembered for this run

    // Lowercase letters and digits only, with look-alike symbols folded ("P!nk" matches "P1nk", "Beyonce" matches "Beyonc\u00e9").
    fun norm(s: String): String = s.lowercase().map { c ->
        when (c) {
            in '\u00e0'..'\u00e5' -> 'a'
            in '\u00e8'..'\u00eb' -> 'e'
            in '\u00ec'..'\u00ef' -> 'i'
            in '\u00f2'..'\u00f6' -> 'o'
            in '\u00f9'..'\u00fc' -> 'u'
            '\u00f1' -> 'n'
            '\u00e7' -> 'c'
            '!', '1', '|' -> 'i'
            '$' -> 's'
            '0' -> 'o'
            '@' -> 'a'
            else -> c
        }
    }.filter { it.isLetterOrDigit() }.joinToString("")

    fun refresh(force: Boolean) {
        if (fetching) return
        val now = System.currentTimeMillis()
        val todo = Browse.data().artists.filter { a ->
            val have = Store.artistImages[a.key]?.let { File(it).exists() } == true
            val recent = (tried[a.key] ?: 0L) > now - 30 * 60 * 1000
            !have && (force || !recent)
        }.map { it.key to it.name }
        if (todo.isEmpty()) {
            if (force) Engine.toast("All artists already have pictures")
            return
        }
        fetching = true
        if (force) Engine.toast("Fetching pictures for ${todo.size} artist(s)...")
        Store.scope.launch {
            val found = withContext(Dispatchers.IO) { runCatching { fetch(todo) }.getOrDefault(0) }
            fetching = false
            Store.saveLater()
            if (force || found > 0) Engine.toast("Artist pictures: found $found of ${todo.size}")
        }
    }

    private fun jfArtistsWithImages(s: Server): Pair<Map<String, Pair<String, String>>, Map<String, Pair<String, String>>> {
        val byName = HashMap<String, Pair<String, String>>()
        val byNorm = HashMap<String, Pair<String, String>>()
        var start = 0
        while (true) {
            val page = runCatching {
                JSONObject(JF.raw(s, "GET", "/Artists", listOf(
                    "userId" to s.userId, "StartIndex" to "$start", "Limit" to "500", "EnableImages" to "true", "ImageTypeLimit" to "1",
                )))
            }.getOrNull() ?: break
            val arr = page.optJSONArray("Items") ?: JSONArray()
            for (i in 0 until arr.length()) {
                val o = arr.getJSONObject(i)
                val img = itemImage(o) ?: continue
                byName[o.optString("Name").lowercase()] = img
                byNorm[norm(o.optString("Name"))] = img
            }
            start += arr.length()
            if (arr.length() == 0 || start >= page.optInt("TotalRecordCount", 0)) break
        }
        return byName to byNorm
    }

    private fun itemImage(o: JSONObject): Pair<String, String>? {
        val id = o.optString("Id")
        val tag = o.optJSONObject("ImageTags")?.optString("Primary") ?: ""
        return if (id.isEmpty() || tag.isEmpty()) null else id to tag
    }

    private fun fetch(names: List<Pair<String, String>>): Int {
        val s = Store.firstJellyfin()
        val none: Pair<Map<String, Pair<String, String>>, Map<String, Pair<String, String>>> =
            Pair(emptyMap<String, Pair<String, String>>(), emptyMap<String, Pair<String, String>>())
        val (known, knownNorm) = if (s != null) runCatching { jfArtistsWithImages(s) }.getOrDefault(none) else none
        val dir = File(Store.app.filesDir, "artists").also { it.mkdirs() }
        var found = 0
        for ((key, name) in names) {
            var bytes: ByteArray? = null
            if (s != null) {
                var hit = known[key] ?: knownNorm[norm(name)]
                if (hit == null) {
                    val want = norm(name)
                    runCatching {
                        val v = JSONObject(JF.raw(s, "GET", "/Artists", listOf(
                            "userId" to s.userId, "SearchTerm" to name, "Limit" to "30", "EnableImages" to "true", "ImageTypeLimit" to "1",
                        )))
                        val arr = v.optJSONArray("Items") ?: JSONArray()
                        for (i in 0 until arr.length()) {
                            val o = arr.getJSONObject(i)
                            if (norm(o.optString("Name")) == want) { itemImage(o)?.let { hit = it; return@runCatching } }
                        }
                    }
                }
                if (hit == null) {
                    runCatching {
                        val v = JSONObject(JF.raw(s, "GET", "/Artists/" + java.net.URLEncoder.encode(name, "UTF-8").replace("+", "%20"), listOf("userId" to s.userId)))
                        hit = itemImage(v)
                    }
                }
                hit?.let { (id, tag) ->
                    bytes = Http.getBytes("${s.url}/Items/$id/Images/Primary?maxWidth=500&quality=90&tag=$tag&api_key=${s.token}")?.takeIf { it.size > 200 }
                }
            }
            if (bytes == null) bytes = external(name)
            val b = bytes
            if (b != null) {
                val f = File(dir, md5Hex(key) + ".img")
                if (runCatching { f.writeBytes(b) }.isSuccess) {
                    found++
                    Store.scope.launch { Store.artistImages = Store.artistImages + (key to f.absolutePath) }
                }
            } else tried[key] = System.currentTimeMillis()
        }
        return found
    }

    private fun enc(s: String) = java.net.URLEncoder.encode(s, "UTF-8")

    // Public pictures: Deezer (no key) then TheAudioDB (free public key).
    private fun external(name: String): ByteArray? {
        val want = norm(name)
        Http.getText("https://api.deezer.com/search/artist?q=${enc(name)}&limit=8")?.let { t ->
            runCatching {
                val arr = JSONObject(t).optJSONArray("data") ?: JSONArray()
                for (i in 0 until arr.length()) {
                    val o = arr.getJSONObject(i)
                    if (norm(o.optString("name")) != want) continue
                    for (k in listOf("picture_xl", "picture_big", "picture_medium")) {
                        val u = o.optString(k)
                        // Deezer serves a grey placeholder for artists without a picture (no id in the path).
                        if (u.startsWith("http") && u.contains("/artist/") && !u.contains("/artist//")) {
                            Http.getBytes(u, 10_000_000)?.takeIf { it.size > 1000 }?.let { return it }
                        }
                    }
                    break
                }
            }
        }
        Http.getText("https://www.theaudiodb.com/api/v1/json/2/search.php?s=${enc(name)}")?.let { t ->
            runCatching {
                val arr = JSONObject(t).optJSONArray("artists") ?: return@runCatching
                for (i in 0 until arr.length()) {
                    val o = arr.getJSONObject(i)
                    if (norm(o.optString("strArtist")) != want) continue
                    for (k in listOf("strArtistThumb", "strArtistFanart")) {
                        val u = o.optString(k)
                        if (u.startsWith("http")) Http.getBytes(u, 10_000_000)?.takeIf { it.size > 1000 }?.let { return it }
                    }
                }
            }
        }
        return null
    }
}
