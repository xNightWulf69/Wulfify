package com.wulfify.mobile.ui

import android.os.Build
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Devices
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.DownloadDone
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material.icons.rounded.MoreVert
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.QueueMusic
import androidx.compose.material.icons.rounded.Repeat
import androidx.compose.material.icons.rounded.RepeatOne
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.rounded.Shuffle
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material.icons.rounded.SkipPrevious
import androidx.compose.material.icons.rounded.Subject
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.Icon
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil.compose.AsyncImage
import com.wulfify.mobile.Browse
import com.wulfify.mobile.Downloads
import com.wulfify.mobile.Engine
import com.wulfify.mobile.Lyrics
import com.wulfify.mobile.OwnLyrics
import com.wulfify.mobile.PlaylistSync
import com.wulfify.mobile.LyricsState
import com.wulfify.mobile.Media
import com.wulfify.mobile.Store

// ---- Compact player above the navigation bar ----
@Composable
fun MiniPlayer() {
    val t = Engine.current ?: return
    val frac = if (Engine.duration > 0) (Engine.posShown / Engine.duration).toFloat().coerceIn(0f, 1f) else 0f
    Column(Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 4.dp).glass(18.dp).clickable { Nav.showNow = true }) {
        Row(Modifier.padding(start = 8.dp, end = 4.dp, top = 8.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            SmoothCover(t, Modifier.size(46.dp), size = 200)
            Spacer(Modifier.width(12.dp))
            // Song change: the old title slides up and fades as the new one rises in.
            SongChange(t, Modifier.weight(1f)) { s ->
                Column {
                    Text(s.title, color = TEXT, fontSize = 15.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        if (Engine.following) {
                            Icon(Icons.Rounded.Devices, null, tint = ACCENT, modifier = Modifier.size(13.dp))
                            Spacer(Modifier.width(4.dp))
                            Text(Engine.outputName, color = ACCENT, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        } else Muted(s.artist)
                    }
                }
            }
            Box(Modifier.size(44.dp).clip(CircleShape).clickable { Store.toggleLike(t.key) }, contentAlignment = Alignment.Center) {
                Heart(Store.isLiked(t.key), 22.dp)
            }
            Box(Modifier.size(44.dp).clip(CircleShape).clickable { Engine.togglePlay() }, contentAlignment = Alignment.Center) {
                Icon(if (Engine.isPlaying) Icons.Rounded.Pause else Icons.Rounded.PlayArrow, null, tint = BUTTONS, modifier = Modifier.size(30.dp))
            }
            Box(Modifier.size(40.dp).clip(CircleShape).clickable { Engine.next() }, contentAlignment = Alignment.Center) {
                Icon(Icons.Rounded.SkipNext, null, tint = BUTTONS, modifier = Modifier.size(26.dp))
            }
        }
        Box(Modifier.fillMaxWidth().height(3.dp).background(Color(255, 255, 255, 34))) {
            Box(Modifier.fillMaxWidth(frac).height(3.dp).background(Brush.horizontalGradient(listOf(DIMMED, HIGHLIGHT))))
        }
    }
}

// Album on one line, then each artist (split on commas) on the next. Tapping one opens its page.
// The album page is found by the song, so an album whose folder name differs from its tag still works.
@Composable
fun TrackLinks(t: com.wulfify.mobile.Track, albumSize: Int, artistSize: Int, onOpen: () -> Unit = { Nav.showNow = false }) {
    val album = Browse.data().albums.firstOrNull { t.key in it.keys }
    val albumName = album?.name ?: t.album
    if (albumName.isNotBlank()) {
        Text(
            albumName, color = TEXT_SOFT, fontSize = albumSize.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
            modifier = Modifier.clickable(enabled = album != null) { if (album != null) { onOpen(); Nav.tab = Nav.ALBUMS; Nav.detail = Detail.Album(album.key) } },
        )
    }
    val names = Browse.splitArtists(t.artist, Browse.protectedNames(Store.settings.noSplit))
    Row(Modifier.horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
        names.forEachIndexed { i, n ->
            Text(
                n, color = MUTED, fontSize = artistSize.sp, maxLines = 1,
                modifier = Modifier.clickable { onOpen(); Nav.tab = Nav.ARTISTS; Nav.detail = Detail.Artist(n.lowercase()) },
            )
            if (i < names.size - 1) Text(", ", color = MUTED, fontSize = artistSize.sp)
        }
    }
}

@Composable
private fun CtrlIcon(icon: ImageVector, on: Boolean = false, size: Int = 28, onClick: () -> Unit) {
    Box(Modifier.size(52.dp).clip(CircleShape).clickable(onClick = onClick), contentAlignment = Alignment.Center) {
        Icon(icon, null, tint = if (on) ACCENT else BUTTONS, modifier = Modifier.size(size.dp))
        if (on) Box(Modifier.align(Alignment.BottomCenter).padding(bottom = 6.dp).size(4.dp).clip(CircleShape).background(ACCENT))
    }
}

// ---- Full-screen player ----
@Composable
fun NowPlayingScreen() {
    val t = Engine.current
    var lyricsOn by remember { mutableStateOf(false) }
    var preview by remember { mutableStateOf<Float?>(null) }
    val dur = Engine.duration.coerceAtLeast(1.0)

    Box(Modifier.fillMaxSize().background(BG)) {
        // Blurred artwork as the backdrop (cross-fades to the next song's)
        SmoothImage(
            Media.cover(t, 300),
            Modifier.fillMaxSize().alpha(0.85f).then(if (Build.VERSION.SDK_INT >= 31) Modifier.blur(60.dp) else Modifier),
            300,
        )
        // Darkened enough for the text, light enough that the cover's colours tint the screen; the cover
        // itself stays clearly brighter than this backdrop.
        Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(Color(0, 0, 0, 70), Color(0, 0, 0, 120), Color(0, 0, 0, 175)))))

        Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().padding(horizontal = 22.dp)) {
            // top bar
            Row(Modifier.fillMaxWidth().padding(top = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                SmallIcon(Icons.Rounded.KeyboardArrowDown, "Close") { Nav.showNow = false }
                Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(if (Engine.following) "PLAYING ON" else "NOW PLAYING", color = MUTED, fontSize = 11.sp, fontWeight = FontWeight.Bold)
                    Text(if (Engine.following) Engine.outputName else (t?.album ?: ""), color = if (Engine.following) ACCENT else TEXT, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                SmallIcon(Icons.Rounded.MoreVert, "More") { if (t != null) Nav.menu = TrackMenuReq(t, null) }
            }

            // artwork or lyrics
            Box(Modifier.weight(1f).fillMaxWidth().padding(vertical = 14.dp), contentAlignment = Alignment.Center) {
                if (lyricsOn && t != null) {
                    Box(Modifier.fillMaxSize().glass(24.dp, frost = false)) {
                        // Song change: the old lyrics fade out as the new ones fade in.
                        androidx.compose.animation.Crossfade(t, Modifier.fillMaxSize(), androidx.compose.animation.core.tween(SONG_ANIM_MS), label = "lyrics") { s -> LyricsPanel(s) }
                    }
                } else {
                    SmoothCover(t, Modifier.fillMaxWidth().aspectRatio(1f), RoundedCornerShape(24.dp), 900)
                }
            }

            // title, album and artists (album and each artist open their page) + like
            Row(verticalAlignment = Alignment.CenterVertically) {
                SongChange(t, Modifier.weight(1f)) { s ->
                    Column {
                        Text(s?.title ?: "Nothing playing", color = TEXT, fontSize = 22.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        if (s != null) TrackLinks(s, 15, 16)
                    }
                }
                if (t != null) Box(Modifier.size(48.dp).clip(CircleShape).clickable { Store.toggleLike(t.key) }, contentAlignment = Alignment.Center) {
                    Heart(Store.isLiked(t.key), 28.dp)
                }
            }

            // seek bar
            SeekBar(
                frac = (Engine.posShown / dur).toFloat(),
                onSeek = { Engine.seekTo(it * dur) },
                modifier = Modifier.padding(top = 10.dp),
                onPreview = { preview = it },
            )
            Row(Modifier.fillMaxWidth()) {
                Text(fmtTime(preview?.let { it * dur } ?: Engine.posShown), color = MUTED, fontSize = 12.sp, modifier = Modifier.weight(1f))
                Text(fmtTime(dur), color = MUTED, fontSize = 12.sp)
            }

            // transport
            Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                CtrlIcon(Icons.Rounded.Shuffle, Engine.shuffle) { Engine.toggleShuffle() }
                CtrlIcon(Icons.Rounded.SkipPrevious, size = 36) { Engine.prev() }
                Box(Modifier.size(72.dp).clip(CircleShape).background(BUTTONS).clickable { Engine.togglePlay() }, contentAlignment = Alignment.Center) {
                    Icon(if (Engine.isPlaying) Icons.Rounded.Pause else Icons.Rounded.PlayArrow, null, tint = onColor(BUTTONS), modifier = Modifier.size(42.dp))
                }
                CtrlIcon(Icons.Rounded.SkipNext, size = 36) { Engine.next() }
                // Off (grey), repeat list (lit), repeat this song (lit, with a 1).
                CtrlIcon(if (Engine.repeatOne) Icons.Rounded.RepeatOne else Icons.Rounded.Repeat, Engine.repeatMode != 0) { Engine.toggleRepeat() }
            }

            // device, lyrics, download, queue
            Row(Modifier.fillMaxWidth().padding(bottom = 8.dp), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                Row(
                    Modifier.clip(RoundedCornerShape(50)).clickable { Nav.showDevices = true }.padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(Icons.Rounded.Devices, null, tint = if (Engine.following) ACCENT else TEXT, modifier = Modifier.size(22.dp))
                    Spacer(Modifier.width(6.dp))
                    Text(if (Engine.following) Engine.outputName else "This phone", color = if (Engine.following) ACCENT else MUTED, fontSize = 12.sp, maxLines = 1, modifier = Modifier.padding(end = 2.dp).then(Modifier))
                }
                Row {
                    if (t != null && t.isRemote) {
                        val dl = t.key in Store.downloaded
                        SmallIcon(if (dl) WulfIcons.Downloaded else WulfIcons.Download, "Download") {
                            if (dl) Downloads.askRemove(listOf(t)) else Downloads.download(listOf(t))
                        }
                    }
                    SmallIcon(WulfIcons.Lyrics, "Lyrics") { lyricsOn = !lyricsOn }
                    SmallIcon(WulfIcons.Queue, "Queue") { Nav.showQueue = true }
                }
            }
        }
    }
}

