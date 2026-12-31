package com.wulfify.mobile.ui

import android.Manifest
import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Forum
import androidx.compose.material.icons.rounded.KeyboardArrowLeft
import androidx.compose.material.icons.rounded.KeyboardArrowRight
import androidx.compose.material.icons.rounded.LibraryMusic
import androidx.compose.material.icons.rounded.Palette
import androidx.compose.material.icons.rounded.Storage
import androidx.compose.material.icons.rounded.Widgets
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Repeat
import androidx.compose.material.icons.rounded.Shuffle
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material.icons.rounded.SkipPrevious
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.produceState
import androidx.compose.material3.LinearProgressIndicator
import com.wulfify.mobile.DiscordPresence
import com.wulfify.mobile.Downloads
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.wulfify.mobile.ArtistImages
import com.wulfify.mobile.Engine
import com.wulfify.mobile.Library
import com.wulfify.mobile.Store
import com.wulfify.mobile.Sync
import kotlinx.coroutines.launch

// ---- building blocks: titled cards with rows in them ----
@Composable
private fun SCard(title: String? = null, content: @Composable ColumnScope.() -> Unit) {
    if (title != null) Text(title, color = MUTED, fontSize = 13.sp, modifier = Modifier.padding(start = 6.dp, top = 4.dp, bottom = 7.dp))
    Column(Modifier.fillMaxWidth().glass(18.dp).padding(horizontal = 14.dp, vertical = 5.dp), content = content)
    Spacer(Modifier.height(12.dp))
}

@Composable
private fun Line() {
    androidx.compose.foundation.layout.Box(Modifier.fillMaxWidth().height(1.dp).background(border(22)))
}

@Composable
private fun SwitchRow(title: String, desc: String, on: Boolean, onChange: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().clickable { onChange(!on) }.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(title, color = TEXT, fontSize = 15.sp, lineHeight = 19.sp)
            Text(desc, color = MUTED, fontSize = 12.sp, lineHeight = 16.sp, modifier = Modifier.padding(top = 2.dp))
        }
        Spacer(Modifier.width(12.dp))
        Switch(on, onChange, colors = SwitchDefaults.colors(checkedTrackColor = ACCENT, checkedThumbColor = onColor(ACCENT)))
    }
}

// A name with its value on the right, and the slider under it.
@Composable
private fun SliderRow(title: String, shown: String, value: Float, range: ClosedFloatingPointRange<Float> = 0f..1f, onChange: (Float) -> Unit) {
    Row(Modifier.fillMaxWidth().padding(top = 10.dp), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(title, color = TEXT, fontSize = 16.sp)
        Text(shown, color = MUTED, fontSize = 14.sp)
    }
    Slider(value, onChange, valueRange = range, colors = SliderDefaults.colors(thumbColor = TEXT, activeTrackColor = ACCENT, inactiveTrackColor = border(40)))
}

private class SectionInfo(val id: Int, val name: String, val desc: String, val icon: ImageVector)

private val sections = listOf(
    listOf(
        SectionInfo(0, "Playback", "Crossfade, silence, volume", Icons.Rounded.PlayArrow),
        SectionInfo(3, "Music and servers", "Jellyfin, Navidrome, this phone", Icons.Rounded.Storage),
        SectionInfo(2, "Library", "Artists, downloads and storage", Icons.Rounded.LibraryMusic),
    ),
    listOf(
        SectionInfo(4, "Style", "Background and colours", Icons.Rounded.Palette),
        SectionInfo(5, "Widget", "Look of the home screen widget", Icons.Rounded.Widgets),
    ),
    listOf(SectionInfo(6, "Discord", "Show what you're listening to", Icons.Rounded.Forum)),
)

