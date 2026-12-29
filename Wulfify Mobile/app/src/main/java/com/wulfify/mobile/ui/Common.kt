package com.wulfify.mobile.ui

import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.BiasAlignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.graphics.drawable.toBitmap
import coil.compose.AsyncImage
import com.wulfify.mobile.R
import com.wulfify.mobile.Store
import com.wulfify.mobile.Track
import java.io.File
import kotlinx.coroutines.launch

// Same palette as the desktop app. The changeable colours live in Theme.kt.
val BG = Color(8, 8, 10)
val PANEL = Color(12, 12, 14, 215)

// Inter, the same font as the desktop app. Bold text uses the SemiBold weight.
val Inter = androidx.compose.ui.text.font.FontFamily(
    androidx.compose.ui.text.font.Font(R.font.inter_regular, FontWeight.Normal),
    androidx.compose.ui.text.font.Font(R.font.inter_regular, FontWeight.Medium),
    androidx.compose.ui.text.font.Font(R.font.inter_semibold, FontWeight.SemiBold),
    androidx.compose.ui.text.font.Font(R.font.inter_semibold, FontWeight.Bold),
    androidx.compose.ui.text.font.Font(R.font.inter_semibold, FontWeight.ExtraBold),
)

private fun interTypography(): androidx.compose.material3.Typography {
    val b = androidx.compose.material3.Typography()
    fun f(s: androidx.compose.ui.text.TextStyle) = s.copy(fontFamily = Inter)
    return androidx.compose.material3.Typography(
        displayLarge = f(b.displayLarge), displayMedium = f(b.displayMedium), displaySmall = f(b.displaySmall),
        headlineLarge = f(b.headlineLarge), headlineMedium = f(b.headlineMedium), headlineSmall = f(b.headlineSmall),
        titleLarge = f(b.titleLarge), titleMedium = f(b.titleMedium), titleSmall = f(b.titleSmall),
        bodyLarge = f(b.bodyLarge), bodyMedium = f(b.bodyMedium), bodySmall = f(b.bodySmall),
        labelLarge = f(b.labelLarge), labelMedium = f(b.labelMedium), labelSmall = f(b.labelSmall),
    )
}

@Composable
fun WulfifyTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = darkColorScheme(
            primary = ACCENT, onPrimary = onColor(ACCENT), background = BG, onBackground = TEXT,
            surface = Color(20, 20, 24), onSurface = TEXT, surfaceVariant = CONTROLS,
            onSurfaceVariant = MUTED, secondary = ACCENT, onSecondary = onColor(ACCENT), outline = border(60),
        ),
        typography = interTypography(),
        // Menus and dialogs: the same rounder shapes as the desktop app.
        shapes = androidx.compose.material3.Shapes(
            extraSmall = RoundedCornerShape(10.dp), small = RoundedCornerShape(12.dp), medium = RoundedCornerShape(16.dp),
            large = RoundedCornerShape(20.dp), extraLarge = RoundedCornerShape(24.dp),
        ),
        content = content,
    )
}

// The frosted container used for cards and panels.
// A panel. With a picture background and Frost above 0 it also shows a blurred copy of the background
// behind it, lined up with the real one (the same idea as the desktop app). `frost = false` for panels
// that are not over the app background (the Now Playing screen has its own).
fun Modifier.glass(radius: Dp = 20.dp, frost: Boolean = true): Modifier = composed {
    val shape = RoundedCornerShape(radius)
    val bmp = if (frost) GlassBg.bitmap else null
    var pos by remember { mutableStateOf(Offset.Zero) }
    var m = this
    if (bmp != null) m = m.onGloballyPositioned { pos = it.positionInRoot() }
    m = m.clip(shape)
    if (bmp != null) {
        m = m.drawBehind {
            val root = GlassBg.rootSize
            if (root.width > 0 && root.height > 0) {
                // The whole frosted picture stretched over the screen, moved so the part behind this
                // panel lands in it (only that part shows, because of the clip).
                translate(-pos.x, -pos.y) {
                    drawImage(
                        bmp, dstSize = androidx.compose.ui.unit.IntSize(root.width, root.height),
                        filterQuality = androidx.compose.ui.graphics.FilterQuality.Low,
                    )
                }
            }
        }
    }
    m.background(GLASS_FILL).border(1.dp, GLASS_BORDER, shape)
}

// The frosted copy of the picture background, rebuilt when the picture, the Frost amount or the
// screen size changes.
object GlassBg {
    var bitmap by mutableStateOf<androidx.compose.ui.graphics.ImageBitmap?>(null)
    var rootSize by mutableStateOf(androidx.compose.ui.unit.IntSize.Zero)

