package com.wulfify.mobile.ui

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Edit
import androidx.compose.material.icons.rounded.OpenInNew
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.wulfify.mobile.Hit
import com.wulfify.mobile.MusicFinder
import com.wulfify.mobile.PlaylistImport
import com.wulfify.mobile.Requests
import com.wulfify.mobile.SongInfo
import com.wulfify.mobile.SongMatch
import com.wulfify.mobile.SongReq
import com.wulfify.mobile.Store
import com.wulfify.mobile.Track
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

// ---- Add music: search YouTube or bring in a Spotify playlist; the PC downloads what is picked ----

private val AMBER = Color(255, 196, 92)
private val RED = Color(255, 128, 128)

// The details window of a song that is not in the library yet.
class SongInfoReq(val hit: Hit, val info: SongInfo, val button: String, val onDone: (SongInfo, Boolean) -> Unit)

@Composable
fun AddMusicPage() {
    var tab by rememberSaveable { mutableStateOf(0) }
    LaunchedEffect(Unit) {
        Requests.load(); PlaylistImport.load()
        // While this page is open: how the PC is doing, more often when something is on its way.
        while (true) { Requests.refresh(); delay(if (Requests.open.isNotEmpty() || Requests.pcAt == 0L) 5_000 else 30_000) }
    }
    Column(Modifier.fillMaxSize()) {
        BackBar("Add music")
        if (Store.firstJellyfin() == null) {
            EmptyNote("This needs your Jellyfin server, which passes the songs on to Wulfify on your PC. Add it in Settings.")
            return@Column
        }
        PcLine()
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 14.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            val n = Requests.open.size
            listOf("Search", "Spotify playlist", if (n > 0) "Picked $n" else "Picked").forEachIndexed { i, s -> Pill(s, active = tab == i, small = true) { tab = i } }
        }
        when (tab) { 0 -> SearchTab(); 1 -> PlaylistTab(); else -> PickedTab() }
    }
}

// Whether the PC is there to download.
@Composable
private fun PcLine() {
    // Looked at again now and then: a PC that goes off doesn't say so.
    val on by produceState(Requests.pcOn, Requests.pcAt) { while (true) { value = Requests.pcOn; delay(20_000) } }
    val name = Requests.pcName.ifEmpty { "Your PC" }
    val (dot, text) = when {
        Requests.offline -> RED to "Can't reach your Jellyfin server right now"
        on -> ACCENT to "$name is on and will download what you pick"
        Requests.pcAt == 0L -> MUTED to "Waiting to hear from your PC. It needs Wulfify 0.7.0 or newer, running."
        else -> AMBER to "$name is off. Songs you pick wait until it's on."
    }
    Row(Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(8.dp).clip(CircleShape).background(dot))
        Spacer(Modifier.width(8.dp))
        Muted(text, 12, maxLines = 2)
    }
}

@Composable
private fun Field(value: String, hint: String, icon: ImageVector, action: ImeAction, onGo: () -> Unit, onChange: (String) -> Unit) {
    val focus = LocalFocusManager.current
    Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 4.dp).glass(26.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(icon, null, tint = MUTED, modifier = Modifier.padding(start = 14.dp))
        TextField(
            value, onChange, Modifier.weight(1f), singleLine = true, placeholder = { Text(hint, color = MUTED, maxLines = 1, overflow = TextOverflow.Ellipsis) },
            keyboardOptions = KeyboardOptions(imeAction = action),
            keyboardActions = KeyboardActions(onAny = { focus.clearFocus(); onGo() }),
            colors = TextFieldDefaults.colors(
                focusedContainerColor = Color.Transparent, unfocusedContainerColor = Color.Transparent,
                focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
            ),
        )
        if (value.isNotEmpty()) SmallIcon(Icons.Rounded.Close, "Clear") { onChange("") }
    }
}