// Opens on the list of sections; each one is a page of its own. Nav.settingsTab is the open section, -1 the list.
@Composable
fun SettingsScreen() {
    val open = sections.flatten().firstOrNull { it.id == Nav.settingsTab }
    fun back() {
        if (open != null) Nav.settingsTab = -1 else Nav.showSettings = false
    }
    BackHandler { back() }
    AppBackground {
        Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                SmallIcon(Icons.Rounded.KeyboardArrowLeft, "Back") { back() }
                Text(open?.name ?: "Settings", color = TEXT, fontSize = 22.sp, fontWeight = FontWeight.Bold)
            }
            // A scroll position of its own for every page, so each opens at the top.
            androidx.compose.runtime.key(open?.id) {
                Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 14.dp, vertical = 8.dp)) {
                    when (open?.id) {
                        null -> SectionList()
                        0 -> PlaybackTab()
                        2 -> LibraryTab()
                        3 -> SourcesTab()
                        4 -> StyleTab()
                        5 -> WidgetTab()
                        else -> DiscordTab()
                    }
                }
            }
        }
    }
}

@Composable
private fun SectionList() {
    for (group in sections) {
        SCard {
            group.forEachIndexed { i, s ->
                if (i > 0) Line()
                Row(Modifier.fillMaxWidth().clickable { Nav.settingsTab = s.id }.padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    androidx.compose.foundation.layout.Box(Modifier.size(34.dp).clip(RoundedCornerShape(10.dp)).background(CONTROLS), contentAlignment = Alignment.Center) {
                        androidx.compose.material3.Icon(s.icon, null, tint = TEXT, modifier = Modifier.size(19.dp))
                    }
                    Spacer(Modifier.width(14.dp))
                    Column(Modifier.weight(1f)) {
                        Text(s.name, color = TEXT, fontSize = 15.sp, lineHeight = 19.sp)
                        Text(s.desc, color = MUTED, fontSize = 12.sp, lineHeight = 16.sp, maxLines = 1)
                    }
                    androidx.compose.material3.Icon(Icons.Rounded.KeyboardArrowRight, null, tint = MUTED, modifier = Modifier.size(22.dp))
                }
            }
        }
    }
    val ctx = LocalContext.current
    val version = remember { runCatching { ctx.packageManager.getPackageInfo(ctx.packageName, 0).versionName }.getOrNull() ?: "" }
    Muted("Wulfify $version", 12, Modifier.padding(start = 6.dp))
}

@Composable
private fun PlaybackTab() {
    val s = Store.settings
    SCard("Between songs") {
        SwitchRow("Skip silence", "Skips the silent start and end of songs, and long gaps. Quiet music is left alone.", s.skipSilence) { v ->
            Store.updateSettings { it.copy(skipSilence = v) }
        }
        Line()
        SwitchRow("Crossfade", "The end of a song fades out while the next one fades in.", s.fade) { v ->
            Store.updateSettings { it.copy(fade = v) }
        }
        if (s.fade) SliderRow("Crossfade length", "${"%.0f".format(s.fadeSecs)} s", s.fadeSecs, 1f..12f) { v -> Store.updateSettings { it.copy(fadeSecs = v) } }
    }
    SCard("Volume") {
        SwitchRow(
            "Play all songs at the same volume",
            "Quietens songs that are louder than the rest, using the loudness data on your Jellyfin server. Songs without it play unchanged.",
            s.normalize,
        ) { v -> Store.updateSettings { it.copy(normalize = v) } }
    }
}

@Composable
private fun LibraryTab() {
    val s = Store.settings
    SCard("Artists") {
        Text("Names with a comma in them", color = TEXT, fontSize = 16.sp, modifier = Modifier.padding(top = 8.dp))
        Muted("One per line. These stay whole instead of being split into separate artists, for example Tyler, The Creator.", 12, maxLines = 4)
        OutlinedTextField(
            s.noSplit, { v -> Store.updateSettings { it.copy(noSplit = v) } },
            Modifier.fillMaxWidth().padding(vertical = 10.dp), minLines = 3,
        )
        Line()
        Row(Modifier.fillMaxWidth().padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("Artist pictures", color = TEXT, fontSize = 16.sp)
                Muted("From your server first, then Deezer and TheAudioDB.", 12, maxLines = 2)
            }
            Spacer(Modifier.width(12.dp))
            Pill(if (ArtistImages.fetching) "Fetching..." else "Fetch again") { if (!ArtistImages.fetching) ArtistImages.refresh(true) }
        }
    }
    StorageSection()
}