    // Cover-crops the picture to the screen's shape at a small size (the more frost, the smaller), darkens
    // it like the background is darkened, then blurs it. Stretching it back over the panel does the rest.
    fun build(ctx: android.content.Context, path: String, frost: Int, screen: androidx.compose.ui.unit.IntSize): androidx.compose.ui.graphics.ImageBitmap? {
        val f = frost / 100f
        val w = (640f * Math.pow(0.1, f.toDouble()).toFloat()).toInt().coerceIn(32, 640)
        val h = (w * screen.height.toFloat() / screen.width.coerceAtLeast(1)).toInt().coerceAtLeast(1)
        val bounds = android.graphics.BitmapFactory.Options().apply { inJustDecodeBounds = true }
        val file = Style.existing(path)
        fun decode(o: android.graphics.BitmapFactory.Options) =
            if (file != null) android.graphics.BitmapFactory.decodeFile(file.absolutePath, o)
            else android.graphics.BitmapFactory.decodeResource(ctx.resources, R.drawable.bg, o)
        decode(bounds)
        if (bounds.outWidth <= 0) return null
        var sample = 1
        while (bounds.outWidth / (sample * 2) >= w * 2 && bounds.outHeight / (sample * 2) >= h * 2) sample *= 2
        val src = decode(android.graphics.BitmapFactory.Options().apply { inSampleSize = sample }) ?: return null
        // Cover crop (centre), the same as ContentScale.Crop on the real background.
        val scale = maxOf(w.toFloat() / src.width, h.toFloat() / src.height)
        val cw = w / scale; val ch = h / scale
        val cx = (src.width - cw) / 2f; val cy = (src.height - ch) / 2f
        val out = android.graphics.Bitmap.createBitmap(w, h, android.graphics.Bitmap.Config.ARGB_8888)
        val c = android.graphics.Canvas(out)
        c.drawBitmap(src, android.graphics.Rect(cx.toInt(), cy.toInt(), (cx + cw).toInt(), (cy + ch).toInt()),
            android.graphics.Rect(0, 0, w, h), android.graphics.Paint(android.graphics.Paint.FILTER_BITMAP_FLAG))
        src.recycle()
        val shade = android.graphics.Paint().apply {
            shader = android.graphics.LinearGradient(0f, 0f, 0f, h.toFloat(), 0x78000000, 0xAF000000.toInt(), android.graphics.Shader.TileMode.CLAMP)
        }
        c.drawRect(0f, 0f, w.toFloat(), h.toFloat(), shade)
        val px = IntArray(w * h)
        out.getPixels(px, 0, w, 0, 0, w, h)
        val r = kotlin.math.ceil((0.4f + 1.6f * f) * 1.2f).toInt().coerceAtLeast(1)
        repeat(2) { boxBlur(px, w, h, r) }
        out.setPixels(px, 0, w, 0, 0, w, h)
        return out.asImageBitmap()
    }

    // One horizontal and one vertical box blur pass of the given radius.
    private fun boxBlur(px: IntArray, w: Int, h: Int, r: Int) {
        val tmp = IntArray(px.size)
        fun pass(src: IntArray, dst: IntArray, len: Int, lines: Int, step: Int, lineStep: Int) {
            for (l in 0 until lines) {
                val base = l * lineStep
                for (i in 0 until len) {
                    var a = 0; var rr = 0; var g = 0; var b = 0; var n = 0
                    for (k in -r..r) {
                        val j = (i + k).coerceIn(0, len - 1)
                        val p = src[base + j * step]
                        a += p ushr 24; rr += (p shr 16) and 255; g += (p shr 8) and 255; b += p and 255; n++
                    }
                    dst[base + i * step] = ((a / n) shl 24) or ((rr / n) shl 16) or ((g / n) shl 8) or (b / n)
                }
            }
        }
        pass(px, tmp, w, h, 1, w)
        pass(tmp, px, h, w, w, 1)
    }
}

@Composable
fun AppBackground(content: @Composable () -> Unit) {
    val ctx = androidx.compose.ui.platform.LocalContext.current
    val th = Style.theme
    val usePicture = !th.flowBg && th.frost > 0
    androidx.compose.runtime.LaunchedEffect(usePicture, th.bgImage, th.frost, GlassBg.rootSize) {
        val size = GlassBg.rootSize
        GlassBg.bitmap = if (!usePicture || size.width <= 0) null
        else kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Default) {
            runCatching { GlassBg.build(ctx, th.bgImage, th.frost, size) }.getOrNull()
        }
    }
    Box(Modifier.fillMaxSize().background(BG).onSizeChanged { GlassBg.rootSize = it }) {
        if (Style.theme.flowBg) FlowBackground(Modifier.fillMaxSize())
        else {
            val own = Style.existing(Style.theme.bgImage)
            if (own != null) AsyncImage(own, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            else Image(painterResource(R.drawable.bg), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(Color(0, 0, 0, 120), Color(0, 0, 0, 175)))))
        }
        content()
    }
}