// A song row: picture, title, a line of details, an optional third line, and what is on the right.
@Composable
private fun SongLine(hit: Hit?, title: String, sub: String, extra: Pair<String, Color>? = null, onClick: (() -> Unit)? = null, right: @Composable () -> Unit = {}) {
    Row(
        Modifier.fillMaxWidth().clickable(enabled = onClick != null) { onClick?.invoke() }.padding(start = 14.dp, end = 6.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Cover(hit?.thumb, Modifier.size(48.dp))
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(title, color = TEXT, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Muted(sub)
            if (extra != null) Text(extra.first, color = extra.second, fontSize = 12.sp, lineHeight = 16.sp, maxLines = 3, overflow = TextOverflow.Ellipsis)
        }
        right()
    }
}

private fun dots(vararg s: String) = s.filter { it.isNotBlank() }.joinToString("  \u00b7  ")
private fun length(d: Double) = if (d > 0) fmtTime(d) else ""

@Composable
private fun Busy(text: String) {
    Row(Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        CircularProgressIndicator(Modifier.size(16.dp), color = ACCENT, strokeWidth = 2.dp)
        Spacer(Modifier.width(10.dp))
        Muted(text, 13)
    }
}

// ---- Search ----

private class Found(val hits: List<Hit>, val have: Set<String>, val error: String)

@Composable
private fun SearchTab() {
    var q by rememberSaveable { mutableStateOf("") }
    var asked by rememberSaveable { mutableStateOf("") }
    var music by rememberSaveable { mutableStateOf(true) }
    val found by produceState<Found?>(null, asked, music) {
        value = null
        if (asked.isBlank()) return@produceState
        val lib = Store.tracks
        value = withContext(Dispatchers.IO) {
            val r = runCatching { if (music) MusicFinder.songs(asked) else MusicFinder.videos(asked) }
            val hits = r.getOrDefault(emptyList()).take(30)
            Found(hits, inLibrary(hits, lib), if (r.isFailure) "Could not reach YouTube. Check your connection and try again." else if (hits.isEmpty()) "Nothing found." else "")
        }
    }
    Column(Modifier.fillMaxSize()) {
        Field(q, "Search YouTube", Icons.Rounded.Search, ImeAction.Search, { asked = q.trim() }) { q = it }
        Row(Modifier.padding(horizontal = 14.dp, vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Pill("Songs", active = music, small = true) { music = true }
            Pill("All videos", active = !music, small = true) { music = false }
        }
        val f = found
        if (asked.isBlank()) { EmptyNote("Find a song, tap it to check its details, and your PC downloads it into your library."); return@Column }
        if (f == null) { Busy("Searching"); return@Column }
        if (f.error.isNotEmpty()) { EmptyNote(f.error); return@Column }
        LazyColumn(contentPadding = PaddingValues(bottom = 12.dp)) {
            items(f.hits, key = { it.id }) { h ->
                val sent = Requests.requested(h.id)
                val have = h.id in f.have
                val note = if (sent) "Picked" to ACCENT else if (have) "You have this one" to MUTED else null
                SongLine(h, h.title, dots(h.artist, h.album, length(h.dur)), note, { pick(h, f.hits) }) {
                    Listen(h)
                    if (sent) Icon(Icons.Rounded.Check, "Picked", tint = ACCENT, modifier = Modifier.padding(9.dp).size(22.dp))
                    else SmallIcon(Icons.Rounded.Add, "Add") { pick(h, f.hits) }
                }
            }
        }
    }
}

private fun inLibrary(hits: List<Hit>, lib: List<Track>): Set<String> {
    val keys = lib.map { SongMatch.Key(it.title, it.artist, it.dur) }
    return hits.filter { h ->
        val (t, a) = MusicFinder.namesOf(h)
        val k = SongMatch.Key(t, a, h.dur)
        keys.any { SongMatch.have(k, it) == SongMatch.Have.YES }
    }.map { it.id }.toSet()
}

private fun pick(h: Hit, all: List<Hit>) {
    val (t, a) = MusicFinder.namesOf(h)
    Nav.songInfo = SongInfoReq(h, SongInfo(t, a, h.album), "Download on PC") { info, cut -> Requests.add(listOf(Requests.make(h, info, cut, null, all))) }
}

@Composable
private fun Listen(h: Hit) {
    val ctx = LocalContext.current
    SmallIcon(Icons.Rounded.OpenInNew, "Listen on YouTube") {
        runCatching { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("https://www.youtube.com/watch?v=${h.id}"))) }
    }
}

