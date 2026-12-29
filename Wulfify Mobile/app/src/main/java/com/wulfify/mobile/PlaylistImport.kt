package com.wulfify.mobile

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.util.concurrent.atomic.AtomicInteger

// Bringing in a Spotify playlist: its songs are compared with the library, the missing ones are looked up on
// YouTube, and each is approved here before the PC downloads it. The same steps as in the desktop app.
object PlaylistImport {
    enum class Tab(val label: String) { READY("Ready"), CHECK("Check"), HAVE("You have"), DENIED("Denied"), LOOKING(""), SENT("") }

    // state: find, found, missing, have, denied, sent. `doubt` = what is off about the result ("" = nothing),
    // `maybe` = a library song that may be the same.
    data class Item(
        val want: Want, val info: SongInfo, val state: String, val hits: List<Hit> = emptyList(), val pick: Int = 0,
        val doubt: String = "", val maybe: String = "", val edited: Boolean = false,
    ) {
        val hit: Hit? get() = hits.getOrNull(pick)
        val tab: Tab get() = when (state) {
            "have" -> Tab.HAVE
            "denied" -> Tab.DENIED
            "find" -> Tab.LOOKING
            "sent" -> Tab.SENT
            "found" -> if (doubt.isEmpty() && maybe.isEmpty()) Tab.READY else Tab.CHECK
            else -> Tab.CHECK
        }
    }

    var name by mutableStateOf("")
        private set
    var cut by mutableStateOf(false)
        private set
    var repeats by mutableStateOf(0)
        private set
    var items by mutableStateOf(emptyList<Item>())
        private set
    var loading by mutableStateOf(false)
        private set
    var error by mutableStateOf("")

    private var job: Job? = null
    private var saving: Job? = null
    private var loaded = false

    private fun file() = File(Store.app.filesDir, "import.json")

    fun openLink(link: String) = start { MusicFinder.fetch(link) }

    fun openCsv(name: String, read: () -> String) = start { MusicFinder.parseCsv(name, read()) }

    private fun start(read: () -> WantList) {
        if (loading) return
        loading = true; error = ""
        val lib = Store.tracks
        val asked = Requests.list.filter { it.state != "fail" }
        Store.scope.launch {
            val r = withContext(Dispatchers.IO) { runCatching { compare(read(), lib, asked) } }
            loading = false
            r.onSuccess { (list, found, twice) ->
                name = list.name; cut = list.cut; repeats = twice; items = found
                changed(); look()
            }.onFailure { error = (it as? IOException)?.message ?: "That playlist could not be read." }
        }
    }

    private fun compare(l: WantList, lib: List<Track>, asked: List<SongReq>): Triple<WantList, List<Item>, Int> {
        val keys = lib.map { SongMatch.Key(it.title, it.artist, it.dur) }
        val onTheWay = asked.map { SongMatch.Key(it.want ?: Want(it.info.title, it.info.artist)) }
        val seen = ArrayList<SongMatch.Key>()
        val out = ArrayList<Item>()
        for (w in l.songs) {
            val k = SongMatch.Key(w)
            // The same song twice in the playlist is needed once.
            if (seen.any { SongMatch.have(k, it) == SongMatch.Have.YES }) continue
            seen.add(k)
            val info = SongInfo(w.title, w.artist, w.album)
            if (onTheWay.any { SongMatch.have(k, it) == SongMatch.Have.YES }) { out.add(Item(w, info, "sent")); continue }
            var maybe = ""; var have = false
            for ((i, x) in keys.withIndex()) when (SongMatch.have(k, x)) {
                SongMatch.Have.YES -> { have = true; break }
                SongMatch.Have.MAYBE -> if (maybe.isEmpty()) maybe = "${lib[i].title} by ${lib[i].artist}"
                SongMatch.Have.NO -> {}
            }
            out.add(Item(w, info, if (have) "have" else "find", maybe = if (have) "" else maybe))
        }
        return Triple(l, out, l.songs.size - out.size)
    }

    private fun set(i: Int, f: (Item) -> Item) { items = items.mapIndexed { k, it -> if (k == i) f(it) else it } }

    private fun choose(it: Item, k: Int): Item {
        val h = it.hits.getOrNull(k) ?: return it
        val album = if (it.edited || it.want.album.isNotEmpty()) it.info.album else h.album
        return it.copy(pick = k, doubt = SongMatch.doubt(SongMatch.Key(it.want), h.title, h.artist, h.dur), info = it.info.copy(album = album))
    }

    // Looks up every song that has not been yet, a few at a time: quick, without YouTube taking it for a robot.
    fun look() {
        job?.cancel()
        val todo = items.indices.filter { items[it].state == "find" }
        if (todo.isEmpty()) return
        val next = AtomicInteger(0)
        job = Store.scope.launch {
            repeat(3) {
                launch {
                    while (true) {
                        val i = todo.getOrNull(next.getAndIncrement()) ?: break
                        val w = items.getOrNull(i)?.want ?: break
                        var r: Result<List<Hit>>
                        while (true) {
                            r = withContext(Dispatchers.IO) { runCatching { MusicFinder.lookUp(w) } }
                            // No signal is not the same as not found: wait for it.
                            if (r.exceptionOrNull() !is IOException || online()) break
                            delay(15_000)
                        }
                        // Scored off the main thread: a list of hundreds would make scrolling stutter.
                        val hits = r.getOrDefault(emptyList())
                        val now = items.getOrNull(i) ?: break
                        val res = withContext(Dispatchers.Default) { if (hits.isEmpty()) now.copy(state = "missing") else choose(now.copy(state = "found", hits = hits), 0) }
                        set(i) { if (it.state == "find") res else it }
                        changed()
                    }
                }
            }
        }
    }

