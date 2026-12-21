package com.wulfify.mobile.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

// Colours chosen in Settings > Style, the same set as the desktop app.
// Each colour is [red, green, blue] or [red, green, blue, see-through amount], 0..255.
data class Theme(
    val text: List<Int> = listOf(255, 255, 255),
    val muted: List<Int> = listOf(190, 190, 195),
    val dimmed: List<Int> = listOf(150, 150, 156),
    val accent: List<Int> = listOf(225, 225, 230),
    val highlight: List<Int> = listOf(245, 245, 247),
    val controls: List<Int> = listOf(58, 58, 64),
    val container: List<Int> = listOf(2, 8, 26),
    val containerAlpha: Int = 150,
    val flow1: List<Int> = listOf(36, 176, 250),
    val flow2: List<Int> = listOf(150, 70, 230),
    val border: List<Int> = listOf(255, 255, 255),
    val buttons: List<Int> = listOf(255, 255, 255),
    val rowSelected: List<Int> = listOf(220, 220, 225, 52),
    // How blurred a picture background looks through the panels: 0 clear (as before) .. 100 heavily frosted
    val frost: Int = 0,
    val flowBg: Boolean = false,
    // Own pictures (copies in the app's files/images folder); empty = the built-in ones
    val bgImage: String = "",
    val banners: Map<String, String> = emptyMap(),
)

object Style {
    var theme by mutableStateOf(Theme())
        private set
    private var file: File? = null

    fun init(dir: File) {
        file = File(dir, "style.json")
        runCatching { theme = fromJson(JSONObject(file!!.readText())) }
    }

    fun update(f: (Theme) -> Theme) {
        theme = f(theme)
        val t = theme
        val target = file ?: return
        Thread { runCatching { target.writeText(toJson(t).toString()) } }.start()
    }

    // Back to the default colours; own pictures are kept (they have their own Default buttons).
    fun reset() = update { Theme(bgImage = it.bgImage, banners = it.banners) }

    private fun imagesDir(ctx: android.content.Context) = File(ctx.filesDir, "images").apply { mkdirs() }

    private fun forgetFiles(ctx: android.content.Context, name: String) {
        imagesDir(ctx).listFiles()?.forEach { if (it.name.startsWith(name + "_")) it.delete() }
    }

    // Copies a picked picture into the app (so it keeps working if the original goes) and returns its path,
    // or null when it is not a PNG, JPEG or WebP picture. Runs off the main thread.
    fun importImage(ctx: android.content.Context, uri: android.net.Uri, name: String): String? {
        return runCatching {
            val bytes = ctx.contentResolver.openInputStream(uri)?.use { it.readBytes() } ?: return null
            val o = android.graphics.BitmapFactory.Options().apply { inJustDecodeBounds = true }
            android.graphics.BitmapFactory.decodeByteArray(bytes, 0, bytes.size, o)
            val ext = when (o.outMimeType) {
                "image/png" -> "png"; "image/jpeg" -> "jpg"; "image/webp" -> "webp"; else -> return null
            }
            if (o.outWidth <= 0 || o.outHeight <= 0) return null
            forgetFiles(ctx, name)
            val f = File(imagesDir(ctx), "${name}_${System.currentTimeMillis()}.$ext")
            f.writeBytes(bytes)
            f.absolutePath
        }.getOrNull()
    }

    fun setBackground(path: String?) = update { it.copy(bgImage = path ?: "") }

    fun clearBackground(ctx: android.content.Context) {
        forgetFiles(ctx, "background")
        setBackground(null)
    }

    fun setBanner(key: String, path: String?) = update { t ->
        t.copy(banners = if (path == null) t.banners - key else t.banners + (key to path))
    }

    fun clearBanner(ctx: android.content.Context, key: String) {
        forgetFiles(ctx, bannerName(key))
        setBanner(key, null)
    }

    fun bannerName(key: String): String = "banner_" + key.lowercase().map { if (it.isLetterOrDigit() && it.code < 128) it else '_' }.joinToString("").take(40)