// ---- Lyrics page: same data, matching and sync options as the desktop app ----
@Composable
fun LyricsPanel(t: com.wulfify.mobile.Track) {
    var attempt by remember(t.key) { mutableStateOf(0) }
    val state by produceState<LyricsState>(LyricsState.Loading, t.key, attempt, OwnLyrics.version) {
        value = LyricsState.Loading
        if (attempt > 0) Lyrics.forget(t)
        value = Lyrics.get(t)
    }
    var settingsOpen by remember { mutableStateOf(false) }
    // Your own lyrics: the text being edited (null = closed). A file opens in the same window to check first.
    var editing by remember(t.key) { mutableStateOf<String?>(null) }
    val own = remember(t.key, OwnLyrics.version) { OwnLyrics.textFor(t) }
    val ctx = androidx.compose.ui.platform.LocalContext.current
    val pickFile = androidx.activity.compose.rememberLauncherForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.OpenDocument(),
    ) { uri ->
        if (uri != null) {
            val text = OwnLyrics.readFile(ctx, uri)
            if (text != null) editing = text else Engine.toast("Could not read lyrics from that file")
        }
    }
    // Phones don't know what a .lrc file is, so any file can be picked.
    val loadFile: () -> Unit = { pickFile.launch(arrayOf("*/*")) }
    editing?.let { text -> OwnLyricsDialog(t, text, own != null, loadFile) { editing = null } }
    val offset = Store.offsets[Lyrics.syncKey(t)] ?: Store.offsets[t.key] ?: 0.0
    val font = Store.settings.lyricsFont

    Box(Modifier.fillMaxSize()) {
        when (val s = state) {
            is LyricsState.Loading -> Center("Looking for lyrics...")
            is LyricsState.NotFound -> Retry("No lyrics found for this song", { editing = "" }) { attempt++ }
            is LyricsState.Failed -> Retry(s.msg, { editing = "" }) { attempt++ }
            is LyricsState.Plain -> LazyColumn(Modifier.fillMaxSize().padding(horizontal = 18.dp), contentPadding = androidx.compose.foundation.layout.PaddingValues(vertical = 28.dp)) {
                item { Text(s.text, color = TEXT, fontSize = font.sp, lineHeight = (font * 1.4f).sp, fontWeight = FontWeight.SemiBold) }
            }
            is LyricsState.Synced -> {
                val pos = Engine.posShown + offset
                val active = s.lines.indexOfLast { it.t <= pos }.coerceAtLeast(0)
                val list = rememberLazyListState()
                // Scrolling by hand holds the view for 3 seconds after the finger lifts, like the desktop.
                val dragged by list.interactionSource.collectIsDraggedAsState()
                var manualUntil by remember { mutableStateOf(0L) }
                LaunchedEffect(dragged) {
                    if (dragged) manualUntil = Long.MAX_VALUE
                    else if (manualUntil == Long.MAX_VALUE) manualUntil = System.currentTimeMillis() + 3000
                }
                val anchor = with(androidx.compose.ui.platform.LocalDensity.current) { 110.dp.toPx() }
                LaunchedEffect(active, t.key, manualUntil) {
                    if (manualUntil == Long.MAX_VALUE) return@LaunchedEffect
                    val wait = manualUntil - System.currentTimeMillis()
                    if (wait > 0) kotlinx.coroutines.delay(wait)
                    val info = list.layoutInfo.visibleItemsInfo.firstOrNull { it.index == active }
                    if (info != null) {
                        // Fixed 0.55 s ease to the next line: no slow creeping tail.
                        list.animateScrollBy(
                            info.offset - anchor,
                            androidx.compose.animation.core.tween(550, easing = androidx.compose.animation.core.CubicBezierEasing(0.33f, 0f, 0.2f, 1f)),
                        )
                    } else list.scrollToItem((active - 2).coerceAtLeast(0))
                }
                val big = font * 1.12f
                LazyColumn(Modifier.fillMaxSize().padding(horizontal = 18.dp), state = list, contentPadding = androidx.compose.foundation.layout.PaddingValues(vertical = 60.dp)) {
                    itemsIndexed(s.lines) { i, line ->
                        val a = i == active
                        // Every line is laid out at the large size and scaled down as a picture, so lines keep
                        // their place and the size change is perfectly smooth.
                        val scale by androidx.compose.animation.core.animateFloatAsState(
                            if (a) 1f else 1f / 1.12f, androidx.compose.animation.core.tween(550, easing = androidx.compose.animation.core.CubicBezierEasing(0.33f, 0f, 0.2f, 1f)), label = "ls",
                        )
                        val base = TEXT
                        val restColor = base.copy(alpha = if (i < active) 0.36f else 0.55f)
                        val col by androidx.compose.animation.animateColorAsState(if (a) base else restColor, androidx.compose.animation.core.tween(400), label = "lc")
                        val mod = Modifier.fillMaxWidth()
                            .graphicsLayer {
                                scaleX = scale; scaleY = scale
                                transformOrigin = androidx.compose.ui.graphics.TransformOrigin(0f, 0.5f)
                            }
                            .clickable { Engine.seekTo((line.t - offset).coerceAtLeast(0.0)) }
                            .padding(vertical = 8.dp)
                        if (a && line.words.isNotEmpty()) {
                            // Word by word: sung words are full colour, the word being sung fades in, the rest wait dimmed.
                            val styled = buildAnnotatedString {
                                line.words.forEach { w ->
                                    val k = ((pos - w.t) / w.d.coerceAtLeast(0.12)).coerceIn(0.0, 1.0).toFloat()
                                    withStyle(SpanStyle(color = lerp(restColor, base, k))) { append(w.text) }
                                }
                            }
                            Text(styled, fontSize = big.sp, fontWeight = FontWeight.Bold, lineHeight = (big * 1.25f).sp, modifier = mod)
                        } else {
                            Text(
                                line.text.ifBlank { "\u266a" }, color = col,
                                fontSize = big.sp, fontWeight = FontWeight.Bold, lineHeight = (big * 1.25f).sp, modifier = mod,
                            )
                        }
                    }
                }
            }
        }
        // sync delay and text size live behind a gear, like on the desktop
        Box(Modifier.align(Alignment.TopEnd).padding(4.dp)) {
            SmallIcon(Icons.Rounded.Settings, "Lyrics settings") { settingsOpen = true }
            DropdownMenu(settingsOpen, { settingsOpen = false }) {
                Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp).width(240.dp)) {
                    Text("Sync delay: ${"%+.1f".format(offset)} s", color = TEXT, fontSize = 14.sp)
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        TextButton({ PlaylistSync.setOffset(t, Math.round((offset - 0.1) * 10) / 10.0) }) { Text("-0.1") }
                        TextButton({ PlaylistSync.setOffset(t, 0.0) }) { Text("Reset") }
                        TextButton({ PlaylistSync.setOffset(t, Math.round((offset + 0.1) * 10) / 10.0) }) { Text("+0.1") }
                    }
                    Text("Text size: ${font.toInt()}", color = TEXT, fontSize = 14.sp)
                    Slider(
                        font, { v -> Store.updateSettings { it.copy(lyricsFont = v) } }, valueRange = 16f..40f,
                        colors = SliderDefaults.colors(thumbColor = TEXT, activeTrackColor = ACCENT),
                    )
                    Text(if (own != null) "Showing your own lyrics" else "Use your own lyrics", color = TEXT, fontSize = 14.sp)
                    Row(Modifier.padding(top = 8.dp, bottom = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Pill("Load file") { settingsOpen = false; loadFile() }
                        Pill(if (own != null) "Edit" else "Paste") { settingsOpen = false; editing = own ?: "" }
                    }
                }
            }
        }
    }
}

