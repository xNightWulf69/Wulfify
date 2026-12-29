package com.wulfify.mobile.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Album
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.AutoAwesome
import androidx.compose.material.icons.rounded.DownloadDone
import androidx.compose.material.icons.rounded.HealthAndSafety
import androidx.compose.material.icons.rounded.Person
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.wulfify.mobile.Downloads
import com.wulfify.mobile.Engine
import com.wulfify.mobile.Health
import com.wulfify.mobile.JF
import com.wulfify.mobile.Requests
import com.wulfify.mobile.Stats
import com.wulfify.mobile.Store
import com.wulfify.mobile.Track
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.time.LocalTime

// ---- Home: greeting, shortcut tiles and recently played (like the desktop app's Home) ----

private class HomeTile(val key: String, val label: String, val icon: ImageVector, val banner: Int, val open: () -> Unit)

@Composable
fun HomePage() {
    val tiles = listOf(
        HomeTile("albums", "Albums", Icons.Rounded.Album, 2) { Nav.tab = Nav.ALBUMS },
        HomeTile("artists", "Artists", Icons.Rounded.Person, 3) { Nav.tab = Nav.ARTISTS },
        HomeTile("downloaded", "Downloaded", WulfIcons.Downloaded, 1) { Nav.tab = Nav.LIBRARY; Nav.detail = Detail.Downloaded },
        HomeTile("wrapped", "Your Wrapped", Icons.Rounded.AutoAwesome, 0) { Nav.tab = Nav.WRAPPED },
        HomeTile("health", "Library health", Icons.Rounded.HealthAndSafety, 1) { Nav.tab = Nav.HEALTH },
        HomeTile("settings", "Settings", Icons.Rounded.Settings, 3) { Nav.settingsTab = -1; Nav.showSettings = true },
    )
    // Stats.version changes after every counted play, so the list refreshes by itself.
    val ver = Stats.version
    val recent by produceState(emptyList<Track>(), ver, Store.tracks) {
        value = withContext(Dispatchers.IO) { Stats.recent(30) }.mapNotNull { Engine.lookup(it.key) }.take(15)
    }
    val hour = LocalTime.now().hour
    val greeting = when (hour) { in 5..11 -> "Good morning"; in 12..17 -> "Good afternoon"; else -> "Good evening" }
    Column(Modifier.fillMaxSize()) {
        TopBar("Wulfify")
        LazyColumn(contentPadding = PaddingValues(bottom = 12.dp)) {
            item { Title(greeting, 26, Modifier.padding(start = 18.dp, top = 8.dp, bottom = 10.dp)) }
            item { AddMusicRow() }
            items(tiles.chunked(2)) { row ->
                Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 5.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    row.forEach { t -> Box(Modifier.weight(1f)) { HomeTileView(t) } }
                }
            }
            item { Section("Recently played") }
            if (recent.isEmpty()) item { EmptyNote("Songs you listen to show up here.") }
            items(recent, key = { "r:" + it.key }) { t ->
                TrackRow(t, false, onClick = { Engine.playList(recent, t) }, onLong = { Nav.menu = TrackMenuReq(t, null) }, onMenu = { Nav.menu = TrackMenuReq(t, null) })
            }
        }
    }
}

// The way to new songs: a bar above the tiles.
@Composable
private fun AddMusicRow() {
    val n = Requests.open.size
    androidx.compose.runtime.LaunchedEffect(Unit) { Requests.load() }
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 5.dp).glass(18.dp).clickable { Nav.tab = Nav.ADD }.padding(horizontal = 14.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Rounded.Add, null, tint = ACCENT, modifier = Modifier.size(24.dp))
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text("Add music", color = TEXT, fontSize = 15.sp, fontWeight = FontWeight.Bold)
            Muted(if (n > 0) "$n on the way" else "Search YouTube or bring in a Spotify playlist")
        }
    }
}

