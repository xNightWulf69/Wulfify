package com.wulfify.mobile

import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import java.io.File
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZonedDateTime

// Listening history for Your Wrapped (same idea as the desktop app).
// Every song listened to for at least 30 seconds (or half of a short song) is added to plays.log in the
// app's files, one line per play:
//   start time (unix seconds) <TAB> seconds listened <TAB> song key <TAB> title <TAB> artist <TAB> album
// Skips and paused time do not count. Your Wrapped also counts the other devices: see PlaySync.kt.
object Stats {
    class Listen(val key: String, val title: String, val artist: String, val album: String, val dur: Double) {
        val start: Long = System.currentTimeMillis() / 1000
        var secs = 0.0
        var lastPos = 0.0
    }

    class Play(val start: Long, val secs: Double, val key: String, val title: String, val artist: String, val album: String)

    // Changes after every counted play, so open pages refresh.
    var version by androidx.compose.runtime.mutableStateOf(0)
        private set

    private fun file() = File(Store.app.filesDir, "plays.log")

    private fun clean(s: String) = s.replace('\t', ' ').replace('\n', ' ').replace('\r', ' ')

    // Writes the play when it was long enough to count.
    fun finish(l: Listen) {
        val enough = l.secs >= 30.0 || (l.dur > 0 && l.secs >= 10.0 && l.secs >= l.dur * 0.5)
        if (!enough) return
        val line = "${l.start}\t${l.secs.toLong()}\t${clean(l.key)}\t${clean(l.title)}\t${clean(l.artist)}\t${clean(l.album)}\n"
        runCatching { file().appendText(line) }
        version++
        cache = null
        allCache = null
    }

    private var cache: List<Play>? = null

    fun load(): List<Play> {
        cache?.let { return it }
        val list = runCatching {
            file().readLines().mapNotNull { l ->
                val p = l.split('\t')
                if (p.size < 3) return@mapNotNull null
                val st = p[0].toLongOrNull() ?: return@mapNotNull null
                val se = p[1].toDoubleOrNull() ?: return@mapNotNull null
                Play(st, se, p[2], p.getOrElse(3) { "" }, p.getOrElse(4) { "" }, p.getOrElse(5) { "" })
            }
        }.getOrDefault(emptyList())
        cache = list
        return list
    }

    // This phone's plays and the other devices' shared ones, in time order (for Your Wrapped and Home).
    private var allCache: List<Play>? = null

    fun loadAll(): List<Play> {
        allCache?.let { return it }
        val list = (load() + runCatching { PlaySync.loadShared() }.getOrDefault(emptyList())).sortedBy { it.start }
        allCache = list
        return list
    }

    // Another device's plays arrived: open pages read them again.
    fun sharedChanged() {
        allCache = null
        version++
    }

    // The last plays, newest first, one per song.
    fun recent(n: Int): List<Play> {
        val seen = HashSet<String>()
        val out = ArrayList<Play>()
        for (p in loadAll().asReversed()) {
            if (seen.add(p.key)) { out.add(p); if (out.size >= n) break }
        }
        return out
    }

    sealed class Period {
        data class Year(val y: Int) : Period()
        data class Month(val y: Int, val m: Int) : Period()
        object AllTime : Period()

        fun label(): String = when (this) {
            is Year -> "$y"
            is Month -> "${Stats.MONTHS[m - 1]} $y"
            AllTime -> "All time"
        }
    }

    val MONTHS = listOf("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December")

    class Ranked(val key: String, val title: String, val sub: String, var plays: Int = 0, var minutes: Double = 0.0)

    class Report(
        val period: Period, val plays: Int, val minutes: Double, val songs: Int, val artistsCount: Int,
        val topSongs: List<Ranked>, val topArtists: List<Ranked>, val topAlbums: List<Ranked>,
        val timeline: List<Pair<String, Double>>, val byHour: DoubleArray, val bestDay: Pair<String, Double>?,
        val daysListened: Int, val newArtists: List<String>, val firstSong: Pair<String, String>?,
    )

    private val zone: ZoneId get() = ZoneId.systemDefault()
    private fun at(s: Long): ZonedDateTime = Instant.ofEpochSecond(s).atZone(zone)

    fun thisYear(): Period = Period.Year(LocalDate.now().year)
    fun thisMonth(): Period = LocalDate.now().let { Period.Month(it.year, it.monthValue) }

