package com.wulfify.mobile.ui

import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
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
import androidx.compose.material.icons.rounded.ArrowDownward
import androidx.compose.material.icons.rounded.ArrowUpward
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.DownloadDone
import androidx.compose.material.icons.rounded.KeyboardArrowLeft
import androidx.compose.material.icons.rounded.MoreVert
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.PlaylistAdd
import androidx.compose.material.icons.rounded.QueueMusic
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Shuffle
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.wulfify.mobile.Downloads
import com.wulfify.mobile.Engine
import com.wulfify.mobile.Library
import com.wulfify.mobile.Store
import com.wulfify.mobile.Track

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun TrackRow(
    t: Track, selected: Boolean, onClick: () -> Unit, onLong: () -> Unit, onMenu: () -> Unit,
) {
    val isCurrent = Engine.current?.key == t.key
    val dl = t.key in Store.downloaded
    val busy = t.key in Downloads.active
    Row(
        Modifier.fillMaxWidth()
            .background(if (selected) ROW_SELECTED else if (isCurrent) ROW_CURRENT else Color.Transparent)
            .combinedClickable(onClick = onClick, onLongClick = onLong)
            .padding(start = 14.dp, end = 4.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        TrackCover(t, Modifier.size(50.dp), size = 200)
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(t.title, color = if (isCurrent) ACCENT else TEXT, fontSize = 15.sp,
                fontWeight = if (isCurrent) FontWeight.Bold else FontWeight.Normal, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Muted(t.artist)
        }
        if (t.isRemote) {
            Box(
                Modifier.size(44.dp).clip(CircleShape).clickable {
                    if (dl) Downloads.askRemove(listOf(t)) else Downloads.download(listOf(t))
                },
                contentAlignment = Alignment.Center,
            ) {
                // The pulse only exists while this song downloads: an always-running animation on every
                // row kept the screen redrawing at full rate whenever a list of server songs was open.
                if (busy) DownloadPulse()
                else Icon(
                    if (dl) WulfIcons.Downloaded else WulfIcons.Download, null,
                    tint = if (dl) ACCENT else MUTED,
                    modifier = Modifier.size(22.dp),
                )
            }
        }
        Box(Modifier.size(44.dp).clip(CircleShape).clickable(onClick = onMenu), contentAlignment = Alignment.Center) {
            Icon(Icons.Rounded.MoreVert, null, tint = MUTED, modifier = Modifier.size(22.dp))
        }
    }
}

@Composable
private fun DownloadPulse() {
    val pulse = rememberInfiniteTransition(label = "dl").animateFloat(0.4f, 1f, infiniteRepeatable(tween(700), RepeatMode.Reverse), label = "a")
    Icon(
        WulfIcons.Download, null, tint = MUTED,
        modifier = Modifier.size(22.dp).graphicsLayer { alpha = pulse.value },
    )
}

private val sortNames = listOf("Title", "Album", "Release", "Date added", "Duration", "Source")

private fun sortTracks(list: List<Track>, col: Int, asc: Boolean): List<Track> {
    val c: Comparator<Track> = when (col) {
        0 -> compareBy { it.title.lowercase() }
        1 -> compareBy { it.album.lowercase() }
        2 -> compareBy { it.release.ifBlank { it.year } }
        3 -> compareBy { it.added }
        4 -> compareBy { it.dur }
        else -> compareBy { if (Downloads.isDownloaded(it)) "Downloaded" else it.source }
    }
    return list.sortedWith(if (asc) c else c.reversed())
}

// Library, playlist, album and artist pages share this layout: banner, actions, sort chips and the song list.
@Composable
fun TrackListPage(
    kind: String,
    title: String,
    subtitle: String?,
    banner: Int,
    artModel: Any?,
    artRound: Boolean,
    tracks: List<Track>,
    playlistId: String? = null,
    onBack: (() -> Unit)? = null,
    isLibrary: Boolean = false,
    onRename: (() -> Unit)? = null,
    onDelete: (() -> Unit)? = null,
    onAddSongs: (() -> Unit)? = null,
    // Which own banner this page uses (long press the banner to change it); null = built-in only.
    bannerKey: String? = null,
) {
    var sortCol by rememberSaveable { mutableStateOf(0) }
    var asc by rememberSaveable { mutableStateOf(true) }
    var dlFilter by rememberSaveable { mutableStateOf(0) }
    var selected by remember { mutableStateOf(setOf<String>()) }
    var menuOpen by remember { mutableStateOf(false) }
    var search by rememberSaveable(title) { mutableStateOf("") }

    val downloaded = Store.downloaded
    val query = search.trim().lowercase()
    val shown = remember(tracks, sortCol, asc, dlFilter, downloaded, query) {
        val d = when (dlFilter) { 1 -> tracks.filter { it.key in downloaded }; 2 -> tracks.filter { it.key !in downloaded }; else -> tracks }
        // Search in this list: title, artist or album.
        val f = if (query.isEmpty()) d else d.filter {
            it.title.lowercase().contains(query) || it.artist.lowercase().contains(query) || it.album.lowercase().contains(query)
        }
        sortTracks(f, sortCol, asc)
    }
    // Re-sorting the list that is playing changes what comes next (with shuffle off).
    val sortSeen = remember { mutableStateOf(false) }
    androidx.compose.runtime.LaunchedEffect(sortCol, asc, dlFilter) { if (sortSeen.value) Engine.followSort(shown) else sortSeen.value = true }
    val remote = remember(shown) { shown.filter { it.isRemote } }
    val allDone = remote.isNotEmpty() && remote.all { it.key in Store.downloaded }
    val here = Engine.playingList(shown)
    // This list is the one loaded (playing or paused): play / pause carries on with the same queue.
    val loaded = Engine.loadedList(shown)
    val selecting = selected.isNotEmpty()
    val selTracks = shown.filter { it.key in selected }

    LazyColumn(Modifier.fillMaxWidth(), contentPadding = PaddingValues(bottom = 12.dp)) {
        item {
            Box(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp).height(176.dp)) {
                var bannerMenu by remember { mutableStateOf(false) }
                val ctx = androidx.compose.ui.platform.LocalContext.current
                val pick = rememberImagePicker({ Style.bannerName(bannerKey ?: "x") }) { path ->
                    if (path != null && bannerKey != null) Style.setBanner(bannerKey, path)
                }
                val own = bannerKey?.let { Style.existing(Style.theme.banners[it]) }
                Banner(
                    banner,
                    Modifier.fillMaxWidth().height(176.dp).then(
                        if (bannerKey == null) Modifier
                        else Modifier.pointerInput(bannerKey) { detectTapGestures(onLongPress = { bannerMenu = true }) },
                    ),
                    own,
                )
                if (bannerKey != null) {
                    // Size that fills the banner exactly on this phone (it is 176 dp tall).
                    val dm = ctx.resources.displayMetrics
                    val hPx = (176 * dm.density).toInt()
                    val wPx = dm.widthPixels - (24 * dm.density).toInt()
                    androidx.compose.material3.DropdownMenu(bannerMenu, { bannerMenu = false }) {
                        androidx.compose.material3.DropdownMenuItem(
                            text = { Text("Choose banner image...", color = TEXT) },
                            onClick = { bannerMenu = false; pick() },
                        )
                        if (own != null) androidx.compose.material3.DropdownMenuItem(
                            text = { Text("Use default banner", color = TEXT) },
                            onClick = { bannerMenu = false; Style.clearBanner(ctx, bannerKey) },
                        )
                        Text(
                            "PNG, JPEG or WebP. At least $hPx px tall on this phone ($wPx x $hPx fills it exactly). " +
                                "Wider pictures, like 3000 x 300 desktop banners, are cropped at the sides and shown larger.",
                            color = MUTED, fontSize = 12.sp,
                            modifier = Modifier.width(260.dp).padding(horizontal = 16.dp, vertical = 6.dp),
                        )
                    }
                }
                Row(Modifier.padding(18.dp), verticalAlignment = Alignment.CenterVertically) {
                    Cover(artModel, Modifier.size(112.dp), if (artRound) CircleShape else RoundedCornerShape(14.dp))
                    Spacer(Modifier.width(16.dp))
                    Column {
                        Text(kind, color = TEXT_SOFT, fontSize = 11.sp, fontWeight = FontWeight.Bold)
                        Title(title, 26)
                        if (subtitle != null) Text(subtitle, color = TEXT_SOFT, fontSize = 12.sp)
                    }
                }
                if (onBack != null) {
                    Box(
                        Modifier.padding(8.dp).size(36.dp).clip(CircleShape).background(Color(0, 0, 0, 110)).clickable(onClick = onBack),
                        contentAlignment = Alignment.Center,
                    ) { Icon(Icons.Rounded.KeyboardArrowLeft, null, tint = TEXT) }
                }
            }
        }
        item {
            // Search this list (under the banner, like the Search page's box).
            Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 2.dp).glass(24.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Rounded.Search, null, tint = MUTED, modifier = Modifier.padding(start = 14.dp).size(20.dp))
                TextField(
                    search, { search = it }, Modifier.weight(1f), singleLine = true,
                    placeholder = { Text("Search in " + title, color = MUTED, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    colors = TextFieldDefaults.colors(
                        focusedContainerColor = Color.Transparent, unfocusedContainerColor = Color.Transparent,
                        focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
                    ),
                )
                if (search.isNotEmpty()) {
                    Box(Modifier.padding(end = 6.dp).size(36.dp).clip(CircleShape).clickable { search = "" }, contentAlignment = Alignment.Center) {
                        Icon(Icons.Rounded.Close, "Clear search", tint = MUTED, modifier = Modifier.size(18.dp))
                    }
                }
            }
        }
        item {
            if (selecting) {
                Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("${selected.size} selected", color = MUTED, fontSize = 13.sp, modifier = Modifier.weight(1f))
                    SmallIcon(Icons.Rounded.SkipNext, "Play next") { Engine.playQueueNext(selTracks); selected = emptySet() }
                    SmallIcon(WulfIcons.Queue, "Add to queue") { Engine.addToQueue(selTracks); selected = emptySet() }
                    SmallIcon(Icons.Rounded.PlaylistAdd, "Add to playlist") { Nav.pickFor = selTracks.map { it.key }; selected = emptySet() }
                    SmallIcon(WulfIcons.Download, "Download") { Downloads.askDownload(selTracks); selected = emptySet() }
                    if (playlistId != null) SmallIcon(Icons.Rounded.Delete, "Remove from playlist") {
                        Store.removeFromPlaylist(playlistId, selected); selected = emptySet()
                    }
                    SmallIcon(Icons.Rounded.Close, "Clear selection") { selected = emptySet() }
                }
            } else {
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    RoundBtn(if (here) Icons.Rounded.Pause else Icons.Rounded.PlayArrow, 52.dp) {
                        if (here) Engine.playPause(false) else if (loaded) Engine.playPause(true) else Engine.playList(shown, null)
                    }
                    if (Downloads.active.isNotEmpty()) {
                        // While anything is downloading (a song, a selection or a whole list) this stops it all.
                        Pill("Stop downloading", Icons.Rounded.Close) { Downloads.stopAll() }
                    } else if (remote.isNotEmpty() && !allDone) {
                        // Download what isn't downloaded yet (asks first). Removing is in the 3-dot menu.
                        RoundBtn(WulfIcons.Download, 44.dp, primary = false) {
                            Downloads.askDownload(remote.filter { it.key !in Store.downloaded })
                        }
                    }
                    Box {
                        RoundBtn(Icons.Rounded.MoreVert, 44.dp, primary = false) { menuOpen = true }
                        DropdownMenu(menuOpen, { menuOpen = false }) {
                            if (shown.isNotEmpty()) DropdownMenuItem(
                                { Text("Shuffle play") },
                                { menuOpen = false; Engine.playList(shown, null, forceShuffle = true) },
                                leadingIcon = { Icon(Icons.Rounded.Shuffle, null, tint = MUTED) },
                            )
                            if (onAddSongs != null) DropdownMenuItem({ Text("Add songs") }, { menuOpen = false; onAddSongs() })
                            if (onRename != null) DropdownMenuItem({ Text("Rename") }, { menuOpen = false; onRename() })
                            if (onDelete != null) DropdownMenuItem({ Text("Delete playlist") }, { menuOpen = false; onDelete() })
                            val have = remote.filter { it.key in Store.downloaded }
                            if (have.isNotEmpty()) DropdownMenuItem(
                                { Text(if (have.size == remote.size) "Remove downloads" else "Remove downloads (${have.size})") },
                                { menuOpen = false; Downloads.askRemove(have) },
                            )
                            if (isLibrary) {
                                DropdownMenuItem({ Text("Add music from this phone") }, { menuOpen = false; Nav.settingsTab = 3; Nav.showSettings = true })
                                DropdownMenuItem({ Text("Servers") }, { menuOpen = false; Nav.settingsTab = 3; Nav.showSettings = true })
                                DropdownMenuItem({ Text("Sync servers") }, { menuOpen = false; Store.servers.forEach { Library.sync(it) } })
                            }
                        }
                    }
                }
            }
        }
        item {
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 14.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                sortNames.forEachIndexed { i, n ->
                    Pill(n, if (sortCol == i) (if (asc) Icons.Rounded.ArrowUpward else Icons.Rounded.ArrowDownward) else null, active = sortCol == i, small = true) {
                        if (sortCol == i) asc = !asc else { sortCol = i; asc = true }
                    }
                }
                Pill(
                    text = when (dlFilter) { 1 -> "Downloaded"; 2 -> "Not downloaded"; else -> "All songs" },
                    icon = if (dlFilter == 1) WulfIcons.Downloaded else WulfIcons.Download, active = dlFilter != 0, small = true,
                ) { dlFilter = (dlFilter + 1) % 3 }
            }
        }
        if (shown.isEmpty()) {
            item {
                Box(Modifier.fillMaxWidth().padding(40.dp), contentAlignment = Alignment.Center) {
                    Muted(if (tracks.isEmpty()) "Nothing here yet" else if (query.isNotEmpty()) "No songs match \"$search\"" else "No songs match this filter", 14)
                }
            }
        }
        items(shown, key = { it.key }) { t ->
            TrackRow(
                t, t.key in selected,
                onClick = {
                    if (selecting) selected = if (t.key in selected) selected - t.key else selected + t.key
                    else Engine.playList(shown, t)
                },
                onLong = { selected = if (t.key in selected) selected - t.key else selected + t.key },
                onMenu = { Nav.menu = TrackMenuReq(t, playlistId) },
            )
        }
    }
}

@Composable
fun SmallIcon(icon: androidx.compose.ui.graphics.vector.ImageVector, desc: String, onClick: () -> Unit) {
    Box(Modifier.size(40.dp).clip(CircleShape).clickable(onClick = onClick), contentAlignment = Alignment.Center) {
        Icon(icon, desc, tint = TEXT, modifier = Modifier.size(22.dp))
    }
}
