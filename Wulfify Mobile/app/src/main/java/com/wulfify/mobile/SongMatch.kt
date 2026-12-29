package com.wulfify.mobile

import org.json.JSONObject

// Working out whether two songs are the same one. The same rules as the desktop app (spotlink.rs); keep the
// two alike, so a playlist gives the same answer on both.
//
// Lenient on purpose: brackets, "feat.", "remastered", "tribute", punctuation, accents and starred-out swear
// words don't matter. What does matter is another version of the song (remix, live, part 2...).

// A song somebody wants. `artist` can be several, with commas between them.
data class Want(val title: String, val artist: String, val album: String = "", val dur: Double = 0.0) {
    fun json(): JSONObject = JSONObject().put("title", title).put("artist", artist).put("album", album).put("dur", dur)

    companion object {
        fun of(o: JSONObject) = Want(o.optString("title"), o.optString("artist"), o.optString("album"), o.optDouble("dur", 0.0))
    }
}

object SongMatch {
    enum class Have { YES, MAYBE, NO }

    // Words that make it another recording or another song.
    private val VERSIONS = listOf(
        "live", "remix", "rmx", "vip", "bootleg", "flip", "mashup", "acoustic", "unplugged", "instrumental", "karaoke",
        "cover", "sped up", "speed up", "slowed", "reverb", "nightcore", "8d", "orchestral", "demo", "reprise", "interlude",
        "intro", "outro", "skit", "a cappella",
    )
    // Kept as well when they are in brackets: "Song (Part 2)" is not "Song".
    private val PARTS = listOf("part", "pt", "vol", "volume", "chapter")
    // Versions nobody means unless they asked for them (YouTube only).
    private val NOT_MUSIC = listOf("reaction", "tutorial", "1 hour", "one hour", "loop")

    private fun fold(c: Char): Char = when (c) {
        in '\u00e0'..'\u00e5' -> 'a'
        in '\u00e8'..'\u00eb' -> 'e'
        in '\u00ec'..'\u00ef' -> 'i'
        in '\u00f2'..'\u00f6', '\u00f8' -> 'o'
        in '\u00f9'..'\u00fc' -> 'u'
        '\u00f1' -> 'n'
        '\u00e7' -> 'c'
        else -> c
    }

    // Lower case words split by single spaces. A * (or # @ $ !) inside a word is kept as "some letters".
    fun plain(s: String): String {
        val low = s.lowercase().replace("&", " and ").replace(" + ", " and ").map { fold(it) }
        fun letter(i: Int) = i in low.indices && low[i].isLetterOrDigit()
        val out = StringBuilder()
        for ((i, c) in low.withIndex()) {
            val before = letter(i - 1); val after = letter(i + 1)
            when {
                c.isLetterOrDigit() -> out.append(c)
                c == '*' -> out.append('*')
                c == '$' && (before || after) -> out.append('s')
                c == '@' && (before || after) -> out.append('a')
                c == '#' && before && after -> out.append('*')
                c == '!' && before && after -> out.append('i')
                // Nothing where an apostrophe or a dot was: don't = dont, M.A.A.D = maad.
                c == '\'' || c == '\u2019' || c == '\u2018' || c == '`' || c == '.' -> {}
                else -> out.append(' ')
            }
        }
        return words(out.toString()).joinToString(" ") { if (it == "pt") "part" else it }
    }

    private fun words(s: String) = s.split(' ', '\t', '\n').filter { it.isNotEmpty() }

    private fun hasWord(plain: String, w: String) = " $plain ".contains(" $w ")

    private fun versions(s: String): List<String> {
        val p = plain(s)
        val v = VERSIONS.filter { hasWord(p, it) }.toMutableList()
        if ("speed up" in v && "sped up" !in v) v.add("sped up")
        v.remove("speed up")
        if ("rmx" in v && "remix" !in v) v.add("remix")
        v.remove("rmx")
        return v
    }

    private fun important(part: String): Boolean {
        val p = plain(part)
        return (VERSIONS + PARTS).any { hasWord(p, it) } && listOf("with", "feat", "ft", "featuring").none { p.startsWith("$it ") }
    }

    private fun squash(p: String): String {
        // Cuts "feat. somebody" (and "prod. by") off the end.
        val cut = listOf(" feat ", " ft ", " featuring ", " prod ").map { p.indexOf(it) }.filter { it > 0 }.minOrNull()
        return (if (cut != null) p.substring(0, cut) else p).removePrefix("the ").replace(" ", "")
    }