// A tile with a picture; long press to use your own picture (PNG, JPEG or WebP).
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun HomeTileView(t: HomeTile) {
    val ctx = LocalContext.current
    val key = "home:" + t.key
    var menu by remember { mutableStateOf(false) }
    val pick = rememberImagePicker({ Style.bannerName(key) }) { path -> if (path != null) Style.setBanner(key, path) }
    val own = Style.existing(Style.theme.banners[key])
    Box(
        Modifier.fillMaxWidth().aspectRatio(1.7f).clip(RoundedCornerShape(18.dp))
            .combinedClickable(onClick = t.open, onLongClick = { menu = true }),
    ) {
        Banner(t.banner, Modifier.fillMaxSize(), own)
        Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(Color(0, 0, 0, 30), Color(0, 0, 0, 170)))))
        Row(Modifier.align(Alignment.BottomStart).padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(t.icon, null, tint = Color.White, modifier = Modifier.size(20.dp))
            Spacer(Modifier.width(8.dp))
            Text(t.label, color = Color.White, fontSize = 15.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        DropdownMenu(menu, { menu = false }) {
            DropdownMenuItem({ Text("Change picture") }, { menu = false; pick() })
            if (own != null) DropdownMenuItem({ Text("Use default picture") }, { menu = false; Style.clearBanner(ctx, key) })
        }
    }
}

// Page header with a back arrow to Home.
@Composable
fun BackBar(title: String) {
    Row(Modifier.fillMaxWidth().padding(start = 4.dp, end = 8.dp, top = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(44.dp).clip(CircleShape).clickable { Nav.tab = Nav.HOME }, contentAlignment = Alignment.Center) {
            Icon(Icons.Rounded.ArrowBack, "Back", tint = TEXT)
        }
        Text(title, color = TEXT, fontSize = 22.sp, fontWeight = FontWeight.Bold, modifier = Modifier.weight(1f))
    }
}

// ---- Liked songs as its own tab ----
@Composable
fun LikedPage() {
    Column(Modifier.fillMaxSize()) {
        TopBar("Liked songs")
        val tracks = Store.liked.entries.sortedByDescending { it.value }.mapNotNull { Engine.lookup(it.key) }
        TrackListPage("PLAYLIST", "Liked songs", "${tracks.size} tracks \u00b7 ${fmtTotal(tracks.sumOf { it.dur })}", 1, null, false, tracks, bannerKey = "liked")
    }
}

// ---- Your Wrapped ----
@Composable
fun WrappedPage() {
    var periodIdx by rememberSaveable { mutableStateOf(0) }
    var topKind by rememberSaveable { mutableStateOf(0) }
    val ver = Stats.version
    val plays by produceState(emptyList<Stats.Play>(), ver) { value = withContext(Dispatchers.IO) { Stats.loadAll() } }
    val periods = remember(plays) {
        val now = Stats.thisYear() as Stats.Period.Year
        listOf(Stats.thisYear(), Stats.thisMonth(), Stats.Period.AllTime) +
            Stats.years(plays).filter { it != now.y }.map { Stats.Period.Year(it) }
    }
    val period = periods.getOrElse(periodIdx) { periods[0] }
    val rep by produceState<Stats.Report?>(null, plays, period) { value = withContext(Dispatchers.Default) { Stats.report(plays, period) } }
    Column(Modifier.fillMaxSize()) {
        BackBar("Your Wrapped")
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 14.dp, vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            periods.forEachIndexed { i, p ->
                val label = when (i) { 0 -> "This year"; 1 -> "This month"; else -> p.label() }
                Pill(label, active = i == periodIdx, small = true) { periodIdx = i }
            }
        }
        val r = rep
        if (r == null) return@Column
        LazyColumn(contentPadding = PaddingValues(bottom = 16.dp)) {
            if (r.plays == 0) {
                item { EmptyNote("Nothing listened to in ${period.label()} yet. Songs count after 30 seconds of listening.") }
                return@LazyColumn
            }
            item {
                Column(Modifier.padding(horizontal = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        StatCard("Minutes listened", "%,d".format(r.minutes.toLong()), Modifier.weight(1f))
                        StatCard("Plays", "%,d".format(r.plays), Modifier.weight(1f))
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        StatCard("Songs", "%,d".format(r.songs), Modifier.weight(1f))
                        StatCard("Artists", "%,d".format(r.artistsCount), Modifier.weight(1f))
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        StatCard("Days listened", "%,d".format(r.daysListened), Modifier.weight(1f))
                        StatCard("Biggest day", r.bestDay?.let { "${it.second.toLong()} min" } ?: "-", Modifier.weight(1f), r.bestDay?.first)
                    }
                }
            }
            r.firstSong?.let { f -> item { Muted("First song of ${period.label()}: ${f.first} \u00b7 ${f.second}", 13, Modifier.padding(start = 18.dp, top = 10.dp), maxLines = 2) } }
            item { Section("Top") }
            item {
                Row(Modifier.padding(horizontal = 14.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    listOf("Songs", "Artists", "Albums").forEachIndexed { i, s -> Pill(s, active = topKind == i, small = true) { topKind = i } }
                }
            }
            val list = when (topKind) { 0 -> r.topSongs; 1 -> r.topArtists; else -> r.topAlbums }.take(10)
            items(list.size) { i -> RankedRow(i + 1, list[i], topKind) }
            if (r.timeline.isNotEmpty()) {
                item { Section(if (period is Stats.Period.AllTime) "Minutes by year" else if (period is Stats.Period.Year) "Minutes by month" else "Minutes by day") }
                item { Bars(r.timeline.map { it.second }, r.timeline.map { it.first }, Modifier.padding(horizontal = 14.dp)) }
            }
            item { Section("When you listen") }
            item { Bars(r.byHour.toList(), (0..23).map { if (it % 6 == 0) "$it" else "" }, Modifier.padding(horizontal = 14.dp)) }
            if (r.newArtists.isNotEmpty()) {
                item { Section("New artists you found") }
                item { Muted(r.newArtists.take(30).joinToString(", "), 14, Modifier.padding(horizontal = 18.dp), maxLines = 8) }
            }
        }
    }
}

