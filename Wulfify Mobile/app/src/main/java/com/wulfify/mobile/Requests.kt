package com.wulfify.mobile

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

// The details a new song gets.
data class SongInfo(
    val title: String, val artist: String, val album: String = "", val albumArtist: String = "",
    val year: String = "", val track: String = "",
)

// A song the PC was asked to download. state: wait, get (downloading), done, fail.
data class SongReq(
    val id: String, val hit: Hit, val info: SongInfo, val cut: Boolean, val want: Want?, val others: List<String>,
    val state: String = "wait", val note: String = "",
) {
    fun json(): JSONObject = JSONObject().put("id", id).put("video", hit.id).put("title", info.title).put("artist", info.artist)
        .put("album", info.album).put("album_artist", info.albumArtist).put("year", info.year).put("track", info.track)
        .put("cut", cut).put("others", JSONArray(others)).put("want", want?.json() ?: JSONObject.NULL)

    companion object {
        fun of(o: JSONObject) = SongReq(
            o.getString("id"), Hit.of(o.getJSONObject("hit")),
            SongInfo(o.optString("title"), o.optString("artist"), o.optString("album"), o.optString("album_artist"), o.optString("year"), o.optString("track")),
            o.optBoolean("cut"), o.optJSONObject("want")?.let { Want.of(it) },
            o.optJSONArray("others")?.let { a -> (0 until a.length()).map { a.getString(it) } } ?: emptyList(),
            o.optString("state", "wait"), o.optString("note"),
        )
    }
}

// Songs picked here and downloaded by Wulfify on the PC. They travel through Jellyfin, so the PC may be off
// or anywhere: it takes them when it is on. The desktop app's side of this is phone.rs.
//
// This phone writes only "wulfify-dlq-<device>" (the songs it still wants, listed in the shared preferences as
// "dq|<device>" = the time of the last change); the PC writes only "wulfify-dls" (how they are doing). A song
// the PC reports as done is taken off the list, which tells the PC it can forget it.
object Requests {
    var list by mutableStateOf(emptyList<SongReq>())
        private set
    // The PC that downloads: its name, and when it was last heard from (ms). 0 = never.
    var pcName by mutableStateOf("")
        private set
    var pcAt by mutableStateOf(0L)
        private set
    // The last try to reach the server failed; it is tried again.
    var offline by mutableStateOf(false)
        private set

    val open: List<SongReq> get() = list.filter { it.state == "wait" || it.state == "get" }
    // The PC reports every 5 minutes while it is on.
    val pcOn: Boolean get() = System.currentTimeMillis() - pcAt < 12 * 60_000L

    private var loaded = false
    // The list on the server is older than the one here.
    private var dirty = false
    private var announced = false
    private var sending: Job? = null
    private val talk = Mutex()

    private fun file() = File(Store.app.filesDir, "requests.json")
    private fun docId() = "wulfify-dlq-${Store.deviceId}"

    fun load() {
        if (loaded) return
        loaded = true
        val o = runCatching { JSONObject(file().readText()) }.getOrNull() ?: return
        list = o.optJSONArray("songs")?.let { a -> (0 until a.length()).mapNotNull { i -> runCatching { SongReq.of(a.getJSONObject(i)) }.getOrNull() } } ?: emptyList()
        dirty = o.optBoolean("dirty")
        announced = o.optBoolean("announced")
        pcName = o.optString("pc")
        pcAt = o.optLong("pcAt")
    }

    private fun save() {
        val o = JSONObject().put("dirty", dirty).put("announced", announced).put("pc", pcName).put("pcAt", pcAt)
            .put("songs", JSONArray(list.map { it.json().put("hit", it.hit.json()).put("state", it.state).put("note", it.note) }))
        val text = o.toString()
        Store.scope.launch(Dispatchers.IO) {
            synchronized(Requests) { runCatching { val tmp = File(file().path + ".tmp"); tmp.writeText(text); tmp.renameTo(file()) } }
        }
    }

    private fun changed() { dirty = true; save(); send() }

    fun requested(video: String) = list.any { it.hit.id == video && it.state != "fail" }

    private fun newId() = java.util.UUID.randomUUID().toString().replace("-", "").take(16)