    // A title the ways it may be written: with everything, and without brackets and "- extras".
    class Title(s: String) {
        val full: String = squash(plain(s))
        val short: String
        val versions: List<String> = versions(s)

        init {
            val main = StringBuilder(); val part = StringBuilder()
            var depth = 0
            for (c in s) when {
                c == '(' || c == '[' || c == '{' -> { (if (depth > 0) part else main).append(' '); depth++ }
                (c == ')' || c == ']' || c == '}') && depth > 0 -> {
                    depth--
                    if (depth == 0) {
                        if (important(part.toString())) main.append(' ').append(part)
                        part.setLength(0)
                        main.append(' ')
                    } else part.append(' ')
                }
                else -> (if (depth > 0) part else main).append(c)
            }
            // A bracket that was never closed.
            if (important(part.toString())) main.append(' ').append(part)
            val bits = main.toString().replace(" \u2013 ", " - ").replace(" \u2014 ", " - ").split(" - ")
            val b = StringBuilder(bits[0])
            for (x in bits.drop(1)) if (important(x)) b.append(' ').append(x)
            short = squash(plain(b.toString())).ifEmpty { full }
        }

        fun same(o: Title) = sameText(short, o.short) || sameText(full, o.full) || sameText(full, o.short) || sameText(short, o.full)

        // Nearly the same: one inside the other, or only a few letters different.
        fun near(o: Title): Boolean {
            val (s, l) = if (short.length <= o.short.length) short to o.short else o.short to short
            return (s.length >= 5 && l.contains(s)) || alike(short, o.short) >= 0.82
        }
    }

    // Equal, where a * on either side stands for a few letters (f**k = fuck).
    private fun sameText(x: String, y: String): Boolean {
        if (x.isEmpty() || y.isEmpty()) return false
        if (x == y) return true
        if ('*' !in x && '*' !in y) return false
        if (x.count { it != '*' } < 2 || y.count { it != '*' } < 2) return false
        val a = x.take(80); val b = y.take(80)
        // Starred words keep about their length.
        if (Math.abs(a.length - b.length) > 3) return false
        var ok = BooleanArray(b.length + 1)
        ok[0] = true
        for (j in 1..b.length) ok[j] = ok[j - 1] && b[j - 1] == '*'
        for (i in 1..a.length) {
            val old = ok
            ok = BooleanArray(b.length + 1)
            ok[0] = old[0] && a[i - 1] == '*'
            for (j in 1..b.length) {
                val p = a[i - 1]; val q = b[j - 1]
                ok[j] = if (p == '*' || q == '*') old[j - 1] || old[j] || ok[j - 1] else p == q && old[j - 1]
            }
        }
        return ok[b.length]
    }

    // 1 = the same letters in the same order, 0 = nothing alike.
    private fun alike(x: String, y: String): Double {
        val a = x.take(60); val b = y.take(60)
        val n = maxOf(a.length, b.length)
        if (n < 5 || Math.abs(a.length - b.length) * 5 > n) return 0.0
        val row = IntArray(b.length + 1) { it }
        for (i in 1..a.length) {
            var diag = row[0]
            row[0] = i
            for (j in 1..b.length) {
                val up = row[j]
                row[j] = if (a[i - 1] == b[j - 1] || a[i - 1] == '*' || b[j - 1] == '*') diag else 1 + minOf(diag, up, row[j - 1])
                diag = up
            }
        }
        return 1.0 - row[b.length].toDouble() / n
    }

    private val JOINERS = listOf(" feat. ", " feat ", " featuring ", " ft. ", " ft ", " x ", " with ", " and ", " vs. ", " vs ")

    // Every artist of a tag on its own, and the whole tag (for names such as "Tyler, The Creator").
    fun artists(s: String): List<String> {
        var l = s.lowercase().replace(" - topic", "").replace("vevo", "")
        for (j in JOINERS) l = l.replace(j, ",")
        fun key(p: String) = plain(p).removePrefix("the ").replace(" ", "")
        val v = l.split(',', ';', '&', '/', '+', '|').map { key(it) }.filter { it.isNotEmpty() }.toMutableList()
        val whole = key(s)
        if (whole.isNotEmpty() && whole !in v) v.add(whole)
        return v
    }