@Composable
private fun StatCard(label: String, value: String, modifier: Modifier = Modifier, sub: String? = null) {
    Column(modifier.glass(16.dp).padding(14.dp)) {
        Muted(label, 12)
        Text(value, color = TEXT, fontSize = 24.sp, fontWeight = FontWeight.Bold, maxLines = 1)
        if (sub != null) Muted(sub, 11)
    }
}

@Composable
private fun RankedRow(n: Int, r: Stats.Ranked, kind: Int) {
    val t = if (kind == 0) Engine.lookup(r.key) else null
    Row(
        Modifier.fillMaxWidth().clickable(enabled = t != null) { if (t != null) Engine.playList(listOf(t), t) }.padding(horizontal = 14.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("$n", color = if (n <= 3) ACCENT else MUTED, fontSize = 16.sp, fontWeight = FontWeight.Bold, modifier = Modifier.width(30.dp))
        if (kind == 0) { TrackCover(t, Modifier.size(44.dp), size = 200); Spacer(Modifier.width(12.dp)) }
        Column(Modifier.weight(1f)) {
            Text(r.title, color = TEXT, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (r.sub.isNotEmpty()) Muted(r.sub)
        }
        Muted("${r.plays} play${if (r.plays == 1) "" else "s"}", 12)
    }
}

// Simple bar chart; labels under the bars (blank labels are skipped).
@Composable
private fun Bars(values: List<Double>, labels: List<String>, modifier: Modifier = Modifier) {
    val max = (values.maxOrNull() ?: 0.0).coerceAtLeast(0.001)
    Column(modifier.fillMaxWidth().glass(16.dp).padding(12.dp)) {
        Row(Modifier.fillMaxWidth().height(110.dp), horizontalArrangement = Arrangement.spacedBy(2.dp), verticalAlignment = Alignment.Bottom) {
            values.forEach { v ->
                val f = (v / max).toFloat().coerceIn(0f, 1f)
                Box(Modifier.weight(1f).fillMaxHeight(), contentAlignment = Alignment.BottomCenter) {
                    Box(Modifier.fillMaxWidth().fillMaxHeight(maxOf(f, 0.02f)).clip(RoundedCornerShape(3.dp)).background(if (v > 0) ACCENT else ART_BG))
                }
            }
        }
        Row(Modifier.fillMaxWidth().padding(top = 4.dp), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            labels.forEach { l -> Box(Modifier.weight(1f), contentAlignment = Alignment.Center) { if (l.isNotEmpty() && labels.size <= 24) Text(l, color = MUTED, fontSize = 9.sp, maxLines = 1) } }
        }
    }
}

// ---- Library health ----
@Composable
fun HealthPage() {
    val scope = rememberCoroutineScope()
    var kind by rememberSaveable { mutableStateOf(0) }
    var confirm by remember { mutableStateOf<List<Track>?>(null) }
    var busy by remember { mutableStateOf(false) }
    val scan by produceState<Health.Scan?>(null, Store.tracks) { value = withContext(Dispatchers.Default) { Health.scan(Store.tracks) } }
    Column(Modifier.fillMaxSize()) {
        BackBar("Library health")
        val s = scan
        if (s == null) { EmptyNote("Checking ${Store.tracks.size} songs..."); return@Column }
        Muted(if (s.issues == 0) "All ${s.songs} songs look good." else "${s.issues} thing(s) to look at in ${s.songs} songs.", 13, Modifier.padding(start = 18.dp, bottom = 6.dp))
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 14.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Pill("Duplicates (${s.dups.size})", active = kind == 0, small = true) { kind = 0 }
            Pill("Missing details (${s.missing.size})", active = kind == 1, small = true) { kind = 1 }
            Pill("No length (${s.broken.size})", active = kind == 2, small = true) { kind = 2 }
        }
        LazyColumn(contentPadding = PaddingValues(bottom = 16.dp)) {
            when (kind) {
                0 -> {
                    if (s.dups.isEmpty()) item { EmptyNote("No duplicate songs found.") }
                    else item {
                        val extras = s.dups.flatMap { g -> g.items.filter { it.key != g.keep } }
                        Row(Modifier.padding(horizontal = 14.dp, vertical = 6.dp)) {
                            Pill("Delete all extra copies (${extras.size})", primary = true) { confirm = extras }
                        }
                    }
                    items(s.dups, key = { "d:" + it.items.first().key }) { g ->
                        Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 5.dp).glass(16.dp).padding(vertical = 6.dp)) {
                            Text(g.title, color = TEXT, fontSize = 15.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(horizontal = 12.dp))
                            Muted("${g.artist} \u00b7 ${g.items.size} copies", 12, Modifier.padding(horizontal = 12.dp))
                            g.items.forEach { t -> HealthRow(t, if (t.key == g.keep) "Keep" else null, detail(t)) { confirm = listOf(t) } }
                        }
                    }
                }
                1 -> {
                    if (s.missing.isEmpty()) item { EmptyNote("Every song has its details.") }
                    items(s.missing, key = { "m:" + it.track.key }) { m ->
                        HealthRow(m.track, null, "Missing " + m.what.joinToString(", "), onEdit = if (m.track.kind == "jf") ({ Nav.editTrack = m.track }) else null, onDelete = null)
                    }
                }
                else -> {
                    if (s.broken.isEmpty()) item { EmptyNote("No songs without a length.") }
                    items(s.broken, key = { "b:" + it.key }) { t -> HealthRow(t, null, detail(t)) { confirm = listOf(t) } }
                }
            }
        }
    }
    confirm?.let { list ->
        val server = list.count { it.kind == "jf" }
        val other = list.size - server
        AlertDialog(
            onDismissRequest = { if (!busy) confirm = null },
            title = { Text(if (list.size == 1) "Delete this song?" else "Delete ${list.size} songs?") },
            text = {
                Text(buildString {
                    if (server > 0) append("$server song(s) will be deleted from your Jellyfin server and its disk. This can't be undone. Jellyfin needs \"Allow media deletion\" turned on for your user.")
                    if (other > 0) { if (isNotEmpty()) append("\n\n"); append("$other song(s) not on Jellyfin will only be removed from Wulfify's library; the files stay where they are.") }
                })
            },
            confirmButton = {
                TextButton(enabled = !busy, onClick = {
                    busy = true
                    scope.launch {
                        val gone = deleteTracks(list)
                        busy = false; confirm = null
                        Engine.toast(if (gone == list.size) "Deleted ${gone} song(s)" else "Deleted $gone of ${list.size}; the rest failed (check \"Allow media deletion\")")
                    }
                }) { Text(if (busy) "Deleting..." else "Delete") }
            },
            dismissButton = { TextButton(enabled = !busy, onClick = { confirm = null }) { Text("Cancel") } },
        )
    }
}

