package com.wulfify.mobile.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Album
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Devices
import androidx.compose.material.icons.rounded.DragHandle
import androidx.compose.material.icons.rounded.Edit
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.DownloadDone
import androidx.compose.material.icons.rounded.Person
import androidx.compose.material.icons.rounded.PlaylistAdd
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.QueueMusic
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material.icons.rounded.Smartphone
import androidx.compose.material.icons.rounded.VolumeUp
import androidx.compose.material3.Button
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.wulfify.mobile.Browse
import com.wulfify.mobile.Downloads
import com.wulfify.mobile.SearchQuery
import com.wulfify.mobile.Engine
import com.wulfify.mobile.JF
import com.wulfify.mobile.Store
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import com.wulfify.mobile.Sync

internal val SHEET = Color(22, 22, 26)

@Composable
private fun MenuItem(icon: ImageVector?, text: String, tint: Color = TEXT, content: @Composable (() -> Unit)? = null, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 20.dp, vertical = 13.dp), verticalAlignment = Alignment.CenterVertically) {
        if (icon != null) Icon(icon, null, tint = tint, modifier = Modifier.size(22.dp))
        Spacer(Modifier.width(16.dp))
        Text(text, color = tint, fontSize = 16.sp, modifier = Modifier.weight(1f))
        content?.invoke()
    }
}