val bannerRes = listOf(R.drawable.banner_0, R.drawable.banner_1, R.drawable.banner_2, R.drawable.banner_3)

// Banner picture that keeps its proportions and crops instead of squashing.
@Composable
fun Banner(variant: Int, modifier: Modifier = Modifier, own: File? = null) {
    val m = modifier.clip(RoundedCornerShape(20.dp)).border(1.5.dp, GLASS_BORDER, RoundedCornerShape(20.dp))
    if (own != null) {
        AsyncImage(own, null, m, contentScale = ContentScale.Crop, alignment = BiasAlignment(0f, 0.4f))
        return
    }
    Image(
        painterResource(bannerRes[variant.mod(4)]), null, m,
        contentScale = ContentScale.Crop, alignment = BiasAlignment(0f, -0.4f),
    )
}

// Picks a PNG, JPEG or WebP picture, copies it into the app and hands back its path (null if unusable).
@Composable
fun rememberImagePicker(name: () -> String, onDone: (String?) -> Unit): () -> Unit {
    val ctx = androidx.compose.ui.platform.LocalContext.current
    val scope = androidx.compose.runtime.rememberCoroutineScope()
    val launcher = androidx.activity.compose.rememberLauncherForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.OpenDocument(),
    ) { uri ->
        if (uri != null) scope.launch {
            val path = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) { Style.importImage(ctx, uri, name()) }
            if (path == null) android.widget.Toast.makeText(ctx, "That file is not a PNG, JPEG or WebP picture.", android.widget.Toast.LENGTH_SHORT).show()
            onDone(path)
        }
    }
    return { launcher.launch(arrayOf("image/png", "image/jpeg", "image/webp")) }
}