    fun years(plays: List<Play>): List<Int> = plays.map { at(it.start).year }.distinct().sortedDescending()

    // Separate artists of a song ("A, B" style tags).
    fun splitArtists(s: String): List<String> = s.split(',').map { it.trim() }.filter { it.isNotEmpty() }.ifEmpty { listOf(s.trim()).filter { it.isNotEmpty() } }

    private fun inPeriod(p: Period, t: ZonedDateTime) = when (p) {
        is Period.Year -> t.year == p.y
        is Period.Month -> t.year == p.y && t.monthValue == p.m
        Period.AllTime -> true
    }

    fun report(plays: List<Play>, period: Period): Report {
        val songs = HashMap<String, Ranked>()
        val artists = HashMap<String, Ranked>()
        val albums = HashMap<String, Ranked>()
        val byHour = DoubleArray(24)
        val days = HashMap<LocalDate, Double>()
        val years = HashMap<Int, Double>()
        val timeline: MutableList<Pair<String, Double>> = when (period) {
            is Period.Year -> listOf("J", "F", "M", "A", "M", "J", "J", "A", "S", "O", "N", "D").map { it to 0.0 }.toMutableList()
            is Period.Month -> (1..LocalDate.of(period.y, period.m, 1).lengthOfMonth()).map { "$it" to 0.0 }.toMutableList()
            Period.AllTime -> mutableListOf()
        }
        val firstSeen = HashMap<String, Long>()
        for (p in plays) for (a in splitArtists(p.artist)) {
            val k = a.lowercase()
            val f = firstSeen[k]
            if (f == null || p.start < f) firstSeen[k] = p.start
        }
        var total = 0
        var minutes = 0.0
        var first: Play? = null
        var lo = Long.MAX_VALUE
        var hi = Long.MIN_VALUE
        val periodArtists = HashSet<String>()
        for (p in plays) {
            val t = at(p.start)
            if (!inPeriod(period, t)) continue
            lo = minOf(lo, p.start); hi = maxOf(hi, p.start)
            val m = p.secs / 60.0
            total++; minutes += m
            if (first == null || p.start < first.start) first = p
            songs.getOrPut(p.key) { Ranked(p.key, p.title, p.artist) }.also { it.plays++; it.minutes += m }
            val names = splitArtists(p.artist)
            for (a in names) {
                val k = a.lowercase()
                periodArtists.add(k)
                artists.getOrPut(k) { Ranked(k, a, "") }.also { it.plays++; it.minutes += m }
            }
            if (p.album.isNotBlank()) {
                val fa = names.firstOrNull() ?: ""
                val k = p.album.lowercase() + "|" + fa.lowercase()
                albums.getOrPut(k) { Ranked(k, p.album, fa) }.also { it.plays++; it.minutes += m }
            }
            byHour[t.hour] += m
            days[t.toLocalDate()] = (days[t.toLocalDate()] ?: 0.0) + m
            when (period) {
                is Period.Year -> timeline[t.monthValue - 1] = timeline[t.monthValue - 1].let { it.first to it.second + m }
                is Period.Month -> timeline.getOrNull(t.dayOfMonth - 1)?.let { timeline[t.dayOfMonth - 1] = it.first to it.second + m }
                Period.AllTime -> years[t.year] = (years[t.year] ?: 0.0) + m
            }
        }
        if (period == Period.AllTime) years.toSortedMap().forEach { (y, m) -> timeline.add("$y" to m) }
        fun rank(m: Map<String, Ranked>) = m.values.sortedWith(compareByDescending<Ranked> { it.plays }.thenByDescending { it.minutes }.thenBy { it.title }).take(50)
        val topArtists = rank(artists)
        val best = days.maxByOrNull { it.value }?.let { (d, m) -> "${d.dayOfMonth} ${MONTHS[d.monthValue - 1].take(3)} ${d.year}" to m }
        val newArtists = if (period == Period.AllTime) emptyList() else periodArtists.mapNotNull { k ->
            val f = firstSeen[k] ?: return@mapNotNull null
            if (f in lo..hi) (artists[k]?.title ?: k) to f else null
        }.sortedBy { it.second }.map { it.first }
        return Report(
            period, total, minutes, songs.size, artists.size, rank(songs), topArtists, rank(albums),
            timeline, byHour, best, days.size, newArtists, first?.let { it.title to it.artist },
        )
    }
}