// ---- Context menu of a song ----
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TrackMenuSheet() {
    val req = Nav.menu ?: return
    val t = req.track
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val close = { Nav.menu = null }
    ModalBottomSheet({ close() }, sheetState = state, containerColor = SHEET) {
        Column(Modifier.navigationBarsPadding()) {
            Row(Modifier.padding(horizontal = 20.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                TrackCover(t, Modifier.size(52.dp), size = 200)
                Spacer(Modifier.width(14.dp))
                Column {
                    Text(t.title, color = TEXT, fontSize = 16.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Muted(t.artist)
                }
            }
            MenuItem(Icons.Rounded.PlayArrow, "Play") { close(); Engine.playList(listOf(t), t) }
            MenuItem(Icons.Rounded.SkipNext, "Play next") { close(); Engine.playQueueNext(listOf(t)) }
            MenuItem(WulfIcons.Queue, "Add to queue") { close(); Engine.addToQueue(listOf(t)) }
            MenuItem(null, if (Store.isLiked(t.key)) "Remove from liked songs" else "Like", content = { Heart(Store.isLiked(t.key), 22.dp) }) { Store.toggleLike(t.key) }
            MenuItem(Icons.Rounded.PlaylistAdd, "Add to playlist") { close(); Nav.pickFor = listOf(t.key) }
            if (t.isRemote) {
                val dl = t.key in Store.downloaded
                MenuItem(if (dl) WulfIcons.Downloaded else WulfIcons.Download, if (dl) "Remove download" else "Download for offline use") {
                    close(); if (dl) Downloads.remove(listOf(t)) else Downloads.download(listOf(t))
                }
            }
            val first = Browse.splitArtists(t.artist, Browse.protectedNames(Store.settings.noSplit)).firstOrNull()
            if (first != null) MenuItem(Icons.Rounded.Person, "Go to artist") {
                close(); Nav.showNow = false; Nav.tab = Nav.ARTISTS; Nav.detail = Detail.Artist(first.lowercase())
            }
            val album = Browse.data().albums.firstOrNull { t.key in it.keys }
            if (album != null) MenuItem(Icons.Rounded.Album, "Go to album") {
                close(); Nav.showNow = false; Nav.tab = Nav.ALBUMS; Nav.detail = Detail.Album(album.key)
            }
            if (t.kind == "jf") MenuItem(Icons.Rounded.Edit, "Edit details") { close(); Nav.editTrack = t }
            if (req.playlistId != null) MenuItem(Icons.Rounded.Delete, "Remove from this playlist") {
                close(); Store.removeFromPlaylist(req.playlistId, setOf(t.key))
            }
            if (!t.isRemote) MenuItem(Icons.Rounded.Delete, "Remove from library") {
                close(); Store.tracks = Store.tracks.filter { it.key != t.key }; Store.saveLater()
            }
        }
    }
}

// ---- Choose a playlist for songs ----
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PlaylistPickerSheet() {
    val keys = Nav.pickFor ?: return
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var creating by remember { mutableStateOf(false) }
    if (creating) {
        NameDialog("New playlist", "", "Create", { creating = false }) { name ->
            Store.createPlaylist(name, keys)
            Engine.toast("Added to \"$name\"")
            creating = false
            Nav.pickFor = null
        }
    }
    ModalBottomSheet({ Nav.pickFor = null }, sheetState = state, containerColor = SHEET) {
        LazyColumn(Modifier.navigationBarsPadding().heightIn(max = 520.dp)) {
            item { Text("Add to playlist", Modifier.padding(horizontal = 20.dp, vertical = 8.dp), color = TEXT, fontSize = 18.sp, fontWeight = FontWeight.Bold) }
            item { MenuItem(Icons.Rounded.Add, "New playlist") { creating = true } }
            items(Store.playlists, key = { it.id }) { p ->
                MenuItem(WulfIcons.Queue, p.name) {
                    Store.addToPlaylist(p.id, keys)
                    Engine.toast("Added to \"${p.name}\"")
                    Nav.pickFor = null
                }
            }
        }
    }
}

@Composable
fun NameDialog(title: String, initial: String, confirm: String, onDismiss: () -> Unit, onOk: (String) -> Unit) {
    var text by remember { mutableStateOf(initial) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = { TextField(text, { text = it }, singleLine = true, placeholder = { Text("Name") }) },
        confirmButton = { TextButton({ if (text.isNotBlank()) onOk(text.trim()) }) { Text(confirm) } },
        dismissButton = { TextButton(onDismiss) { Text("Cancel") } },
        containerColor = SHEET,
    )
}

@Composable
internal fun EditField(label: String, value: String, onChange: (String) -> Unit) {
    TextField(
        value, onChange, Modifier.fillMaxWidth().padding(vertical = 4.dp), singleLine = true, label = { Text(label) },
        colors = TextFieldDefaults.colors(focusedContainerColor = CONTROLS, unfocusedContainerColor = CONTROLS),
    )
}

// ---- Edit a server song's details (title, artists, album, album artist, year) ----
@Composable
fun EditDetailsDialog() {
    val t = Nav.editTrack ?: return
    var title by remember(t.key) { mutableStateOf(t.title) }
    var artists by remember(t.key) { mutableStateOf(t.artist) }
    var album by remember(t.key) { mutableStateOf(t.album) }
    var albumArtist by remember(t.key) { mutableStateOf(t.albumArtist) }
    var year by remember(t.key) { mutableStateOf(t.year) }
    var saving by remember(t.key) { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = { if (!saving) Nav.editTrack = null },
        title = { Text("Edit details") },
        text = {
            Column {
                EditField("Title", title) { title = it }
                EditField("Artists (separate with commas)", artists) { artists = it }
                EditField("Album", album) { album = it }
                EditField("Album artist", albumArtist) { albumArtist = it }
                EditField("Year", year) { v -> year = v.filter { it.isDigit() }.take(4) }
                Muted("Saved on your Jellyfin server, so every device shows the change.", 12, maxLines = 3)
            }
        },
        confirmButton = {
            TextButton(enabled = !saving && title.isNotBlank(), onClick = {
                val s = Store.server(t.serverId) ?: return@TextButton
                saving = true
                val names = artists.split(',').map { it.trim() }.filter { it.isNotEmpty() }
                val y = year.toIntOrNull()
                Store.scope.launch {
                    val ok = withContext(Dispatchers.IO) {
                        runCatching { JF.updateItem(s, t.itemId, title.trim(), names, album.trim(), albumArtist.trim(), y) }
                    }
                    saving = false
                    if (ok.isSuccess) {
                        val nt = t.copy(title = title.trim(), artist = names.joinToString(", "), album = album.trim(),
                            albumArtist = albumArtist.trim(), year = y?.toString() ?: "")
                        Store.tracks = Store.tracks.map { if (it.key == t.key) nt else it }
                        Store.saveLater()
                        if (Engine.current?.key == t.key) Engine.current = nt
                        withContext(Dispatchers.IO) { runCatching { JF.pingOthers(s, "library") } }
                        Engine.toast("Details saved")
                        Nav.editTrack = null
                    } else Engine.toast("Could not save: ${ok.exceptionOrNull()?.message?.take(80)}")
                }
            }) { Text(if (saving) "Saving..." else "Save") }
        },
        dismissButton = { TextButton({ Nav.editTrack = null }, enabled = !saving) { Text("Cancel") } },
        containerColor = SHEET,
    )
}

// Rename / create dialogs driven by Nav state
@Composable
fun PlaylistDialogs() {
    if (Nav.newPlaylist) {
        NameDialog("New playlist", "", "Create", { Nav.newPlaylist = false }) { name ->
            Store.createPlaylist(name, emptyList())
            Nav.newPlaylist = false
        }
    }
    Nav.renameId?.let { id ->
        val p = Store.playlist(id)
        if (p == null) Nav.renameId = null
        else NameDialog("Rename playlist", p.name, "Rename", { Nav.renameId = null }) { name ->
            Store.renamePlaylist(id, name)
            Nav.renameId = null
        }
    }
}

// ---- Add songs to a playlist ----
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AddSongsSheet() {
    val id = Nav.addSongsTo ?: return
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var q by remember { mutableStateOf("") }
    var picked by remember { mutableStateOf(setOf<String>()) }
    val p = Store.playlist(id)
    val have = p?.keys?.toSet() ?: emptySet()
    val list = remember(q, Store.tracks, have) {
        val typed = SearchQuery(q)
        Store.tracks.filter { it.key !in have && typed.matches(it.title, it.artist, it.album, it.albumArtist) }.take(200)
    }
    ModalBottomSheet({ Nav.addSongsTo = null }, sheetState = state, containerColor = SHEET) {
        Column(Modifier.navigationBarsPadding()) {
            Row(Modifier.padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Add songs", color = TEXT, fontSize = 18.sp, fontWeight = FontWeight.Bold, modifier = Modifier.weight(1f))
                Button({ Store.addToPlaylist(id, picked.toList()); Nav.addSongsTo = null }, enabled = picked.isNotEmpty()) { Text("Add ${picked.size}") }
            }
            TextField(
                q, { q = it }, Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp), singleLine = true, placeholder = { Text("Search your music") },
                colors = TextFieldDefaults.colors(focusedContainerColor = CONTROLS, unfocusedContainerColor = CONTROLS),
            )
            LazyColumn(Modifier.heightIn(max = 460.dp)) {
                items(list, key = { it.key }) { t ->
                    val on = t.key in picked
                    Row(Modifier.fillMaxWidth().clickable { picked = if (on) picked - t.key else picked + t.key }.padding(horizontal = 20.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                        TrackCover(t, Modifier.size(44.dp), size = 150)
                        Spacer(Modifier.width(12.dp))
                        Column(Modifier.weight(1f)) {
                            Text(t.title, color = TEXT, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Muted(t.artist)
                        }
                        if (on) Icon(Icons.Rounded.Check, null, tint = ACCENT)
                    }
                }
            }
        }
    }
}

// ---- Queue ----
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun QueueSheet() {
    if (!Nav.showQueue) return
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet({ Nav.showQueue = false }, sheetState = state, containerColor = SHEET) {
        val cur = Engine.current
        val q = Engine.queueList
        // Row keys stay with the song when it is moved (a song queued twice gets a number).
        val keys = remember(q) {
            val seen = HashMap<String, Int>()
            q.map { t -> val n = seen[t.key] ?: 0; seen[t.key] = n + 1; "${t.key}#$n" }
        }
        LazyColumn(Modifier.navigationBarsPadding().heightIn(max = 560.dp)) {
            item { Text("Queue", Modifier.padding(horizontal = 20.dp, vertical = 6.dp), color = TEXT, fontSize = 18.sp, fontWeight = FontWeight.Bold) }
            if (cur != null) {
                item { Section("NOW PLAYING") }
                item {
                    Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                        SmoothCover(cur, Modifier.size(48.dp), size = 150)
                        Spacer(Modifier.width(12.dp))
                        SongChange(cur) { s -> Column { Text(s.title, color = ACCENT, fontSize = 15.sp, fontWeight = FontWeight.Bold, maxLines = 1); Muted(s.artist) } }
                    }
                }
            }
            item { Section("NEXT UP") }
            if (q.isEmpty()) item { Box(Modifier.padding(20.dp)) { Muted("The queue is empty", 14) } }
            itemsIndexed(q, key = { i, _ -> keys.getOrElse(i) { "q$i" } }) { i, t ->
                val here = rememberUpdatedState(i)
                val rowPx = with(LocalDensity.current) { 60.dp.toPx() }
                // Song change: the song that started fades out of the list and the rest slide up.
                Row(Modifier.animateItem(
                    fadeInSpec = androidx.compose.animation.core.tween(SONG_ANIM_MS),
                    placementSpec = androidx.compose.animation.core.tween(SONG_ANIM_MS),
                    fadeOutSpec = androidx.compose.animation.core.tween(SONG_ANIM_MS),
                ).fillMaxWidth().clickable { Engine.playFromQueue(i) }.padding(start = 20.dp, end = 8.dp, top = 6.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    TrackCover(t, Modifier.size(48.dp), size = 150)
                    Spacer(Modifier.width(12.dp))
                    Column(Modifier.weight(1f)) {
                        Text(t.title, color = TEXT, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Muted(t.artist)
                    }
                    // Hold the handle and drag to move the song up or down.
                    if (!Engine.following) Icon(
                        Icons.Rounded.DragHandle, "Reorder", tint = MUTED,
                        modifier = Modifier.size(40.dp).padding(8.dp).pointerInput(Unit) {
                            var acc = 0f
                            detectDragGestures(onDragStart = { acc = 0f }, onDrag = { change, amount ->
                                change.consume()
                                acc += amount.y
                                val steps = (acc / rowPx).toInt()
                                if (steps != 0) {
                                    val from = here.value
                                    val to = (from + steps).coerceIn(0, Engine.queueList.size - 1)
                                    if (to != from) Engine.moveInQueue(from, to)
                                    acc -= steps * rowPx
                                }
                            })
                        },
                    )
                    if (!Engine.following) SmallIcon(Icons.Rounded.Close, "Remove") { Engine.removeFromQueue(i) }
                }
            }
        }
    }
}

// ---- Devices: choose where the audio plays ----
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DevicesSheet() {
    if (!Nav.showDevices) return
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet({ Nav.showDevices = false }, sheetState = state, containerColor = SHEET) {
        Column(Modifier.navigationBarsPadding().padding(bottom = 12.dp)) {
            Text("Play on", Modifier.padding(horizontal = 20.dp, vertical = 6.dp), color = TEXT, fontSize = 18.sp, fontWeight = FontWeight.Bold)
            val hereOn = !Engine.following
            MenuItem(Icons.Rounded.Smartphone, "This phone", if (hereOn) ACCENT else TEXT, content = { if (hereOn) Icon(Icons.Rounded.Check, null, tint = ACCENT) }) {
                Engine.connectDevice(null); Nav.showDevices = false
            }
            Engine.devices.forEach { d ->
                val on = Engine.followId == d.deviceId
                MenuItem(Icons.Rounded.Devices, d.deviceName.ifBlank { "Device" }, if (on) ACCENT else TEXT, content = {
                    Column(horizontalAlignment = Alignment.End) {
                        if (on) Icon(Icons.Rounded.Check, null, tint = ACCENT)
                        if (d.itemId != null) Muted(if (d.paused) "Paused" else "Playing", 11)
                    }
                }) { Engine.connectDevice(d); Nav.showDevices = false }
            }
            if (Sync.hidden.isNotEmpty()) {
                Box(Modifier.padding(horizontal = 20.dp, vertical = 6.dp)) {
                    Column {
                        Muted("On the server but not available:", 12)
                        Sync.hidden.forEach { Muted(it, 11, maxLines = 3) }
                    }
                }
            }
            if (Store.firstJellyfin() == null) {
                Box(Modifier.padding(20.dp)) { Muted("Add a Jellyfin server in Settings to see and control your other devices.", 13, maxLines = 3) }
            } else if (Engine.devices.isEmpty()) {
                Box(Modifier.padding(20.dp)) { Muted("No other devices are connected. Open Wulfify on another device that uses the same Jellyfin server.", 13, maxLines = 3) }
            }
            Row(Modifier.padding(horizontal = 20.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Rounded.VolumeUp, null, tint = MUTED)
                Spacer(Modifier.width(12.dp))
                Slider(
                    Engine.volume, { Engine.changeVolume(it) }, Modifier.weight(1f),
                    colors = SliderDefaults.colors(thumbColor = TEXT, activeTrackColor = ACCENT, inactiveTrackColor = Color(255, 255, 255, 40)),
                )
            }
            Box(Modifier.padding(horizontal = 20.dp)) { Muted("Volume of ${Engine.outputName}", 12) }
        }
    }
}