    private fun online(): Boolean {
        val cm = Store.app.getSystemService(android.content.Context.CONNECTIVITY_SERVICE) as android.net.ConnectivityManager
        return cm.getNetworkCapabilities(cm.activeNetwork)?.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_INTERNET) == true
    }

    // Search one song again with your own words.
    fun search(i: Int, words: String) {
        val w = items.getOrNull(i)?.want ?: return
        set(i) { it.copy(state = "find", hits = emptyList()) }
        Store.scope.launch {
            val k = SongMatch.Key(w)
            val hits = withContext(Dispatchers.IO) {
                val a = runCatching { MusicFinder.songs(words) }.getOrDefault(emptyList()).take(6)
                val b = runCatching { MusicFinder.videos(words) }.getOrDefault(emptyList()).take(6)
                (a + b).distinctBy { it.id }.sortedByDescending { SongMatch.score(k, it.title, it.artist, it.dur) }
            }
            set(i) { if (hits.isEmpty()) it.copy(state = "missing") else choose(it.copy(state = "found", hits = hits), 0) }
            changed()
        }
    }

    // Picked by hand: that settles it.
    fun use(i: Int, k: Int) { set(i) { choose(it, k).copy(doubt = "", maybe = "") }; changed() }

    fun edit(i: Int, info: SongInfo) { set(i) { it.copy(info = info, edited = true) }; changed() }

    fun deny(i: Int) { set(i) { it.copy(state = "denied") }; changed() }

    fun haveIt(i: Int) { set(i) { it.copy(state = "have") }; changed() }

    // Denied, or "you have" that isn't right: back in the list.
    fun undo(i: Int) {
        set(i) { it.copy(state = if (it.hits.isEmpty()) "find" else "found", maybe = "") }
        changed()
        if (items.getOrNull(i)?.state == "find") look()
    }

    fun approve(which: List<Int>) {
        val songs = which.mapNotNull { i -> items.getOrNull(i)?.takeIf { it.state == "found" }?.let { it to (it.hit ?: return@mapNotNull null) } }
            .map { (it, h) -> Requests.make(h, it.info, true, it.want, it.hits) }
        val set = which.toSet()
        items = items.mapIndexed { i, it -> if (i in set && it.state == "found") it.copy(state = "sent", hits = emptyList()) else it }
        changed()
        Requests.add(songs)
    }

    // Every song is dealt with.
    val finished: Boolean get() = items.isNotEmpty() && items.all { it.state == "sent" || it.state == "have" || it.state == "denied" }

    fun close() {
        job?.cancel()
        items = emptyList(); name = ""; cut = false; repeats = 0; error = ""
        saving?.cancel()
        Store.scope.launch(Dispatchers.IO) { synchronized(PlaylistImport) { file().delete() } }
    }

    // Android can end the app at any time, so an open import is kept in a file.
    private fun changed() {
        if (saving?.isActive == true) return
        saving = Store.scope.launch {
            delay(1500)
            val snap = items
            if (snap.isEmpty()) return@launch
            val head = JSONObject().put("name", name).put("cut", cut).put("repeats", repeats)
            withContext(Dispatchers.IO) {
                val a = JSONArray()
                for (it in snap) a.put(
                    JSONObject().put("want", it.want.json()).put("state", it.state).put("pick", it.pick).put("doubt", it.doubt).put("maybe", it.maybe).put("edited", it.edited)
                        .put("title", it.info.title).put("artist", it.info.artist).put("album", it.info.album).put("albumArtist", it.info.albumArtist)
                        .put("year", it.info.year).put("track", it.info.track).put("hits", JSONArray(it.hits.map { h -> h.json() })),
                )
                synchronized(PlaylistImport) { runCatching { val tmp = File(file().path + ".tmp"); tmp.writeText(head.put("items", a).toString()); tmp.renameTo(file()) } }
            }
        }
    }

    fun load() {
        if (loaded) return
        loaded = true
        Store.scope.launch {
            val r = withContext(Dispatchers.IO) {
                runCatching {
                    val o = JSONObject(file().readText())
                    val a = o.getJSONArray("items")
                    o to (0 until a.length()).map { i ->
                        val x = a.getJSONObject(i)
                        val h = x.getJSONArray("hits")
                        Item(
                            Want.of(x.getJSONObject("want")),
                            SongInfo(x.optString("title"), x.optString("artist"), x.optString("album"), x.optString("albumArtist"), x.optString("year"), x.optString("track")),
                            x.optString("state", "find"), (0 until h.length()).map { Hit.of(h.getJSONObject(it)) }, x.optInt("pick"),
                            x.optString("doubt"), x.optString("maybe"), x.optBoolean("edited"),
                        )
                    }
                }.getOrNull()
            } ?: return@launch
            if (items.isNotEmpty() || loading) return@launch
            val (o, list) = r
            name = o.optString("name"); cut = o.optBoolean("cut"); repeats = o.optInt("repeats"); items = list
            if (finished) close() else look()
        }
    }
}