private fun detail(t: Track): String = buildString {
    append(if (t.dur > 0.5) fmtTime(t.dur) else "0:00")
    if (t.album.isNotBlank()) append(" \u00b7 ").append(t.album)
    append(" \u00b7 ").append(when (t.kind) { "jf" -> "Jellyfin"; "sub" -> "Subsonic"; else -> "This phone" })
}

@Composable
private fun HealthRow(t: Track, tag: String?, sub: String, onEdit: (() -> Unit)? = null, onDelete: (() -> Unit)?) {
    Row(Modifier.fillMaxWidth().clickable { onEdit?.invoke() ?: Engine.playList(listOf(t), t) }.padding(horizontal = 12.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        TrackCover(t, Modifier.size(44.dp), size = 200)
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(t.title.ifBlank { "(no title)" }, color = TEXT, fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                if (tag != null) {
                    Spacer(Modifier.width(6.dp))
                    Text(tag, color = ACCENT, fontSize = 11.sp, fontWeight = FontWeight.Bold)
                }
            }
            Muted(sub, 12)
        }
        if (onEdit != null) TextButton(onEdit) { Text("Edit", color = ACCENT) }
        if (onDelete != null && tag == null) TextButton(onDelete) { Text("Delete", color = MUTED) }
    }
}

// Deletes Jellyfin songs on the server; other songs are only taken out of the library. Returns how many went.
private suspend fun deleteTracks(list: List<Track>): Int {
    val gone = HashSet<String>()
    withContext(Dispatchers.IO) {
        for (t in list) {
            if (t.kind == "jf") {
                val s = Store.server(t.serverId) ?: continue
                if (runCatching { JF.deleteItem(s, t.itemId) }.isSuccess) gone.add(t.key)
            } else gone.add(t.key)
        }
    }
    if (gone.isEmpty()) return 0
    val dl = list.filter { it.key in gone && it.key in Store.downloaded }
    if (dl.isNotEmpty()) Downloads.remove(dl)
    Store.tracks = Store.tracks.filter { it.key !in gone }
    Store.playlists = Store.playlists.map { p -> p.copy(keys = p.keys.filter { it !in gone }) }
    Store.liked = Store.liked.filterKeys { it !in gone }
    Store.saveLater()
    return gone.size
}