// How much room the offline copies take, and how much is left on the phone.
@Composable
private fun StorageSection() {
    val used by produceState(0L, Store.downloaded) { value = withContext(Dispatchers.IO) { Downloads.usedBytes() } }
    val stat = remember(used) { runCatching { android.os.StatFs(Store.app.filesDir.path) }.getOrNull() }
    val total = stat?.totalBytes ?: 0L
    val free = stat?.availableBytes ?: 0L
    SCard("Downloads") {
        Text("${Store.downloaded.size} songs, ${fmtBytes(used)}", color = TEXT, fontSize = 16.sp, modifier = Modifier.padding(top = 8.dp))
        LinearProgressIndicator(
            progress = { if (total > 0) (used.toFloat() / total).coerceIn(0.02f, 1f) else 0f },
            modifier = Modifier.fillMaxWidth().padding(vertical = 10.dp),
            color = ACCENT, trackColor = Color(255, 255, 255, 30),
        )
        if (total > 0) Muted("${fmtBytes(free)} free of ${fmtBytes(total)} on this phone", 12)
        Row(Modifier.padding(vertical = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Pill("Show songs") { Nav.showSettings = false; Nav.detail = Detail.Downloaded }
            if (Downloads.active.isNotEmpty()) Pill("Stop downloading") { Downloads.stopAll() }
            if (Store.downloaded.isNotEmpty()) Pill("Remove all") { Downloads.askRemove(Store.tracks.filter { it.key in Store.downloaded }) }
        }
        Line()
        Muted("Songs up to ${Downloads.ORIGINAL_MAX_KBPS} kbps download as the original file. Bigger ones are saved as a 128 kbps copy.", 12, Modifier.padding(top = 10.dp), maxLines = 4)
        TextButton({ Downloads.redownloadAll() }, enabled = Store.downloaded.isNotEmpty() && Downloads.active.isEmpty()) { Text("Download all of them again") }
    }
    // Files left over from songs that are no longer in the library (for example removed on the server).
    var bump by remember { mutableStateOf(0) }
    val stray by produceState(0 to 0L, Store.downloaded, Store.tracks, bump) { value = withContext(Dispatchers.IO) { Downloads.unmatched() } }
    if (stray.first > 0) {
        SCard("Leftover files") {
            Muted("${stray.first} downloaded file(s) (${fmtBytes(stray.second)}) don't match any song in your library. They usually belong to songs removed from the server; sync with the server first to be sure.", 12, Modifier.padding(top = 8.dp), maxLines = 5)
            TextButton({ Store.scope.launch(Dispatchers.IO) { Downloads.deleteUnmatched(); bump++ } }) { Text("Delete them") }
        }
    }
}

@Composable
private fun SourcesTab() {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val perms = if (Build.VERSION.SDK_INT >= 33) arrayOf(Manifest.permission.READ_MEDIA_AUDIO, Manifest.permission.READ_MEDIA_IMAGES) else arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE)
    val doImport = {
        scope.launch {
            val n = runCatching { Library.importLocal(ctx) }.getOrDefault(-1)
            Engine.toast(if (n >= 0) "Added $n song(s) from this phone" else "Could not read music on this phone")
        }
        Unit
    }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { res ->
        // Music access is required; picture access only lets the app read cover.png in your folders.
        if (res[perms[0]] == true) doImport() else Engine.toast("Permission to read music was denied")
    }

    SCard("Servers") {
        if (Store.servers.isEmpty()) Muted("None added yet.", 13, Modifier.padding(vertical = 8.dp))
        Store.servers.forEachIndexed { i, s ->
            if (i > 0) Line()
            Column(Modifier.fillMaxWidth().padding(vertical = 10.dp)) {
                Text(s.name, color = TEXT, fontSize = 16.sp)
                Muted("${if (s.kind == "jellyfin") "Jellyfin" else "Subsonic / Navidrome"} \u00b7 ${s.url}", 12, maxLines = 2)
                Library.messages[s.id]?.let { (m, err) -> Text(m, color = if (err) Color(255, 140, 140) else MUTED, fontSize = 12.sp) }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(top = 8.dp)) {
                    Pill(if (s.id in Library.syncing) "Syncing..." else "Sync", Icons.Rounded.Refresh) { Library.sync(s) }
                    Pill("Remove") { Library.removeServer(s.id) }
                }
            }
        }
    }
    SCard("This phone") {
        Text(Store.deviceName, color = TEXT, fontSize = 16.sp, modifier = Modifier.padding(top = 8.dp))
        Muted(
            if (Store.firstJellyfin() == null) "Playing on your other devices needs a Jellyfin server."
            else Sync.status.ifBlank { if (Sync.connected) "Connected to your other devices" else "Connecting..." },
            12, Modifier.padding(bottom = 10.dp), maxLines = 3,
        )
        Line()
        Text("Music stored on it", color = TEXT, fontSize = 16.sp, modifier = Modifier.padding(top = 10.dp))
        Muted("Every folder is shown as an album.", 12)
        Row(Modifier.padding(vertical = 10.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Pill("Scan this phone", Icons.Rounded.Refresh) { launcher.launch(perms) }
            if (Store.tracks.any { !it.isRemote }) Pill("Remove from library") { Store.tracks = Store.tracks.filter { it.isRemote }; Store.saveLater() }
        }
    }

    var kind by remember { mutableStateOf("jellyfin") }
    var name by remember { mutableStateOf("") }
    var url by remember { mutableStateOf("") }
    var user by remember { mutableStateOf("") }
    var pass by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    SCard("Add a server") {
        Row(Modifier.padding(vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Pill("Jellyfin", active = kind == "jellyfin", small = true) { kind = "jellyfin" }
            Pill("Subsonic / Navidrome", active = kind == "subsonic", small = true) { kind = "subsonic" }
        }
        val m = Modifier.fillMaxWidth().padding(vertical = 4.dp)
        OutlinedTextField(name, { name = it }, m, singleLine = true, label = { Text("Name (optional)") })
        OutlinedTextField(url, { url = it }, m, singleLine = true, label = { Text("Address, e.g. http://192.168.1.180:8096") })
        OutlinedTextField(user, { user = it }, m, singleLine = true, label = { Text("Username") })
        OutlinedTextField(pass, { pass = it }, m, singleLine = true, label = { Text("Password") }, visualTransformation = PasswordVisualTransformation())
        error?.let { Text(it, color = Color(255, 140, 140), fontSize = 12.sp, modifier = Modifier.padding(vertical = 4.dp)) }
        Button({
            if (url.isBlank() || user.isBlank()) { error = "Enter the address and username"; return@Button }
            busy = true; error = null
            scope.launch {
                error = Library.addServer(kind, name, url, user, pass)
                busy = false
                if (error == null) { name = ""; url = ""; user = ""; pass = "" }
            }
        }, enabled = !busy, modifier = Modifier.padding(top = 8.dp)) {
            androidx.compose.material3.Icon(Icons.Rounded.Add, null)
            Spacer(Modifier.width(8.dp))
            Text(if (busy) "Connecting..." else "Add and sync")
        }
    }
}

// ---- Style: the same colours as the desktop app's Style tab ----
@Composable
private fun StyleTab() {
    val th = Style.theme
    SCard("Background") {
        SwitchRow("Flowing background", "Slowly moving colours instead of the picture. Uses a little more battery.", th.flowBg) { v ->
            Style.update { it.copy(flowBg = v) }
        }
        if (!th.flowBg) { Line(); BackgroundPicture() }
        Line()
        SliderRow("Panel transparency", "${100 - th.containerAlpha * 100 / 255} %", 1f - th.containerAlpha / 255f) { v -> Style.update { it.copy(containerAlpha = ((1f - v) * 255).toInt().coerceIn(0, 255)) } }
        if (!th.flowBg) {
            Line()
            SliderRow("Frost", "${th.frost} %", th.frost / 100f) { v -> Style.update { it.copy(frost = (v * 100).toInt().coerceIn(0, 100)) } }
            Muted("How blurred the picture looks through the panels.", 12, Modifier.padding(bottom = 8.dp), maxLines = 2)
        }
    }
    SCard("Text") {
        ColorRow("Text", "Main text", th.text) { c -> Style.update { it.copy(text = c) } }
        Line()
        ColorRow("Muted", "Artists, labels, secondary text", th.muted) { c -> Style.update { it.copy(muted = c) } }
        Line()
        ColorRow("Dimmed", "Faint text, start of the seek bar", th.dimmed) { c -> Style.update { it.copy(dimmed = c) } }
    }
    SCard("Controls") {
        ColorRow("Accent", "Playing song, switches, shuffle and repeat while on", th.accent) { c -> Style.update { it.copy(accent = c) } }
        Line()
        ColorRow("Highlight", "End of the seek bar", th.highlight) { c -> Style.update { it.copy(highlight = c) } }
        Line()
        ColorRow("Player buttons", "Play, previous, next; shuffle and repeat while off", th.buttons) { c -> Style.update { it.copy(buttons = c) } }
        Line()
        ColorRow("Controls", "Buttons, tabs, tiles and empty covers", th.controls) { c -> Style.update { it.copy(controls = c) } }
    }
    SCard("Panels and rows") {
        ColorRow("Panels", "Tint of the see-through panels", th.container) { c -> Style.update { it.copy(container = c) } }
        Line()
        ColorRow("Borders", "Thin outline of panels and banners", th.border) { c -> Style.update { it.copy(border = c) } }
        Line()
        ColorRow("Selected row", "The playing song uses a lighter version", th.rowSelected) { c -> Style.update { it.copy(rowSelected = c) } }
    }
    SCard("Flowing background") {
        ColorRow("Flow colour 1", "", th.flow1) { c -> Style.update { it.copy(flow1 = c) } }
        Line()
        ColorRow("Flow colour 2", "", th.flow2) { c -> Style.update { it.copy(flow2 = c) } }
    }
    Pill("Reset style to defaults") { Style.reset() }
    Spacer(Modifier.height(16.dp))
}

// ---- Widget: colours and transparency of the home screen music widget ----
private fun rgbList(c: Int) = listOf((c shr 16) and 255, (c shr 8) and 255, c and 255)
private fun rgbInt(l: List<Int>) = (l[0] shl 16) or (l[1] shl 8) or l[2]

@Composable
private fun WidgetTab() {
    // The widget's colours are plain saved values: reading the version is what redraws a card after a change.
    val v = com.wulfify.mobile.WidgetStyle.version
    val st = com.wulfify.mobile.WidgetStyle
    WidgetPreview(v)
    Muted("Changes show on your widget straight away. To add it, long press your home screen and open Widgets.", 12, Modifier.padding(start = 6.dp, top = 8.dp, bottom = 14.dp), maxLines = 3)
    SCard("Background") {
        val o = remember(v) { st.opacity() }
        SliderRow("See-through", "${100 - o} %", 1f - o / 100f) { x -> st.setOpacity(Math.round((1f - x) * 100)) }
        Line()
        ColorRow("Background", "Colour behind the widget", remember(v) { rgbList(st.bg()) }) { c -> st.set("bg", rgbInt(c)) }
        Line()
        WidgetColor("Border", "Thin outline around the widget", "border", remember(v) { st.border() }, remember(v) { st.bg() })
    }
    SCard("Colours") {
        WidgetColor("Accent", "Play button, shuffle and repeat while on, progress bar (Android 12+)", "accent", remember(v) { st.accent() }, 0x006FCF)
        Line()
        WidgetColor("Player buttons", "Play, previous, next; shuffle and repeat while off", "buttons", remember(v) { st.buttons() }, 0xFFFFFF)
        Line()
        WidgetColor("Text", "Song title; artist, album and times use lighter versions", "text", remember(v) { st.text() }, 0xFFFFFF)
    }
    Pill("Reset widget to defaults") { st.reset() }
    Spacer(Modifier.height(16.dp))
}

// An optional colour: shows the default until changed, with a button to go back to it.
@Composable
private fun WidgetColor(title: String, desc: String, key: String, value: Int?, fallback: Int) {
    ColorRow(title, desc, rgbList(value ?: fallback)) { c -> com.wulfify.mobile.WidgetStyle.set(key, rgbInt(c)) }
    if (value != null) {
        TextButton({ com.wulfify.mobile.WidgetStyle.set(key, null) }) { Text("Use default " + title.lowercase(), color = ACCENT) }
    }
}

// A small drawing of the widget with the current colours (the real widget updates too).
@Composable
private fun WidgetPreview(@Suppress("UNUSED_PARAMETER") version: Int) {
    val st = com.wulfify.mobile.WidgetStyle
    fun c(argb: Int, alpha: Int = 255) = Color((argb shr 16) and 255, (argb shr 8) and 255, argb and 255, alpha)
    val shape = RoundedCornerShape(22.dp)
    androidx.compose.foundation.layout.Box(
        Modifier.fillMaxWidth().height(96.dp).clip(shape).background(Color(30, 30, 36))
            .background(c(st.bgColor(), st.fillAlpha())).border(1.dp, c(st.borderColor(), st.borderAlpha()), shape),
    ) {
        Row(Modifier.fillMaxSize().padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
            androidx.compose.foundation.layout.Box(Modifier.size(56.dp).clip(RoundedCornerShape(12.dp)).background(c(st.bgColor(), 140)))
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text("SONG TITLE", color = c(st.textMain()), fontSize = 13.sp, fontWeight = FontWeight.Bold)
                Text("Artist", color = c(st.textSoft(), 0xD9), fontSize = 11.sp)
                Spacer(Modifier.height(8.dp))
                androidx.compose.foundation.layout.Box(Modifier.fillMaxWidth().height(5.dp).clip(RoundedCornerShape(3.dp)).background(Color(255, 255, 255, 64))) {
                    androidx.compose.foundation.layout.Box(
                        Modifier.fillMaxWidth(0.4f).height(5.dp).clip(RoundedCornerShape(3.dp))
                            .background(st.accent()?.let { c(it) } ?: Color(0x3F, 0xA4, 0xFF)),
                    )
                }
                Spacer(Modifier.height(8.dp))
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    androidx.compose.material3.Icon(Icons.Rounded.Shuffle, null, tint = c(st.activeColor()), modifier = Modifier.size(16.dp))
                    androidx.compose.material3.Icon(Icons.Rounded.SkipPrevious, null, tint = c(st.buttonColor()), modifier = Modifier.size(18.dp))
                    androidx.compose.foundation.layout.Box(
                        Modifier.size(24.dp).clip(RoundedCornerShape(12.dp)).background(c(st.playColor(), WidgetStyle_PLAY))
                            .border(1.dp, Color(255, 255, 255, 120), RoundedCornerShape(12.dp)),
                        contentAlignment = Alignment.Center,
                    ) {
                        androidx.compose.material3.Icon(Icons.Rounded.PlayArrow, null, tint = c(st.buttonColor()), modifier = Modifier.size(16.dp))
                    }
                    androidx.compose.material3.Icon(Icons.Rounded.SkipNext, null, tint = c(st.buttonColor()), modifier = Modifier.size(18.dp))
                    androidx.compose.material3.Icon(Icons.Rounded.Repeat, null, tint = c(st.buttonColor()), modifier = Modifier.size(16.dp))
                }
            }
        }
    }
}

