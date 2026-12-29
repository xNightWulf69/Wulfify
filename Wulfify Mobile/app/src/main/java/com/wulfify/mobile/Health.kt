package com.wulfify.mobile

// Library health (same checks as the desktop app): duplicate songs, songs missing details and songs
// that report no length. Runs on a copy of the song list; nothing changes until you choose to.
object Health {
    class DupGroup(val title: String, val artist: String, val items: List<Track>, val keep: String)
    class Missing(val track: Track, val what: List<String>)
    class Scan(val dups: List<DupGroup>, val missing: List<Missing>, val broken: List<Track>, val songs: Int) {
        val issues: Int get() = dups.size + missing.size + broken.size
    }

    // Letters and digits only, lower case: "Don't Stop (Live)" and "dont stop live" match.
    private fun norm(s: String) = s.filter { it.isLetterOrDigit() }.lowercase()
    private fun firstArtist(s: String) = s.split(',', '&', ';', '/').firstOrNull()?.trim() ?: ""

    // How complete a copy is; the highest is suggested to keep.
    private fun score(t: Track): Int {
        var s = 0
        if (t.coverId.isNotEmpty()) s += 3
        if (t.album.isNotBlank()) s += 2
        if (t.year.isNotBlank() || t.release.isNotBlank()) s += 1
        if (t.albumArtist.isNotBlank()) s += 1
        if (t.dur > 1) s += 1
        if (t.kind != "loc") s += 1
        return s
    }

    fun scan(tracks: List<Track>): Scan {
        // Same title and first artist (ignoring case and punctuation), lengths within 3 seconds.
        val groups = tracks.filter { norm(it.title).isNotEmpty() }.groupBy { norm(it.title) to norm(firstArtist(it.artist)) }
        val dups = ArrayList<DupGroup>()
        for ((_, list) in groups) {
            if (list.size < 2) continue
            val sorted = list.sortedBy { it.dur }
            var run = mutableListOf(sorted[0])
            val runs = ArrayList<List<Track>>()
            for (i in 1 until sorted.size) {
                val a = sorted[i - 1]; val b = sorted[i]
                if (a.dur <= 0 || b.dur <= 0 || b.dur - a.dur <= 3.0) run.add(b) else { runs.add(run); run = mutableListOf(b) }
            }
            runs.add(run)
            for (r in runs) if (r.size >= 2) {
                val best = r.maxByOrNull { score(it) } ?: r[0]
                dups.add(DupGroup(r[0].title, r[0].artist, r, best.key))
            }
        }
        dups.sortBy { it.title.lowercase() }
        val missing = ArrayList<Missing>()
        val broken = ArrayList<Track>()
        // Songs that were just added on the server, which may still be reading them: judged at a later check.
        // (Not when most of the library is new, right after adding a server.)
        val now = System.currentTimeMillis() / 1000
        val new = tracks.filter { it.isRemote && now - it.added < 30 * 60 }.map { it.key }.toSet()
        val wait = new.size * 2 < tracks.size
        for (t in tracks) {
            if (wait && t.key in new) continue
            if (t.dur <= 0.5) { broken.add(t); continue }
            val what = ArrayList<String>()
            if (t.title.isBlank()) what.add("title")
            val a = t.artist.trim().lowercase()
            if (a.isEmpty() || a == "unknown artist" || a == "unknown") what.add("artist")
            if (t.album.isBlank()) what.add("album")
            if (t.year.isBlank() && t.release.isBlank()) what.add("year")
            if (t.coverId.isEmpty()) what.add("cover")
            if (what.isNotEmpty()) missing.add(Missing(t, what))
        }
        return Scan(dups, missing, broken, tracks.size)
    }
}