    // Path of an own picture that still exists, else null.
    fun existing(path: String?): File? = path?.takeIf { it.isNotEmpty() }?.let { File(it) }?.takeIf { it.exists() }

    private fun toJson(t: Theme) = JSONObject().apply {
        fun arr(l: List<Int>) = JSONArray().apply { l.forEach { put(it) } }
        put("text", arr(t.text)); put("muted", arr(t.muted)); put("dimmed", arr(t.dimmed))
        put("accent", arr(t.accent)); put("highlight", arr(t.highlight)); put("controls", arr(t.controls))
        put("container", arr(t.container)); put("containerAlpha", t.containerAlpha)
        put("flow1", arr(t.flow1)); put("flow2", arr(t.flow2)); put("border", arr(t.border))
        put("buttons", arr(t.buttons)); put("rowSelected", arr(t.rowSelected)); put("flowBg", t.flowBg)
        put("frost", t.frost)
        put("bgImage", t.bgImage)
        put("banners", JSONObject().apply { t.banners.forEach { (k, v) -> put(k, v) } })
    }

    private fun fromJson(o: JSONObject): Theme {
        val d = Theme()
        fun arr(k: String, def: List<Int>): List<Int> {
            val a = o.optJSONArray(k) ?: return def
            if (a.length() != def.size) return def
            return (0 until a.length()).map { a.optInt(it).coerceIn(0, 255) }
        }
        return Theme(
            text = arr("text", d.text), muted = arr("muted", d.muted), dimmed = arr("dimmed", d.dimmed),
            accent = arr("accent", d.accent), highlight = arr("highlight", d.highlight), controls = arr("controls", d.controls),
            container = arr("container", d.container), containerAlpha = o.optInt("containerAlpha", d.containerAlpha).coerceIn(0, 255),
            flow1 = arr("flow1", d.flow1), flow2 = arr("flow2", d.flow2), border = arr("border", d.border),
            buttons = arr("buttons", d.buttons), rowSelected = arr("rowSelected", d.rowSelected),
            flowBg = o.optBoolean("flowBg", d.flowBg),
            frost = o.optInt("frost", d.frost).coerceIn(0, 100),
            bgImage = o.optString("bgImage", ""),
            banners = o.optJSONObject("banners")?.let { b -> b.keys().asSequence().associateWith { b.optString(it) } } ?: emptyMap(),
        )
    }
}

fun List<Int>.color(alpha: Int? = null): Color =
    Color(this[0], this[1], this[2], alpha ?: getOrElse(3) { 255 })

private fun lighter(c: List<Int>, add: Int) = Color((c[0] + add).coerceAtMost(255), (c[1] + add).coerceAtMost(255), (c[2] + add).coerceAtMost(255))

// Read inside composition, so changing a colour redraws the screen straight away.
val TEXT: Color get() = Style.theme.text.color()
val TEXT_SOFT: Color get() = androidx.compose.ui.graphics.lerp(TEXT, MUTED, 0.45f)
val MUTED: Color get() = Style.theme.muted.color()
val DIMMED: Color get() = Style.theme.dimmed.color()
val ACCENT: Color get() = Style.theme.accent.color()
val HIGHLIGHT: Color get() = Style.theme.highlight.color()
val CONTROLS: Color get() = Style.theme.controls.color()
val CONTROLS_LIGHT: Color get() = lighter(Style.theme.controls, 16)
val BUTTONS: Color get() = Style.theme.buttons.color()
val ROW_SELECTED: Color get() = Style.theme.rowSelected.color()
val ROW_CURRENT: Color get() = Style.theme.rowSelected.let { it.color((it[3] * 0.42f).toInt()) }
fun border(alpha: Int): Color = Style.theme.border.color(alpha)
val GLASS_BORDER: Color get() = border(38)
val GLASS_FILL: Color get() = Style.theme.container.color(Style.theme.containerAlpha)
val ART_BG: Color get() = CONTROLS

// Symbol colour that stays readable on top of the given button colour.
fun onColor(c: Color): Color = if (c.red * 0.3f + c.green * 0.6f + c.blue * 0.1f > 0.55f) Color.Black else Color.White