// ---- Spotify playlist ----

@Composable
private fun PlaylistTab() {
    val im = PlaylistImport
    val ctx = LocalContext.current
    var link by rememberSaveable { mutableStateOf("") }
    var tab by rememberSaveable { mutableStateOf(PlaylistImport.Tab.READY) }
    var open by remember { mutableStateOf(-1) }
    val csv = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) im.openCsv(fileName(ctx, uri)) {
            ctx.contentResolver.openInputStream(uri)?.use { String(it.readBytes(), Charsets.UTF_8) } ?: throw java.io.IOException("That file could not be opened.")
        }
    }
    val all = im.items
    val counts = remember(all) { all.groupingBy { it.tab }.eachCount() }
    fun n(t: PlaylistImport.Tab) = counts[t] ?: 0
    val rows = remember(all, tab) { all.indices.filter { all[it].tab == tab } }
    LazyColumn(contentPadding = PaddingValues(bottom = 12.dp)) {
        item {
            Field(link, "Paste a Spotify playlist link", Icons.Rounded.Search, ImeAction.Go, { if (link.isNotBlank()) im.openLink(link) }) { link = it }
            Row(Modifier.padding(horizontal = 14.dp, vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Pill("Find songs", primary = true, small = true) { if (link.isNotBlank()) im.openLink(link) }
                Pill("Open CSV", small = true) { csv.launch(arrayOf("text/*", "application/csv", "application/vnd.ms-excel", "application/octet-stream")) }
                if (all.isNotEmpty()) Pill("Close playlist", small = true) { open = -1; im.close() }
            }
            if (im.loading) Busy("Reading the playlist and comparing it with your library")
            if (im.error.isNotEmpty()) Text(im.error, Modifier.padding(horizontal = 18.dp, vertical = 6.dp), color = RED, fontSize = 13.sp)
        }
        if (all.isEmpty()) {
            if (!im.loading) item { EmptyNote("Wulfify finds the songs you don't have yet. You approve each one, and your PC downloads them. The playlist has to be public.") }
            return@LazyColumn
        }
        item {
            Column(Modifier.padding(horizontal = 18.dp, vertical = 6.dp)) {
                Text(im.name.ifEmpty { "Playlist" }, color = TEXT, fontSize = 18.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                val have = n(PlaylistImport.Tab.HAVE); val sent = n(PlaylistImport.Tab.SENT)
                var line = "${all.size + im.repeats} songs. You have $have"
                if (sent > 0) line += ", $sent picked"
                if (im.repeats > 0) line += ", ${im.repeats} in it twice"
                Muted(line, 13, maxLines = 2)
                if (im.cut) Text("Spotify only shares the first 100 songs this way. For the rest, open a CSV export.", color = AMBER, fontSize = 12.sp, lineHeight = 16.sp)
            }
            if (n(PlaylistImport.Tab.LOOKING) > 0) Busy("Finding ${n(PlaylistImport.Tab.LOOKING)} on YouTube")
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 14.dp, vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (t in listOf(PlaylistImport.Tab.READY, PlaylistImport.Tab.CHECK, PlaylistImport.Tab.HAVE, PlaylistImport.Tab.DENIED)) {
                    if (n(t) == 0 && t != PlaylistImport.Tab.READY && t != tab) continue
                    Pill("${t.label} ${n(t)}", active = tab == t, small = true) { tab = t; open = -1 }
                }
            }
            if (tab == PlaylistImport.Tab.READY && rows.size > 1) Box(Modifier.padding(horizontal = 14.dp, vertical = 4.dp)) {
                Pill("Download all ${rows.size}", primary = true) { open = -1; im.approve(rows) }
            }
            val about = when (tab) {
                PlaylistImport.Tab.READY -> if (rows.isEmpty() && im.finished) "All done. The songs you picked are under Picked." else "You don't have these, and a match was found."
                PlaylistImport.Tab.CHECK -> "You might have these already, or the match may be the wrong one."
                PlaylistImport.Tab.HAVE -> "Already in your library."
                else -> "You said no to these."
            }
            Muted(about, 12, Modifier.padding(horizontal = 18.dp, vertical = 4.dp), maxLines = 2)
        }
        items(rows, key = { it }) { i -> all.getOrNull(i)?.let { ImportRow(i, it, open == i) { open = if (open == i) -1 else i } } }
    }
}