    fun make(hit: Hit, info: SongInfo, cut: Boolean, want: Want?, hits: List<Hit>): SongReq {
        val w = want ?: Want(info.title, info.artist, info.album, hit.dur)
        // For when YouTube keeps this upload behind an age check. An explicit song is only replaced by another
        // explicit one: YouTube Music gives the censored version the same title.
        val others = hits.filter { it.id != hit.id && (it.explicit || !hit.explicit) && SongMatch.sameSound(w, it.title, it.artist, it.dur) }.map { it.id }.take(5)
        return SongReq(newId(), hit, info, cut, w, others)
    }

    fun add(songs: List<SongReq>) {
        load()
        if (songs.isEmpty()) return
        // Asking again for a song that failed replaces the old try.
        val again = songs.map { it.hit.id }.toSet()
        list = songs + list.filterNot { it.state == "fail" && it.hit.id in again }
        changed()
        val what = if (songs.size == 1) "\"${songs[0].info.title}\"" else "${songs.size} songs"
        Engine.toast(if (pcOn) "Your PC is getting $what" else "$what will download when your PC is on")
    }

    fun remove(ids: Set<String>) { list = list.filterNot { it.id in ids }; changed() }

    // A new id, because the PC is finished with the old one.
    fun retry(ids: Set<String>) {
        list = list.map { if (it.id in ids) it.copy(id = newId(), state = "wait", note = "") else it }
        changed()
    }

    fun clearDone() { list = list.filterNot { it.state == "done" }; save() }

    // Sends the list a moment after the last change, so picking ten songs is one message.
    private fun send() {
        sending?.cancel()
        sending = Store.scope.launch { delay(900); refresh() }
    }

    // Sends what changed here and reads how the PC is doing.
    suspend fun refresh() {
        load()
        val s = Store.firstJellyfin() ?: return
        talk.withLock {
            val push = dirty || !announced
            val snap = list.filter { it.state != "done" && it.state != "fail" }
            val body = if (snap.isEmpty()) "" else JSONObject().put("v", 1).put("songs", JSONArray(snap.map { it.json() })).toString()
            if (push) dirty = false
            val status = withContext(Dispatchers.IO) {
                runCatching {
                    if (push) {
                        JF.putText(s, docId(), body)
                        JF.setSharedPref(s, "dq|${Store.deviceId}", System.currentTimeMillis().toString())
                        runCatching { JF.pingOthers(s, "offsets") }
                    }
                    JF.getText(s, "wulfify-dls")
                }
            }
            offline = status.isFailure
            if (status.isFailure) { if (push) dirty = true; save(); return }
            if (push) announced = true
            val was = Triple(list, pcName, pcAt)
            apply(status.getOrDefault(""))
            if (push || was != Triple(list, pcName, pcAt)) save()
        }
    }

    private fun apply(text: String) {
        val o = runCatching { JSONObject(text) }.getOrNull() ?: return
        pcName = o.optString("name")
        pcAt = o.optLong("at")
        val songs = o.optJSONObject("songs") ?: return
        var done = 0; var off = false
        list = list.map { r ->
            val st = songs.optJSONObject(r.id)
            val now = st?.optString("s") ?: return@map r
            if (r.state == "done" || r.state == "fail" || (now == r.state && st.optString("e") == r.note)) return@map r
            if (now == "done") { done++; off = true }
            if (now == "fail") off = true
            r.copy(state = now, note = st.optString("e"))
        }
        // Finished songs come off the list on the server, and the library is read again shortly: Jellyfin has
        // been asked to scan by then.
        if (off) { dirty = true; send() }
        if (done > 0) {
            Engine.toast(if (done == 1) "A song you picked is ready" else "$done songs you picked are ready")
            Store.scope.launch { delay(20_000); Store.firstJellyfin()?.let { Library.sync(it, quiet = true) } }
        }
        // The list doesn't grow forever.
        val old = list.filter { it.state == "done" }.drop(100).map { it.id }.toSet()
        if (old.isNotEmpty()) list = list.filterNot { it.id in old }
    }

    // Called when the shared preferences are read anyway (on start, and now and then).
    fun checkSoon() {
        Store.scope.launch { load(); if (dirty || open.isNotEmpty()) refresh() }
    }
}