    private fun meet(x: List<String>, y: List<String>) = x.any { p ->
        y.any { q -> sameText(p, q) || (p.length >= 4 && q.contains(p)) || (q.length >= 4 && p.contains(q)) || (p.length >= 6 && alike(p, q) >= 0.85) }
    }

    // A song prepared for comparing.
    class Key(title: String, artist: String, val dur: Double) {
        constructor(w: Want) : this(w.title, w.artist, w.dur)

        val title = Title(title)
        val artists = artists(artist)
        fun off(o: Key): Double? = if (dur > 1.0 && o.dur > 1.0) Math.abs(dur - o.dur) else null
    }

    // Is this library song the wanted one?
    fun have(w: Key, lib: Key): Have {
        val same = w.title.same(lib.title)
        if (!same && !w.title.near(lib.title)) return Have.NO
        // A remix or live version is another song.
        if (w.title.versions != lib.title.versions) return Have.NO
        val off = w.off(lib)
        val artist = meet(w.artists, lib.artists)
        return when {
            same && artist -> if (off == null || off <= 20.0) Have.YES else Have.MAYBE
            // The same title and length under another artist name.
            same -> if (off != null && off <= 2.0) Have.MAYBE else Have.NO
            artist -> if (off != null && off <= 4.0) Have.MAYBE else Have.NO
            else -> Have.NO
        }
    }

    // Is `part` somewhere in `all`? A * stands for one letter, but most of it has to be real letters.
    private fun holds(all: String, part: String): Boolean {
        if (all.contains(part)) return true
        if (part.length < 4 || part.length > all.length || ('*' !in all && '*' !in part)) return false
        return (0..all.length - part.length).any { s ->
            var real = 0
            part.indices.all { i ->
                val x = all[s + i]; val y = part[i]
                if (x == y && x != '*') real++
                x == y || x == '*' || y == '*'
            } && real * 2 >= part.length
        }
    }

    // What speaks against a YouTube result being the wanted song. Empty = it is good.
    fun doubt(w: Key, title: String, channel: String, dur: Double): String {
        val g = Key(title, channel, dur)
        // Regular videos are often called "Artist - Title" or "Title by Artist".
        val p = plain(title)
        val run = p.replace(" ", "")
        val named = w.artists.any { it.length >= 3 && run.contains(it) }
        val same = w.title.same(g.title) || (named && w.title.short.length >= 2 && holds(g.title.full, w.title.short))
        val artist = named || meet(w.artists, g.artists)
        // Without any artist to go by, the title decides (the search was for the artist too).
        val noArtist = channel.isBlank() || w.artists.isEmpty()
        val off = w.off(g)
        return when {
            NOT_MUSIC.any { hasWord(p, it) } && !w.title.same(g.title) -> "might not be the song itself"
            g.title.versions.any { it !in w.title.versions } -> "looks like another version"
            w.title.versions.any { it !in g.title.versions } -> "may not be the right version"
            !(same || (w.title.near(g.title) && artist && (off == null || off <= 5.0))) -> "the title is different"
            !artist && !noArtist && !(off != null && off <= 1.5) -> "the artist is different"
            off != null && off > 25.0 -> "the length is different"
            else -> ""
        }
    }

    // Another upload to take the sound from, when YouTube does not give out the one that was picked: the same
    // song, about as long, and not a censored version.
    fun sameSound(w: Want, title: String, channel: String, dur: Double): Boolean {
        val p = plain(title); val want = plain(w.title)
        val cut = listOf("clean", "censored", "radio edit", "edited").any { hasWord(p, it) && !hasWord(want, it) }
        return !cut && doubt(Key(w), title, channel, dur).isEmpty() && (w.dur <= 0.0 || dur <= 0.0 || Math.abs(w.dur - dur) <= 10.0)
    }

    // Which of several results fits best, higher is better.
    fun score(w: Key, title: String, channel: String, dur: Double): Double {
        val g = Key(title, channel, dur)
        var s = if (w.title.same(g.title)) 40.0 else if (w.title.near(g.title)) 26.0 else 0.0
        if (meet(w.artists, g.artists)) s += 30.0
        val d = w.off(g)
        s += when { d == null -> 0.0; d <= 2.0 -> 30.0; d <= 6.0 -> 24.0; d <= 20.0 -> 12.0; else -> -(minOf(d, 120.0) / 4.0) }
        if (doubt(w, title, channel, dur).isEmpty()) s += 40.0
        return s
    }
}