private fun fileName(ctx: android.content.Context, uri: Uri): String = runCatching {
    ctx.contentResolver.query(uri, arrayOf(android.provider.OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
}.getOrNull()?.substringBeforeLast('.') ?: "Playlist"

@Composable
private fun ImportRow(i: Int, it: PlaylistImport.Item, open: Boolean, toggle: () -> Unit) {
    val im = PlaylistImport
    val h = it.hit
    val extra = when {
        it.state == "missing" -> "Nothing found on YouTube" to AMBER
        it.state != "found" || h == null -> null
        it.maybe.isNotEmpty() -> "You may have it: ${it.maybe}" to AMBER
        it.doubt.isNotEmpty() -> "Found: ${h.title} by ${h.artist} (${it.doubt})" to AMBER
        else -> null
    }
    SongLine(h, it.info.title, dots(it.info.artist, it.info.album, length(it.want.dur)), extra, toggle) {
        if (it.state == "found") {
            SmallIcon(Icons.Rounded.Close, "Deny") { im.deny(i) }
            SmallIcon(Icons.Rounded.Check, "Download") { im.approve(listOf(i)) }
        }
    }
    if (!open) return
    // Tapped: everything else that can be done with it.
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(start = 74.dp, end = 14.dp, bottom = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        val ctx = LocalContext.current
        if (it.state == "found" && h != null) {
            Pill("Edit", Icons.Rounded.Edit, small = true) { Nav.songInfo = SongInfoReq(h, it.info, "Keep") { info, _ -> im.edit(i, info) } }
            Pill("Listen", Icons.Rounded.OpenInNew, small = true) { runCatching { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("https://www.youtube.com/watch?v=${h.id}"))) } }
            if (it.maybe.isNotEmpty()) Pill("I have it", small = true) { im.haveIt(i) }
        }
        if (it.state == "missing") Pill("Deny", small = true) { im.deny(i) }
        if (it.state == "denied") Pill("Undo", small = true) { im.undo(i) }
        if (it.state == "have") Pill("Find it anyway", small = true) { im.undo(i) }
    }
    if (it.state != "found" && it.state != "missing") return
    var words by remember(i) { mutableStateOf("${it.want.artist.replace(',', ' ')} ${it.want.title}") }
    Box(Modifier.padding(start = 60.dp)) { Field(words, "Search with other words", Icons.Rounded.Search, ImeAction.Search, { if (words.isNotBlank()) im.search(i, words.trim()) }) { v -> words = v } }
    it.hits.forEachIndexed { k, o ->
        if (k != it.pick) Box(Modifier.padding(start = 46.dp)) {
            SongLine(o, o.title, dots(o.artist, length(o.dur)), null, { im.use(i, k) }) { Listen(o); Pill("Use", small = true) { im.use(i, k) }; Spacer(Modifier.width(8.dp)) }
        }
    }
}

// ---- Picked: how the PC is doing with them ----

