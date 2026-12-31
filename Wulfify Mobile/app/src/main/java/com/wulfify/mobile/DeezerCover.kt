package com.wulfify.mobile

import org.json.JSONObject
import java.net.URLEncoder

// A public cover from Deezer, for songs without an uploaded one. Its strict search only finds names written
// exactly the same way, so after that a loose one is tried, and its results are compared like songs are
// everywhere else in the app (SongMatch): "feat.", brackets and "Remastered" don't matter, a remix does.
object DeezerCover {
    private const val API = "https://api.deezer.com/search"

    // `ask` returns the text of a page, null when it could not be read.
    fun find(artist: String, album: String, title: String, ask: (String) -> String?): String? {
        val a = artist.split(',', ';').first().trim()
        fun rows(path: String, q: String, n: Int): List<JSONObject> {
            val data = JSONObject(ask("$API$path?q=${URLEncoder.encode(q, "UTF-8")}&limit=$n") ?: return emptyList()).optJSONArray("data") ?: return emptyList()
            return (0 until data.length()).mapNotNull { data.optJSONObject(it) }
        }
        fun pic(o: JSONObject?): String? = o?.optString("cover_big")?.takeIf { it.startsWith("https://") }
        fun who(o: JSONObject) = o.optJSONObject("artist")?.optString("name") ?: ""
        fun same(x: String, y: String, o: JSONObject) = SongMatch.have(SongMatch.Key(x, artist, 0.0), SongMatch.Key(y, who(o), 0.0)) == SongMatch.Have.YES

        // "Curtain Call" is "Curtain Call: The Hits" too, but two albums with different words after the colon are not the same.
        fun sameAlbum(o: JSONObject): Boolean {
            val b = o.optString("title")
            return same(album, b, o) || ((':' in album) != (':' in b) && same(album.substringBefore(':'), b.substringBefore(':'), o))
        }

        if (album.isNotBlank()) {
            rows("/album", "artist:\"$a\" album:\"$album\"", 1).firstOrNull()?.let { pic(it) }?.let { return it }
            rows("/album", "$a ${bare(album)}", 8).firstOrNull { sameAlbum(it) }?.let { pic(it) }?.let { return it }
        }
        rows("", "artist:\"$a\" track:\"$title\"", 1).firstOrNull()?.let { pic(it.optJSONObject("album")) }?.let { return it }
        return rows("", "$a ${bare(title)}", 10).firstOrNull { same(title, it.optString("title"), it) }?.let { pic(it.optJSONObject("album")) }
    }

    // Up to the first bracket or " - ": the extras are what makes a search come up empty.
    fun bare(s: String): String {
        val t = s.split(" - ")[0]
        val i = t.indexOfFirst { it == '(' || it == '[' }
        return (if (i > 1) t.substring(0, i) else t).trim()
    }
}