@Composable
fun Cover(model: Any?, modifier: Modifier = Modifier, shape: Shape = RoundedCornerShape(8.dp), glyph: ImageVector = Icons.Rounded.MusicNote) {
    Box(modifier.clip(shape).background(ART_BG), contentAlignment = Alignment.Center) {
        if (model != null) AsyncImage(model, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        else Icon(glyph, null, tint = TEXT, modifier = Modifier.fillMaxSize(0.5f))
    }
}

@Composable
fun TrackCover(t: Track?, modifier: Modifier = Modifier, shape: Shape = RoundedCornerShape(8.dp), size: Int = 400) {
    Cover(com.wulfify.mobile.Media.cover(t, size), modifier, shape)
}

// How long a song change animates (the same on the desktop app).
const val SONG_ANIM_MS = 300

// A picture that changes smoothly: the old one stays until the new one has loaded, then they cross-fade.
// (A plain image shows an empty square for a moment while the next song's cover loads.)
@Composable
fun SmoothImage(model: Any?, modifier: Modifier = Modifier, px: Int = 600, contentScale: ContentScale = ContentScale.Crop, empty: @Composable () -> Unit = {}) {
    val ctx = androidx.compose.ui.platform.LocalContext.current
    var shown by remember { mutableStateOf<androidx.compose.ui.graphics.painter.Painter?>(null) }
    var shownFor by remember { mutableStateOf<Any?>(null) }
    androidx.compose.runtime.LaunchedEffect(model) {
        if (model == null) { shown = null; shownFor = null; return@LaunchedEffect }
        if (model == shownFor) return@LaunchedEffect
        val r = coil.Coil.imageLoader(ctx).execute(
            coil.request.ImageRequest.Builder(ctx).data(model).size(px).allowHardware(false).build(),
        )
        val d = (r as? coil.request.SuccessResult)?.drawable
        shown = d?.let { androidx.compose.ui.graphics.painter.BitmapPainter(it.toBitmap().asImageBitmap()) }
        shownFor = model
    }
    androidx.compose.animation.Crossfade(shown, modifier, androidx.compose.animation.core.tween(SONG_ANIM_MS), label = "cover") { p ->
        if (p != null) Image(p, null, Modifier.fillMaxSize(), contentScale = contentScale)
        else if (model == null) Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { empty() }
    }
}

// Text that belongs to a song (title, artist): on a song change the old text slides up a little and
// fades out while the new text rises in. Same length as the cover change.
@Composable
fun <T> SongChange(song: T, modifier: Modifier = Modifier, content: @Composable (T) -> Unit) {
    androidx.compose.animation.AnimatedContent(
        song, modifier,
        transitionSpec = {
            val spec = androidx.compose.animation.core.tween<androidx.compose.ui.unit.IntOffset>(SONG_ANIM_MS)
            val fade = androidx.compose.animation.core.tween<Float>(SONG_ANIM_MS)
            (androidx.compose.animation.fadeIn(fade) + androidx.compose.animation.slideInVertically(spec) { it / 3 }) togetherWith
                (androidx.compose.animation.fadeOut(fade) + androidx.compose.animation.slideOutVertically(spec) { -it / 3 })
        },
        contentKey = { (it as? Track)?.key ?: it },
        label = "song",
    ) { s -> content(s) }
}

// The current song's cover with a smooth change to the next one.
@Composable
fun SmoothCover(t: Track?, modifier: Modifier = Modifier, shape: Shape = RoundedCornerShape(8.dp), size: Int = 400) {
    Box(modifier.clip(shape).background(ART_BG)) {
        SmoothImage(com.wulfify.mobile.Media.cover(t, size), Modifier.fillMaxSize(), size) {
            Icon(Icons.Rounded.MusicNote, null, tint = TEXT, modifier = Modifier.fillMaxSize(0.5f))
        }
    }
}

fun artistModel(key: String, fallback: Track?): Any? {
    val p = Store.artistImages[key]
    if (p != null && File(p).exists()) return File(p)
    return com.wulfify.mobile.Media.cover(fallback, 500)
}

@Composable
fun Heart(filled: Boolean, size: Dp = 26.dp, modifier: Modifier = Modifier) {
    Image(painterResource(if (filled) R.drawable.heart_fill else R.drawable.heart_line), null, modifier.size(size))
}

@Composable
fun Title(text: String, size: Int = 28, modifier: Modifier = Modifier) {
    Text(text, modifier, color = TEXT, fontSize = size.sp, fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
}

@Composable
fun Muted(text: String, size: Int = 12, modifier: Modifier = Modifier, maxLines: Int = 1) {
    // Longer notes get lines that belong together (the default spacing is made for 16 sp text).
    val line = if (maxLines > 1) (size * 1.35f).sp else androidx.compose.ui.unit.TextUnit.Unspecified
    Text(text, modifier, color = MUTED, fontSize = size.sp, lineHeight = line, maxLines = maxLines, overflow = TextOverflow.Ellipsis)
}

@Composable
fun Pill(text: String, icon: ImageVector? = null, primary: Boolean = false, active: Boolean = false, small: Boolean = false, onClick: () -> Unit) {
    val bg = if (primary) ACCENT else if (active) CONTROLS_LIGHT else CONTROLS
    val fg = if (primary) onColor(ACCENT) else TEXT
    // small: sort chips, filters and tabs. The line height is set because the default one (24 sp) is about
    // twice the height of this text, which made every pill much taller than its padding says.
    Row(
        Modifier.clip(RoundedCornerShape(50)).background(bg).clickable(onClick = onClick)
            .padding(horizontal = if (small) 10.dp else 12.dp, vertical = if (small) 5.dp else 7.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(if (small) 4.dp else 6.dp),
    ) {
        if (icon != null) Icon(icon, null, tint = fg, modifier = Modifier.size(if (small) 13.dp else 16.dp))
        Text(text, color = fg, fontSize = if (small) 12.sp else 13.sp, lineHeight = if (small) 15.sp else 17.sp, maxLines = 1)
    }
}

@Composable
fun RoundBtn(icon: ImageVector, size: Dp = 52.dp, primary: Boolean = true, onClick: () -> Unit) {
    Box(
        Modifier.size(size).clip(CircleShape).background(if (primary) ACCENT else CONTROLS).clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) { Icon(icon, null, tint = if (primary) onColor(ACCENT) else TEXT, modifier = Modifier.size(size * 0.55f)) }
}

@Composable
fun Section(text: String) {
    Text(text, Modifier.padding(horizontal = 16.dp, vertical = 10.dp), color = MUTED, fontSize = 12.sp, fontWeight = FontWeight.Bold)
}

fun fmtTime(secs: Double): String {
    val s = secs.coerceAtLeast(0.0).toInt()
    return "%d:%02d".format(s / 60, s % 60)
}

fun fmtBytes(b: Long): String = when {
    b >= 1_000_000_000L -> "%.1f GB".format(b / 1_000_000_000.0)
    b >= 1_000_000L -> "%.0f MB".format(b / 1_000_000.0)
    else -> "%.0f KB".format(b / 1_000.0)
}

fun fmtTotal(secs: Double): String {
    val m = (secs / 60).toInt()
    return if (m >= 60) "${m / 60} hr ${m % 60} min" else "$m min"
}

// Seek bar with the same look as the desktop one: thin rail with a light gradient fill and a knob while dragging.
@Composable
fun SeekBar(frac: Float, onSeek: (Float) -> Unit, modifier: Modifier = Modifier, onPreview: (Float?) -> Unit = {}) {
    var width by remember { mutableStateOf(1f) }
    var drag by remember { mutableStateOf<Float?>(null) }
    val shown = (drag ?: frac).coerceIn(0f, 1f)
    val fromC = DIMMED; val toC = HIGHLIGHT; val knob = TEXT
    Box(
        modifier.height(28.dp).fillMaxWidth().onSizeChanged { width = it.width.toFloat().coerceAtLeast(1f) }
            .pointerInput(Unit) {
                detectTapGestures { o -> onSeek((o.x / width).coerceIn(0f, 1f)) }
            }
            .pointerInput(Unit) {
                detectDragGestures(
                    onDragStart = { o -> drag = (o.x / width).coerceIn(0f, 1f); onPreview(drag) },
                    onDragEnd = { drag?.let { onSeek(it) }; drag = null; onPreview(null) },
                    onDragCancel = { drag = null; onPreview(null) },
                ) { change, _ ->
                    change.consume()
                    drag = (change.position.x / width).coerceIn(0f, 1f)
                    onPreview(drag)
                }
            },
        contentAlignment = Alignment.CenterStart,
    ) {
        androidx.compose.foundation.Canvas(Modifier.fillMaxWidth().height(28.dp)) {
            val h = 5.dp.toPx()
            val y = (size.height - h) / 2
            drawRoundRect(Color(255, 255, 255, 34), Offset(0f, y), Size(size.width, h), CornerRadius(h / 2))
            val w = size.width * shown
            if (w > 0f) drawRoundRect(
                Brush.horizontalGradient(listOf(fromC, toC)),
                Offset(0f, y), Size(w, h), CornerRadius(h / 2),
            )
            if (drag != null) drawCircle(knob, 8.dp.toPx(), Offset(w, size.height / 2))
        }
    }
}

// Flowing background: soft blobs of the two Style colours drifting over a dark base, redrawn about 30 times
// a second while on screen (the same idea as the desktop app's flowing glass).
@Composable
fun FlowBackground(modifier: Modifier = Modifier) {
    var time by remember { mutableStateOf(0f) }
    androidx.compose.runtime.LaunchedEffect(Unit) {
        // Follows the screen's frames (so it stops by itself while the app is in the background or the
        // screen is off) but only moves on about 30 times a second.
        var start = -1L
        while (true) {
            kotlinx.coroutines.delay(30)
            androidx.compose.runtime.withFrameNanos { now ->
                if (start < 0) start = now
                time = (now - start) / 1e9f
            }
        }
    }
    val c1 = Style.theme.flow1.color()
    val c2 = Style.theme.flow2.color()
    val base = androidx.compose.ui.graphics.lerp(c1, c2, 0.5f).let { Color(it.red * 0.08f + 0.01f, it.green * 0.08f + 0.01f, it.blue * 0.08f + 0.03f) }
    androidx.compose.foundation.Canvas(modifier.background(base)) {
        val w = size.width; val h = size.height
        val r = maxOf(w, h) * 0.55f
        val blobs = listOf(
            Triple(0.11f, 0.0f, c1), Triple(0.07f, 1.7f, c2), Triple(0.09f, 3.1f, c1),
            Triple(0.05f, 4.4f, c2), Triple(0.13f, 5.6f, androidx.compose.ui.graphics.lerp(c1, c2, 0.5f)),
        )
        blobs.forEachIndexed { i, (sp, ph, col) ->
            val t = time * sp + ph
            val x = w * (0.5f + 0.42f * kotlin.math.sin(t * 1.3f + i) * kotlin.math.cos(t * 0.7f))
            val y = h * (0.5f + 0.42f * kotlin.math.cos(t * 1.1f + i * 0.6f))
            val rr = r * (0.75f + 0.25f * kotlin.math.sin(t * 2.1f + i))
            drawCircle(
                Brush.radialGradient(listOf(col.copy(alpha = 0.55f), col.copy(alpha = 0.18f), Color.Transparent), Offset(x, y), rr),
                rr, Offset(x, y),
            )
        }
        drawRect(Color(0, 0, 0, 70))
    }
}