private const val WidgetStyle_PLAY = com.wulfify.mobile.WidgetStyle.PLAY_ALPHA

@Composable
private fun BackgroundPicture() {
    val ctx = LocalContext.current
    val dm = ctx.resources.displayMetrics
    val w = minOf(dm.widthPixels, dm.heightPixels)
    val h = maxOf(dm.widthPixels, dm.heightPixels)
    val pick = rememberImagePicker({ "background" }) { path -> if (path != null) Style.setBackground(path) }
    val own = Style.existing(Style.theme.bgImage)
    Text("Background picture", color = TEXT, fontSize = 16.sp, modifier = Modifier.padding(top = 8.dp))
    Muted(
        "Used when the flowing background is off. PNG, JPEG or WebP, at least $w x $h (this phone's screen, upright). " +
            "Other shapes are cropped to fill the screen.",
        12, maxLines = 4,
    )
    Row(Modifier.padding(vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Pill("Choose picture") { pick() }
        if (own != null) Pill("Use default picture") { Style.clearBackground(ctx) }
    }
}

// One colour: a swatch that opens red, green and blue sliders (and see-through amount when the colour has one).
@Composable
private fun ColorRow(title: String, desc: String, value: List<Int>, onChange: (List<Int>) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Row(
        Modifier.fillMaxWidth().clickable { open = !open }.padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        androidx.compose.foundation.layout.Box(
            Modifier.size(34.dp).clip(RoundedCornerShape(8.dp)).background(Color(40, 40, 44))
                .background(value.color()).border(1.dp, border(60), RoundedCornerShape(8.dp)),
        )
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(title, color = TEXT, fontSize = 16.sp)
            if (desc.isNotEmpty()) Muted(desc, 12, maxLines = 2)
        }
        Muted("#%02X%02X%02X".format(value[0], value[1], value[2]), 12)
    }
    if (open) {
        val names = listOf("Red", "Green", "Blue", "See-through")
        val tints = listOf(Color(235, 80, 80), Color(80, 200, 110), Color(80, 140, 240), TEXT)
        value.forEachIndexed { i, v ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(names[i], color = MUTED, fontSize = 12.sp, modifier = Modifier.width(78.dp))
                Slider(
                    v.toFloat(), { x -> onChange(value.toMutableList().also { it[i] = x.toInt().coerceIn(0, 255) }) },
                    valueRange = 0f..255f, modifier = Modifier.weight(1f),
                    colors = SliderDefaults.colors(thumbColor = TEXT, activeTrackColor = tints[i], inactiveTrackColor = border(40)),
                )
                Text("$v", color = MUTED, fontSize = 12.sp, modifier = Modifier.width(34.dp))
            }
        }
    }
}