// Paste, check or change the lyrics of a song. Lines that start with a time become synced lyrics.
@Composable
private fun OwnLyricsDialog(t: com.wulfify.mobile.Track, start: String, had: Boolean, onFile: () -> Unit, close: () -> Unit) {
    var text by remember(start) { mutableStateOf(start) }
    val tidy = remember(text) { OwnLyrics.tidy(text) }
    val kind = remember(tidy) {
        if (tidy.isEmpty()) "Synced lyrics need a time at the start of each line, like [00:12.50]"
        else when (val s = OwnLyrics.toState(tidy)) {
            is LyricsState.Synced -> "Synced lyrics, ${s.lines.size} lines"
            else -> "Static lyrics (no line times found)"
        }
    }
    androidx.compose.material3.AlertDialog(
        onDismissRequest = close,
        title = { Text("Your lyrics") },
        text = {
            Column {
                Text("${t.title} \u00b7 ${t.artist}", color = MUTED, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Spacer(Modifier.height(10.dp))
                androidx.compose.material3.OutlinedTextField(
                    text, { text = it }, Modifier.fillMaxWidth().height(260.dp),
                    placeholder = { Text("Paste the lyrics here") },
                )
                Text(kind, color = MUTED, fontSize = 12.sp, modifier = Modifier.padding(top = 8.dp))
                Row {
                    TextButton(onFile) { Text("Load file") }
                    if (had) TextButton({ OwnLyrics.save(t, ""); close() }) { Text("Remove mine") }
                }
            }
        },
        confirmButton = { TextButton({ OwnLyrics.save(t, tidy); close() }, enabled = tidy.isNotEmpty()) { Text("Save") } },
        dismissButton = { TextButton(close) { Text("Cancel") } },
    )
}

@Composable
private fun Retry(text: String, onOwn: () -> Unit, onRetry: () -> Unit) {
    Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally) {
        Text(text, color = MUTED, fontSize = 15.sp, textAlign = TextAlign.Center, modifier = Modifier.padding(horizontal = 24.dp))
        TextButton(onRetry) { Text("Retry", color = TEXT) }
        TextButton(onOwn) { Text("Add your own", color = TEXT) }
    }
}

@Composable
private fun Center(text: String) {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Text(text, color = MUTED, fontSize = 15.sp, textAlign = TextAlign.Center, modifier = Modifier.padding(24.dp)) }
}