@Composable
private fun PickedTab() {
    val list = Requests.list
    if (list.isEmpty()) { EmptyNote("Songs you pick show up here while your PC downloads them."); return }
    val failed = list.filter { it.state == "fail" }
    val done = list.count { it.state == "done" }
    LazyColumn(contentPadding = PaddingValues(bottom = 12.dp)) {
        if (failed.size > 1 || done > 0) item {
            Row(Modifier.padding(horizontal = 14.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (failed.size > 1) Pill("Try ${failed.size} again", Icons.Rounded.Refresh, primary = true, small = true) { Requests.retry(failed.map { it.id }.toSet()) }
                if (done > 0) Pill("Clear finished", small = true) { Requests.clearDone() }
            }
        }
        // What needs a look first, then what is under way, then what is finished.
        items(list.sortedBy { when (it.state) { "fail" -> 0; "get" -> 1; "wait" -> 2; else -> 3 } }, key = { it.id }) { r -> PickedRow(r) }
    }
}

@Composable
private fun PickedRow(r: SongReq) {
    val state = when (r.state) {
        "get" -> "Downloading" to ACCENT
        "done" -> "In your library" to MUTED
        "fail" -> r.note.ifEmpty { "Download failed" } to RED
        else -> (if (Requests.pcOn) "Waiting its turn" else "Waiting for your PC") to MUTED
    }
    SongLine(r.hit, r.info.title, dots(r.info.artist, r.info.album), state) {
        when (r.state) {
            "done" -> Icon(Icons.Rounded.Check, null, tint = ACCENT, modifier = Modifier.padding(9.dp).size(22.dp))
            "get" -> CircularProgressIndicator(Modifier.padding(11.dp).size(18.dp), color = ACCENT, strokeWidth = 2.dp)
            else -> {
                if (r.state == "fail") SmallIcon(Icons.Rounded.Refresh, "Try again") { Requests.retry(setOf(r.id)) }
                SmallIcon(Icons.Rounded.Close, "Remove") { Requests.remove(setOf(r.id)) }
            }
        }
    }
}

// ---- Details of a song before it is downloaded ----

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SongInfoSheet() {
    val r = Nav.songInfo ?: return
    var info by remember(r) { mutableStateOf(r.info) }
    var cut by remember(r) { mutableStateOf(true) }
    ModalBottomSheet({ Nav.songInfo = null }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = SHEET) {
        Column(Modifier.verticalScroll(rememberScrollState()).imePadding().navigationBarsPadding().padding(horizontal = 20.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Cover(r.hit.thumb, Modifier.size(64.dp))
                Spacer(Modifier.width(14.dp))
                Column(Modifier.weight(1f)) {
                    Text("Song details", color = TEXT, fontSize = 18.sp, fontWeight = FontWeight.Bold)
                    Muted(dots(r.hit.title, length(r.hit.dur)), 12, maxLines = 2)
                }
            }
            Spacer(Modifier.height(8.dp))
            EditField("Title", info.title) { info = info.copy(title = it) }
            EditField("Artists (separate with commas)", info.artist) { info = info.copy(artist = it) }
            EditField("Album", info.album) { info = info.copy(album = it) }
            EditField("Album artist", info.albumArtist) { info = info.copy(albumArtist = it) }
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Box(Modifier.weight(1f)) { EditField("Year", info.year) { v -> info = info.copy(year = v.filter { it.isDigit() }.take(4)) } }
                Box(Modifier.weight(1f)) { EditField("Track number", info.track) { v -> info = info.copy(track = v.filter { it.isDigit() }.take(3)) } }
            }
            Muted("Leave the album or year empty and your PC fills them in if YouTube Music knows them.", 12, Modifier.padding(vertical = 4.dp), maxLines = 2)
            if (r.button != "Keep") Row(Modifier.fillMaxWidth().clickable { cut = !cut }.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Cut out talking and skits", color = TEXT, fontSize = 15.sp)
                    Muted("Uses SponsorBlock, for music videos mostly", 12)
                }
                Switch(cut, { cut = it }, colors = SwitchDefaults.colors(checkedTrackColor = ACCENT, checkedThumbColor = onColor(ACCENT)))
            }
            Row(Modifier.fillMaxWidth().padding(top = 8.dp, bottom = 16.dp), horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.End)) {
                Pill("Cancel") { Nav.songInfo = null }
                Pill(r.button, primary = true) {
                    if (info.title.isNotBlank()) {
                        r.onDone(info.copy(title = info.title.trim(), artist = info.artist.trim(), album = info.album.trim(), albumArtist = info.albumArtist.trim()), cut)
                        Nav.songInfo = null
                    }
                }
            }
        }
    }
}