// ---- Discord: "Listening to" status from the phone, through the Discord app on this phone ----
@Composable
private fun DiscordTab() {
    val s = Store.settings
    SCard {
        SwitchRow("Show what I'm listening to", "Uses the Discord app on this phone (installed and signed in). Pausing clears the status.", s.discord) { v ->
            Store.updateSettings { it.copy(discord = v) }
        }
        Line()
        SwitchRow("Add a \"Find on Spotify\" button", "Other people can tap it to look the song up. Discord doesn't show buttons on your own status.", s.discordSpotify) { v ->
            Store.updateSettings { it.copy(discordSpotify = v) }
        }
        if (DiscordPresence.status.isNotEmpty()) {
            Line()
            Text(DiscordPresence.status, color = TEXT, fontSize = 13.sp, modifier = Modifier.padding(top = 10.dp))
            if (s.discord && DiscordPresence.coverNote.isNotEmpty()) Text(DiscordPresence.coverNote, color = MUTED, fontSize = 12.sp, modifier = Modifier.padding(top = 4.dp))
            if (s.discord && DiscordPresence.answer.isNotEmpty()) Text(DiscordPresence.answer, color = MUTED, fontSize = 12.sp, modifier = Modifier.padding(top = 4.dp))
            Spacer(Modifier.height(8.dp))
        }
    }
    val m = Modifier.fillMaxWidth().padding(vertical = 4.dp)
    SCard("Setup") {
        OutlinedTextField(
            s.discordAppId, { v -> Store.updateSettings { it.copy(discordAppId = v.filter { c -> c.isDigit() }) } }, m, singleLine = true,
            label = { Text("Application ID") },
            supportingText = {
                Text(when {
                    s.discordAppId.isNotBlank() -> "Using this ID"
                    DiscordPresence.pcAppId.isNotBlank() -> "Using the ID from your PC: ${DiscordPresence.pcAppId}"
                    else -> "No ID yet"
                }, color = MUTED)
            },
        )
        OutlinedTextField(
            s.discordImgbb, { v -> Store.updateSettings { it.copy(discordImgbb = v.trim()) } }, m, singleLine = true,
            label = { Text("ImgBB API key (optional)") },
            // Not a placeholder: that only shows after tapping the box, so an empty box said nothing.
            supportingText = {
                Text(when {
                    s.discordImgbb.isNotBlank() -> "Using this key"
                    DiscordPresence.pcImgbb.isNotBlank() -> "Using the key from your PC"
                    else -> "No key yet, so covers come from Deezer"
                }, color = MUTED)
            },
            visualTransformation = PasswordVisualTransformation(),
        )
        Text(
            "Leave these empty to use the ones from Wulfify on your PC (shared through your Jellyfin server). With an ImgBB key " +
                "your own covers are used, each uploaded once. Without one they come from Deezer, which doesn't have everything.",
            color = MUTED, fontSize = 12.sp, lineHeight = 16.sp, modifier = Modifier.padding(top = 6.dp, bottom = 8.dp),
        )
    }
}