// ---- Asks before removing downloads, so a stray tap can't wipe them ----
@Composable
fun RemoveDownloadsDialog() {
    val list = Downloads.confirmRemove ?: return
    AlertDialog(
        onDismissRequest = { Downloads.confirmRemove = null },
        title = { Text(if (list.size == 1) "Remove this download?" else "Remove ${list.size} downloads?") },
        text = { Text(if (list.size == 1) "\"${list[0].title}\" will need the server to play again." else "These songs will need the server to play again. You can download them again later.") },
        confirmButton = { TextButton({ Downloads.confirmRemove = null; Downloads.remove(list) }) { Text("Remove") } },
        dismissButton = { TextButton({ Downloads.confirmRemove = null }) { Text("Keep") } },
    )
}

// ---- Asks before downloading a whole list or a selection ----
@Composable
fun DownloadDialog() {
    val list = Downloads.confirmDownload ?: return
    val size = fmtBytes(Downloads.estimateBytes(list))
    AlertDialog(
        onDismissRequest = { Downloads.confirmDownload = null },
        title = { Text(if (list.size == 1) "Download this song?" else "Download ${list.size} songs?") },
        text = { Text("About $size. Downloaded songs play without the server, with their covers and lyrics.") },
        confirmButton = { TextButton({ Downloads.confirmDownload = null; Downloads.download(list) }) { Text("Download") } },
        dismissButton = { TextButton({ Downloads.confirmDownload = null }) { Text("Cancel") } },
    )
}
