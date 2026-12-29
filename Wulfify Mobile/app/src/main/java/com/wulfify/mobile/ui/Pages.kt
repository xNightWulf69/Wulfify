package com.wulfify.mobile.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.DragHandle
import androidx.compose.material.icons.rounded.SwapVert
import androidx.compose.ui.zIndex
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.DownloadDone
import androidx.compose.material.icons.rounded.PlaylistPlay
import androidx.compose.material.icons.rounded.Person
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.produceState
import com.wulfify.mobile.Downloads
import com.wulfify.mobile.SearchQuery
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.wulfify.mobile.AlbumEntry
import com.wulfify.mobile.ArtistEntry
import com.wulfify.mobile.ArtistImages
import com.wulfify.mobile.Browse
import com.wulfify.mobile.Engine
import com.wulfify.mobile.Store

@Composable
fun TopBar(title: String) {
    Row(Modifier.fillMaxWidth().padding(start = 18.dp, end = 8.dp, top = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        androidx.compose.foundation.Image(androidx.compose.ui.res.painterResource(com.wulfify.mobile.R.drawable.icon), null, Modifier.size(30.dp).clip(RoundedCornerShape(8.dp)))
        Spacer(Modifier.width(10.dp))
        Text(title, color = TEXT, fontSize = 22.sp, fontWeight = FontWeight.Bold, modifier = Modifier.weight(1f))
        Box(Modifier.size(44.dp).clip(CircleShape).clickable { Nav.settingsTab = -1; Nav.showSettings = true }, contentAlignment = Alignment.Center) {
            Icon(Icons.Rounded.Settings, "Settings", tint = TEXT)
        }
    }
}

private fun tracksOf(keys: List<String>) = keys.mapNotNull { Engine.lookup(it) }

// ---- Library: all tracks, plus a shortcut row to liked songs ----
@Composable
fun LibraryPage() {
    Column(Modifier.fillMaxSize()) {
        TopBar("All tracks")
        val all = Store.tracks
        TrackListPage(
            kind = "LIBRARY", title = "Your music", subtitle = "${all.size} tracks \u00b7 ${fmtTotal(all.sumOf { it.dur })}",
            banner = 0, artModel = null, artRound = false, tracks = all, isLibrary = true, bannerKey = "library",
        )
    }
}

// ---- Detail pages: liked songs, playlist, album, artist ----
@Composable
fun DetailPage(d: Detail) {
    val back = { Nav.detail = null }
    when (d) {
        is Detail.Liked -> {
            val tracks = Store.liked.entries.sortedByDescending { it.value }.mapNotNull { Engine.lookup(it.key) }
            TrackListPage("PLAYLIST", "Liked songs", "${tracks.size} tracks \u00b7 ${fmtTotal(tracks.sumOf { it.dur })}", 1, null, false, tracks, onBack = back, bannerKey = "liked")
        }
        is Detail.Downloaded -> {
            val used by produceState(0L, Store.downloaded) { value = withContext(Dispatchers.IO) { Downloads.usedBytes() } }
            val tracks = Store.tracks.filter { it.key in Store.downloaded }
            TrackListPage("LIBRARY", "Downloaded songs", "${tracks.size} tracks \u00b7 ${fmtTotal(tracks.sumOf { it.dur })} \u00b7 ${fmtBytes(used)}", 2, null, false, tracks, onBack = back, bannerKey = "downloaded")
        }
        is Detail.Playlist -> {
            val p = Store.playlist(d.id)
            if (p == null) { Nav.detail = null; return }
            val tracks = tracksOf(p.keys)
            val idx = Store.playlists.indexOfFirst { it.id == p.id }
            TrackListPage(
                "PLAYLIST", p.name, "${tracks.size} tracks \u00b7 ${fmtTotal(tracks.sumOf { it.dur })}", idx + 1,
                com.wulfify.mobile.Media.cover(tracks.firstOrNull(), 400), false, tracks, playlistId = p.id, onBack = back,
                bannerKey = "pl:" + p.id,
                onRename = { Nav.renameId = p.id },
                onDelete = { Store.deletePlaylist(p.id); Nav.detail = null },
                onAddSongs = { Nav.addSongsTo = p.id },
            )
        }
        is Detail.Album -> {
            val a = Browse.data().albums.firstOrNull { it.key == d.key }
            if (a == null) { Nav.detail = null; return }
            val tracks = tracksOf(a.keys)
            TrackListPage("ALBUM", a.name, "${a.artist} \u00b7 ${tracks.size} tracks \u00b7 ${fmtTotal(tracks.sumOf { it.dur })}", 2,
                com.wulfify.mobile.Media.cover(a.coverTrack, 500), false, tracks, onBack = back)
        }
        is Detail.Artist -> {
            val a = Browse.data().artists.firstOrNull { it.key == d.key }
            if (a == null) { Nav.detail = null; return }
            val tracks = tracksOf(a.keys)
            TrackListPage("ARTIST", a.name, "${tracks.size} tracks \u00b7 ${fmtTotal(tracks.sumOf { it.dur })}", 3,
                artistModel(a.key, a.coverTrack), true, tracks, onBack = back)
        }
    }
}

// ---- Albums grid ----
@Composable
fun AlbumsPage() {
    val albums = Browse.data().albums
    Column(Modifier.fillMaxSize()) {
        BackBar("Albums")
        LazyVerticalGrid(GridCells.Fixed(2), contentPadding = PaddingValues(12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            if (albums.isEmpty()) item(span = { GridItemSpan(2) }) { EmptyNote("No albums yet. Add a server or music from this phone in Settings.") }
            items(albums, key = { it.key }) { a -> AlbumCard(a) }
        }
    }
}

@Composable
private fun AlbumCard(a: AlbumEntry) {
    Column(Modifier.fillMaxWidth().glass(18.dp).clickable { Nav.detail = Detail.Album(a.key) }.padding(10.dp)) {
        TrackCover(a.coverTrack, Modifier.fillMaxWidth().aspectRatio(1f), RoundedCornerShape(12.dp), 500)
        Spacer(Modifier.size(8.dp))
        Text(a.name, color = TEXT, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Muted(a.artist)
    }
}

// ---- Artists grid ----
@Composable
fun ArtistsPage() {
    val artists = Browse.data().artists
    // Pictures may arrive later; reading the map here refreshes the grid when they do.
    val images = Store.artistImages
    Column(Modifier.fillMaxSize()) {
        BackBar("Artists")
        LazyVerticalGrid(GridCells.Fixed(2), contentPadding = PaddingValues(12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            if (artists.isEmpty()) item(span = { GridItemSpan(2) }) { EmptyNote("No artists yet.") }
            items(artists, key = { it.key }) { a -> ArtistCard(a, images.size) }
        }
    }
}

@Composable
private fun ArtistCard(a: ArtistEntry, @Suppress("UNUSED_PARAMETER") version: Int) {
    Column(
        Modifier.fillMaxWidth().glass(18.dp).clickable { Nav.detail = Detail.Artist(a.key) }.padding(12.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Cover(artistModel(a.key, a.coverTrack), Modifier.fillMaxWidth(0.82f).aspectRatio(1f), CircleShape, Icons.Rounded.Person)
        Spacer(Modifier.size(8.dp))
        Text(a.name, color = TEXT, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center)
        Muted("${a.keys.size} song${if (a.keys.size == 1) "" else "s"}")
    }
}

@Composable
fun EmptyNote(text: String) {
    Box(Modifier.fillMaxWidth().padding(32.dp), contentAlignment = Alignment.Center) { Muted(text, 14, maxLines = 4) }
}

// ---- Playlists ----
@Composable
fun PlaylistsPage() {
    // Reorder mode: each playlist gets a handle on the right; drag it up or down.
    var reorder by rememberSaveable { mutableStateOf(false) }
    var dragId by remember { mutableStateOf<String?>(null) }
    var dragDy by remember { mutableStateOf(0f) }
    val rowPx = with(LocalDensity.current) { 72.dp.toPx() }
    Column(Modifier.fillMaxSize()) {
        TopBar("Playlists")
        LazyColumn(contentPadding = PaddingValues(bottom = 12.dp)) {
            item {
                Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Pill("New playlist", Icons.Rounded.Add, primary = true) { Nav.newPlaylist = true }
                    if (Store.playlists.size > 1) {
                        Pill(if (reorder) "Done" else "Reorder", if (reorder) Icons.Rounded.Check else Icons.Rounded.SwapVert, primary = false) { reorder = !reorder }
                    }
                }
            }
            item {
                PlaylistRow("Liked songs", "${Store.liked.size} songs", null, true) { Nav.detail = Detail.Liked }
            }
            item { DownloadedRow() }
            items(Store.playlists, key = { it.id }) { p ->
                val first = p.keys.firstNotNullOfOrNull { Engine.lookup(it) }
                val dragging = dragId == p.id
                val handle: (@Composable () -> Unit)? = if (!reorder) null else {
                    {
                        Icon(
                            Icons.Rounded.DragHandle, "Drag to reorder", tint = MUTED,
                            modifier = Modifier.size(44.dp).padding(10.dp).pointerInput(p.id) {
                                detectDragGestures(
                                    onDragStart = { dragId = p.id; dragDy = 0f; Store.reordering = true },
                                    onDragEnd = { dragId = null; dragDy = 0f; Store.reordering = false; Store.playlistOrderChanged() },
                                    onDragCancel = { dragId = null; dragDy = 0f; Store.reordering = false; Store.playlistOrderChanged() },
                                ) { change, amount ->
                                    change.consume()
                                    dragDy += amount.y
                                    val i = Store.playlists.indexOfFirst { it.id == p.id }
                                    // Swap with the neighbour once the row has moved past half of it.
                                    if (dragDy > rowPx / 2 && i in 0 until Store.playlists.size - 1) { Store.movePlaylist(i, i + 1); dragDy -= rowPx }
                                    else if (dragDy < -rowPx / 2 && i > 0) { Store.movePlaylist(i, i - 1); dragDy += rowPx }
                                }
                            },
                        )
                    }
                }
                Box(
                    Modifier
                        .then(if (dragging) Modifier.zIndex(1f) else Modifier.animateItem())
                        .graphicsLayer { translationY = if (dragging) dragDy else 0f }
                        .background(if (dragging) ART_BG else Color.Transparent, RoundedCornerShape(12.dp))
                ) {
                    PlaylistRow(p.name, "${p.keys.size} songs" + if (p.remoteId.isNotEmpty()) " \u00b7 on Jellyfin" else "", com.wulfify.mobile.Media.cover(first, 200), false, handle) {
                        if (!reorder) Nav.detail = Detail.Playlist(p.id)
                    }
                }
            }
        }
    }
}

@Composable
private fun DownloadedRow() {
    Row(Modifier.fillMaxWidth().clickable { Nav.detail = Detail.Downloaded }.padding(horizontal = 14.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(56.dp).clip(RoundedCornerShape(10.dp)).background(ART_BG), contentAlignment = Alignment.Center) {
            Icon(WulfIcons.Downloaded, null, tint = TEXT, modifier = Modifier.size(28.dp))
        }
        Spacer(Modifier.width(14.dp))
        Column {
            Text("Downloaded", color = TEXT, fontSize = 16.sp, fontWeight = FontWeight.SemiBold, maxLines = 1)
            Muted("${Store.downloaded.size} songs")
        }
    }
}

@Composable
private fun PlaylistRow(name: String, sub: String, art: Any?, liked: Boolean, trailing: (@Composable () -> Unit)? = null, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 14.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        if (liked) Box(Modifier.size(56.dp).clip(RoundedCornerShape(10.dp)).background(ART_BG), contentAlignment = Alignment.Center) { Heart(true, 30.dp) }
        else Cover(art, Modifier.size(56.dp), RoundedCornerShape(10.dp))
        Spacer(Modifier.width(14.dp))
        Column(Modifier.weight(1f)) {
            Text(name, color = TEXT, fontSize = 16.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Muted(sub)
        }
        trailing?.invoke()
    }
}

// ---- Search ----
@Composable
fun SearchPage() {
    var q by rememberSaveable { mutableStateOf("") }
    val query = q.trim().lowercase()
    val typed = remember(query) { SearchQuery(query) }
    val data = Browse.data()
    val images = Store.artistImages
    var dlOnly by rememberSaveable { mutableStateOf(false) }
    val downloadedKeys = Store.downloaded
    val tracks = remember(query, Store.tracks, dlOnly, downloadedKeys) {
        if (typed.isEmpty) emptyList() else Store.tracks.filter {
            (!dlOnly || it.key in downloadedKeys) && typed.matches(it.title, it.artist, it.album, it.albumArtist)
        }.let { if (typed.not.isEmpty()) it else it.take(80) } // "everything except ..." is meant to be long
    }
    val playlists = if (typed.find.isEmpty()) emptyList() else Store.playlists.filter { typed.matches(it.name) }.take(10)
    val artists = if (typed.find.isEmpty()) emptyList() else data.artists.filter { typed.matches(it.name) }.take(10)
    val albums = if (typed.find.isEmpty()) emptyList() else data.albums.filter { it.name.lowercase().contains(typed.find) && !typed.hides(it.name, it.artist) }.take(10)
    Column(Modifier.fillMaxSize()) {
        TopBar("Search")
        Row(Modifier.fillMaxWidth().padding(14.dp).glass(26.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(Icons.Rounded.Search, null, tint = MUTED, modifier = Modifier.padding(start = 14.dp))
            TextField(
                q, { q = it }, Modifier.weight(1f), singleLine = true,
                placeholder = { Text("Search tracks, artists, albums", color = MUTED) },
                colors = TextFieldDefaults.colors(
                    focusedContainerColor = Color.Transparent, unfocusedContainerColor = Color.Transparent,
                    focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
                ),
            )
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp)) {
            Pill("Downloaded only", if (dlOnly) WulfIcons.Downloaded else WulfIcons.Download, active = dlOnly, small = true) { dlOnly = !dlOnly }
        }
        LazyColumn(contentPadding = PaddingValues(bottom = 12.dp)) {
            if (!typed.isEmpty && tracks.isEmpty() && artists.isEmpty() && albums.isEmpty() && playlists.isEmpty()) item { EmptyNote("No results") }
            if (playlists.isNotEmpty() && !dlOnly) {
                item { Section("PLAYLISTS") }
                items(playlists, key = { "p" + it.id }) { p ->
                    Row(Modifier.fillMaxWidth().clickable { Nav.detail = Detail.Playlist(p.id); Nav.tab = Nav.PLAYLISTS }.padding(horizontal = 14.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Rounded.PlaylistPlay, null, tint = MUTED, modifier = Modifier.size(48.dp).padding(8.dp))
                        Spacer(Modifier.width(12.dp))
                        Column { Text(p.name, color = TEXT, fontSize = 15.sp, maxLines = 1); Muted("${p.keys.size} songs") }
                    }
                }
            }
            if (artists.isNotEmpty()) {
                item { Section("ARTISTS") }
                items(artists, key = { "a" + it.key }) { a ->
                    Row(Modifier.fillMaxWidth().clickable { Nav.detail = Detail.Artist(a.key); Nav.tab = Nav.ARTISTS }.padding(horizontal = 14.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                        Cover(artistModel(a.key, a.coverTrack), Modifier.size(48.dp), CircleShape, Icons.Rounded.Person)
                        Spacer(Modifier.width(12.dp))
                        Text(a.name + if (images.isEmpty()) "" else "", color = TEXT, fontSize = 15.sp)
                    }
                }
            }
            if (albums.isNotEmpty()) {
                item { Section("ALBUMS") }
                items(albums, key = { "b" + it.key }) { a ->
                    Row(Modifier.fillMaxWidth().clickable { Nav.detail = Detail.Album(a.key); Nav.tab = Nav.ALBUMS }.padding(horizontal = 14.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                        TrackCover(a.coverTrack, Modifier.size(48.dp), size = 200)
                        Spacer(Modifier.width(12.dp))
                        Column { Text(a.name, color = TEXT, fontSize = 15.sp, maxLines = 1); Muted(a.artist) }
                    }
                }
            }
            if (tracks.isNotEmpty()) {
                item { Section("SONGS") }
                items(tracks, key = { "t" + it.key }) { t ->
                    TrackRow(t, false, onClick = { Engine.playList(tracks, t) }, onLong = { Nav.menu = TrackMenuReq(t, null) }, onMenu = { Nav.menu = TrackMenuReq(t, null) })
                }
            }
        }
    }
}
