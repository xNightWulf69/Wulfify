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
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.KeyboardArrowLeft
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

@Composable
private fun SwitchRow(title: String, desc: String, on: Boolean, onChange: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(title, color = TEXT, fontSize = 16.sp)
            Muted(desc, 12, maxLines = 4)
        }
        Spacer(Modifier.width(12.dp))
        Switch(on, onChange, colors = SwitchDefaults.colors(checkedTrackColor = ACCENT, checkedThumbColor = onColor(ACCENT)))
    }
}

@Composable
fun SettingsScreen() {
    BackHandler { Nav.showSettings = false }
    AppBackground {
        Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                SmallIcon(Icons.Rounded.KeyboardArrowLeft, "Back") { Nav.showSettings = false }
                Text("Settings", color = TEXT, fontSize = 22.sp, fontWeight = FontWeight.Bold)
            }
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 14.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf("Mixing", "Sound", "Library", "Sources", "Style", "Widget", "Discord").forEachIndexed { i, n -> Pill(n, active = Nav.settingsTab == i) { Nav.settingsTab = i } }
            }
            Column(Modifier.fillMaxSize().padding(14.dp).glass(20.dp).verticalScroll(rememberScrollState()).padding(16.dp)) {
                when (Nav.settingsTab) {
                    0 -> MixingTab()
                    1 -> SoundTab()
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

@Composable
private fun MixingTab() {
    val s = Store.settings
    SwitchRow("Skip silence", "Skips silent parts of a song, including the quiet end, so the next song starts sooner.", s.skipSilence) { v ->
        Store.updateSettings { it.copy(skipSilence = v) }
    }
    SwitchRow("Crossfade between songs", "Near the end of a song the next one starts and fades in while this one fades out, so they overlap (the same as the desktop app). There is no beat matching.", s.fade) { v ->
        Store.updateSettings { it.copy(fade = v) }
    }
    if (s.fade) {
        Text("Fade length: ${"%.0f".format(s.fadeSecs)} seconds", color = TEXT, fontSize = 14.sp, modifier = Modifier.padding(top = 8.dp))
        Slider(
            s.fadeSecs, { v -> Store.updateSettings { it.copy(fadeSecs = v) } }, valueRange = 1f..12f,
            colors = SliderDefaults.colors(thumbColor = TEXT, activeTrackColor = ACCENT, inactiveTrackColor = Color(255, 255, 255, 40)),
        )
    }
}

@Composable
private fun SoundTab() {
    val s = Store.settings
    SwitchRow(
        "Play all songs at the same volume",
        "Quietens songs that are louder than the rest, using the loudness scan stored on your Jellyfin server (run the library scan there so songs have loudness data). Songs without data play unchanged.",
        s.normalize,
    ) { v -> Store.updateSettings { it.copy(normalize = v) } }
}

@Composable
private fun LibraryTab() {
    val s = Store.settings
    Text("Artist names that must not be split", color = TEXT, fontSize = 16.sp)
    Muted("Artist tags are split on commas. Names listed here (one per line) stay whole, for example Tyler, The Creator.", 12, maxLines = 4)
    OutlinedTextField(
        s.noSplit, { v -> Store.updateSettings { it.copy(noSplit = v) } },
        Modifier.fillMaxWidth().padding(vertical = 10.dp), minLines = 3,
    )
    Button({ ArtistImages.refresh(true) }, enabled = !ArtistImages.fetching) {
        androidx.compose.material3.Icon(Icons.Rounded.Refresh, null)
        Spacer(Modifier.width(8.dp))
        Text(if (ArtistImages.fetching) "Fetching..." else "Fetch artist pictures again")
    }
    Muted("Pictures come from your Jellyfin server first, then Deezer and TheAudioDB.", 12, maxLines = 3, modifier = Modifier.padding(top = 8.dp))
    StorageSection()
}

// How much room the offline copies take, and how much is left on the phone.
@Composable
private fun StorageSection() {
    val used by produceState(0L, Store.downloaded) { value = withContext(Dispatchers.IO) { Downloads.usedBytes() } }
    val stat = remember(used) { runCatching { android.os.StatFs(Store.app.filesDir.path) }.getOrNull() }
    val total = stat?.totalBytes ?: 0L
    val free = stat?.availableBytes ?: 0L
    Spacer(Modifier.height(24.dp))
    Text("Storage", color = MUTED, fontSize = 12.sp, fontWeight = FontWeight.Bold)
    Text("${fmtBytes(used)} used by ${Store.downloaded.size} downloaded songs", color = TEXT, fontSize = 16.sp, modifier = Modifier.padding(top = 4.dp))
    LinearProgressIndicator(
        progress = { if (total > 0) (used.toFloat() / total).coerceIn(0.02f, 1f) else 0f },
        modifier = Modifier.fillMaxWidth().padding(vertical = 10.dp),
        color = ACCENT, trackColor = Color(255, 255, 255, 30),
    )
    if (total > 0) Muted("${fmtBytes(free)} free of ${fmtBytes(total)} on this phone", 12)
    Row(Modifier.padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button({ Nav.showSettings = false; Nav.detail = Detail.Downloaded }) { Text("Show downloaded songs") }
        TextButton({ Downloads.askRemove(Store.tracks.filter { it.key in Store.downloaded }) }, enabled = Store.downloaded.isNotEmpty()) { Text("Remove all") }
    }
    Muted("Songs up to ${Downloads.ORIGINAL_MAX_KBPS} kbps download as the original file. Bigger ones (FLAC, 256 or 320 kbps) are saved as a 128 kbps Opus copy. Songs downloaded before version 0.5.2 were saved at 96 kbps; download them again to get the better copy.", 12, Modifier.padding(top = 10.dp), maxLines = 6)
    TextButton({ Downloads.redownloadAll() }, enabled = Store.downloaded.isNotEmpty() && Downloads.active.isEmpty()) { Text("Download all again (needs the server)") }
    // Files left over from songs that are no longer in the library (for example removed on the server).
    var bump by remember { mutableStateOf(0) }
    val stray by produceState(0 to 0L, Store.downloaded, Store.tracks, bump) { value = withContext(Dispatchers.IO) { Downloads.unmatched() } }
    if (stray.first > 0) {
        Muted("${stray.first} downloaded file(s) (${fmtBytes(stray.second)}) don't match any song in your library. They usually belong to songs removed from the server; sync with the server first to be sure.", 12, Modifier.padding(top = 10.dp), maxLines = 4)
        TextButton({ Store.scope.launch(Dispatchers.IO) { Downloads.deleteUnmatched(); bump++ } }) { Text("Delete leftover files") }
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

    Text("This device", color = MUTED, fontSize = 12.sp, fontWeight = FontWeight.Bold)
    Text(Store.deviceName, color = TEXT, fontSize = 16.sp)
    if (Store.firstJellyfin() != null) Muted(if (Sync.connected) Sync.status.ifBlank { "Connected" } else Sync.status.ifBlank { "Connecting..." }, 12, maxLines = 3)
    else Muted("Cross-device control needs a Jellyfin server.", 12, maxLines = 2)

    Spacer(Modifier.height(18.dp))
    Text("Music on this phone", color = MUTED, fontSize = 12.sp, fontWeight = FontWeight.Bold)
    Muted("Every folder is shown as an album.", 12)
    Row(Modifier.padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Pill("Scan this phone", Icons.Rounded.Refresh, primary = true) { launcher.launch(perms) }
        if (Store.tracks.any { !it.isRemote }) Pill("Remove from library") { Store.tracks = Store.tracks.filter { it.isRemote }; Store.saveLater() }
    }

    Spacer(Modifier.height(20.dp))
    Text("Servers", color = MUTED, fontSize = 12.sp, fontWeight = FontWeight.Bold)
    Store.servers.forEach { s ->
        Column(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
            Text(s.name, color = TEXT, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
            Muted("${if (s.kind == "jellyfin") "Jellyfin" else "Subsonic / Navidrome"} \u00b7 ${s.url}", 12, maxLines = 2)
            Library.messages[s.id]?.let { (m, err) -> Text(m, color = if (err) Color(255, 140, 140) else MUTED, fontSize = 12.sp) }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(top = 6.dp)) {
                Pill(if (s.id in Library.syncing) "Syncing..." else "Sync", Icons.Rounded.Refresh) { Library.sync(s) }
                Pill("Remove") { Library.removeServer(s.id) }
            }
        }
    }

    var kind by remember { mutableStateOf("jellyfin") }
    var name by remember { mutableStateOf("") }
    var url by remember { mutableStateOf("") }
    var user by remember { mutableStateOf("") }
    var pass by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    Spacer(Modifier.height(10.dp))
    Text("Add a server", color = TEXT, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
    Row(Modifier.padding(vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Pill("Jellyfin", active = kind == "jellyfin") { kind = "jellyfin" }
        Pill("Subsonic / Navidrome", active = kind == "subsonic") { kind = "subsonic" }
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
    TextButton({ Nav.showSettings = false }) { Text("Done") }
}

// ---- Style: the same colours as the desktop app's Style tab ----
@Composable
private fun StyleTab() {
    val th = Style.theme
    SwitchRow("Flowing background", "Slowly moving colours behind the app instead of the picture. Uses a little more battery.", th.flowBg) { v ->
        Style.update { it.copy(flowBg = v) }
    }
    Text("Panel transparency: ${(100 - th.containerAlpha * 100 / 255)} %", color = TEXT, fontSize = 14.sp, modifier = Modifier.padding(top = 8.dp))
    Slider(
        1f - th.containerAlpha / 255f, { v -> Style.update { it.copy(containerAlpha = ((1f - v) * 255).toInt().coerceIn(0, 255)) } },
        colors = SliderDefaults.colors(thumbColor = TEXT, activeTrackColor = ACCENT, inactiveTrackColor = border(40)),
    )
    Text("Frost: ${th.frost} %", color = TEXT, fontSize = 14.sp, modifier = Modifier.padding(top = 4.dp))
    Slider(
        th.frost / 100f, { v -> Style.update { it.copy(frost = (v * 100).toInt().coerceIn(0, 100)) } },
        colors = SliderDefaults.colors(thumbColor = TEXT, activeTrackColor = ACCENT, inactiveTrackColor = border(40)),
    )
    Muted("How blurred the picture background looks through the panels: 0 % is clear glass, 100 % heavily frosted. Only with a picture background, not the flowing one.", 12, maxLines = 3)
    Spacer(Modifier.height(6.dp))
    BackgroundPicture()
    Spacer(Modifier.height(6.dp))
    ColorRow("Text", "main text", th.text) { c -> Style.update { it.copy(text = c) } }
    ColorRow("Muted", "artists, labels, secondary text", th.muted) { c -> Style.update { it.copy(muted = c) } }
    ColorRow("Dimmed", "faint text, start of the seek bar", th.dimmed) { c -> Style.update { it.copy(dimmed = c) } }
    ColorRow("Accent", "playing song, shuffle and repeat while on, switches", th.accent) { c -> Style.update { it.copy(accent = c) } }
    ColorRow("Highlight", "end of the seek bar", th.highlight) { c -> Style.update { it.copy(highlight = c) } }
    ColorRow("Controls", "buttons, tabs, tiles and empty covers", th.controls) { c -> Style.update { it.copy(controls = c) } }
    ColorRow("Player buttons", "play / pause, previous, next; shuffle and repeat while off", th.buttons) { c -> Style.update { it.copy(buttons = c) } }
    ColorRow("Panels", "tint of the see-through panels", th.container) { c -> Style.update { it.copy(container = c) } }
    ColorRow("Borders", "thin outline of panels and banners", th.border) { c -> Style.update { it.copy(border = c) } }
    ColorRow("Selected row", "selected songs; the playing song uses a lighter version", th.rowSelected) { c -> Style.update { it.copy(rowSelected = c) } }
    ColorRow("Flow colour 1", "flowing background", th.flow1) { c -> Style.update { it.copy(flow1 = c) } }
    ColorRow("Flow colour 2", "flowing background", th.flow2) { c -> Style.update { it.copy(flow2 = c) } }
    Spacer(Modifier.height(10.dp))
    Pill("Reset style to defaults") { Style.reset() }
}

// ---- Widget: colours and transparency of the home screen music widget ----
private fun rgbList(c: Int) = listOf((c shr 16) and 255, (c shr 8) and 255, c and 255)
private fun rgbInt(l: List<Int>) = (l[0] shl 16) or (l[1] shl 8) or l[2]

@Composable
private fun WidgetTab() {
    @Suppress("UNUSED_VARIABLE") val v = com.wulfify.mobile.WidgetStyle.version // redraw after every change
    val st = com.wulfify.mobile.WidgetStyle
    Text("Home screen widget", color = TEXT, fontSize = 16.sp)
    Muted("Long press your home screen, open Widgets and add Wulfify. Changes show on the widget straight away.", 12, maxLines = 3)
    Spacer(Modifier.height(10.dp))
    WidgetPreview()
    Spacer(Modifier.height(10.dp))
    Text("Background: ${st.opacity()} % colour, ${100 - st.opacity()} % see-through", color = TEXT, fontSize = 14.sp)
    Slider(
        st.opacity() / 100f, { x -> st.setOpacity(Math.round(x * 100)) },
        colors = SliderDefaults.colors(thumbColor = TEXT, activeTrackColor = ACCENT, inactiveTrackColor = border(40)),
    )
    ColorRow("Background", "colour behind the widget", rgbList(st.bg())) { c -> st.set("bg", rgbInt(c)) }
    WidgetColor("Accent", "play button, shuffle and repeat while on, and the progress bar (Android 12+). Default: blue", "accent", st.accent(), 0x006FCF)
    WidgetColor("Player buttons", "play / pause, previous, next; shuffle and repeat while off. Default: white", "buttons", st.buttons(), 0xFFFFFF)
    WidgetColor("Text", "song title; artist, album and times use lighter versions. Default: white", "text", st.text(), 0xFFFFFF)
    WidgetColor("Border", "thin outline around the widget. Default: the background colour", "border", st.border(), st.bg())
    Spacer(Modifier.height(10.dp))
    Pill("Reset widget to defaults") { st.reset() }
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
private fun WidgetPreview() {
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
            Muted(desc, 12, maxLines = 2)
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
    SwitchRow(
        "Show what I'm listening to on Discord",
        "Uses the Discord app on this phone (it must be installed and signed in). Pausing clears the status.",
        s.discord,
    ) { v -> Store.updateSettings { it.copy(discord = v) } }
    SwitchRow(
        "Add a \"Find on Spotify\" button",
        "Other people can tap it to search Spotify for the song. Discord doesn't show buttons on your own status.",
        s.discordSpotify,
    ) { v -> Store.updateSettings { it.copy(discordSpotify = v) } }
    val m = Modifier.fillMaxWidth().padding(vertical = 4.dp)
    OutlinedTextField(
        s.discordAppId, { v -> Store.updateSettings { it.copy(discordAppId = v.filter { c -> c.isDigit() }) } }, m, singleLine = true,
        label = { Text("Application ID") },
        placeholder = { Text(if (DiscordPresence.pcAppId.isNotBlank()) "From your PC: ${DiscordPresence.pcAppId}" else "e.g. 1234567890123456789") },
    )
    OutlinedTextField(
        s.discordImgbb, { v -> Store.updateSettings { it.copy(discordImgbb = v.trim()) } }, m, singleLine = true,
        label = { Text("ImgBB API key (optional)") },
        placeholder = { Text(if (DiscordPresence.pcImgbb.isNotBlank()) "From your PC" else "For your own album covers") },
        visualTransformation = PasswordVisualTransformation(),
    )
    Text(
        "Leave these empty to use the ones from Wulfify on your PC (they are shared through your Jellyfin server). " +
            "The application ID is the same Discord application you made for the PC. Covers come from Deezer unless an " +
            "ImgBB key is set, then your own covers are uploaded once each. While the phone sets its own status, the PC " +
            "stops showing the phone's song for it.",
        color = MUTED, fontSize = 12.sp, modifier = Modifier.padding(top = 6.dp),
    )
    if (DiscordPresence.status.isNotEmpty()) {
        Text(DiscordPresence.status, color = TEXT, fontSize = 13.sp, modifier = Modifier.padding(top = 10.dp))
    }
    if (s.discord && DiscordPresence.answer.isNotEmpty()) {
        Text(DiscordPresence.answer, color = MUTED, fontSize = 12.sp, modifier = Modifier.padding(top = 4.dp))
    }
}
