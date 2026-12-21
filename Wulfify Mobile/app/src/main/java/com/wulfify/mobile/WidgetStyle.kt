package com.wulfify.mobile

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

// Colours and transparency of the home screen music widget (Settings > Widget). The defaults are the
// original widget look: blue background (#2582E6) at 13 %, the same blue for the play button, a deeper
// blue (#006FCF) for shuffle / repeat while on, the blue gradient progress bar, white buttons and text.
object WidgetStyle {
    const val DEFAULT_BG = 0x2582E6
    private const val DEFAULT_PLAY = 0x2582E6
    private const val DEFAULT_ACTIVE = 0x006FCF
    const val DEFAULT_OPACITY = 13
    const val PLAY_ALPHA = 0x55 // the play button's circle (unchanged from the original design)
    private const val OPAQUE = 0xFF000000.toInt()

    // Changes on every edit, so the settings page redraws.
    var version by mutableStateOf(0)
        private set

    private fun p() = Store.app.getSharedPreferences("widget_style", 0)

    private fun opt(key: String): Int? = p().let { if (it.contains(key)) it.getInt(key, 0) and 0xFFFFFF else null }

    // Colours as 0xRRGGBB (no alpha).
    fun bg(): Int = p().getInt("bg", DEFAULT_BG) and 0xFFFFFF
    fun opacity(): Int = p().getInt("opacity", DEFAULT_OPACITY).coerceIn(0, 100)
    fun accent(): Int? = opt("accent")
    fun buttons(): Int? = opt("buttons")
    fun text(): Int? = opt("text")
    fun border(): Int? = opt("border")

    // What the widget draws with (opaque colours and alpha values 0..255).
    fun bgColor(): Int = OPAQUE or bg()
    fun fillAlpha(): Int = Math.round(opacity() * 255f / 100f)
    // The outline is 1.67x as strong as the fill, as in the original design.
    fun borderAlpha(): Int = minOf(255, fillAlpha() * 5 / 3)
    fun borderColor(): Int = OPAQUE or (border() ?: bg())
    fun playColor(): Int = OPAQUE or (accent() ?: DEFAULT_PLAY)
    fun activeColor(): Int = OPAQUE or (accent() ?: DEFAULT_ACTIVE)
    fun buttonColor(): Int = OPAQUE or (buttons() ?: 0xFFFFFF)
    fun textMain(): Int = text()?.let { OPAQUE or it } ?: 0xFFFFFFFF.toInt()
    fun textSoft(): Int = text()?.let { (0xD9 shl 24) or it } ?: 0xD9E6F5FF.toInt()
    fun textFaint(): Int = text()?.let { (0xA6 shl 24) or it } ?: 0xA6D9E6F5.toInt()

    fun set(key: String, rgb: Int?) {
        val e = p().edit()
        if (rgb == null) e.remove(key) else e.putInt(key, rgb and 0xFFFFFF)
        e.apply()
        changed()
    }

    fun setOpacity(percent: Int) {
        p().edit().putInt("opacity", percent.coerceIn(0, 100)).apply()
        changed()
    }

    fun reset() {
        p().edit().clear().apply()
        changed()
    }

    // Sliders change colours many times a second: the widget is redrawn once they settle.
    private var redraw: kotlinx.coroutines.Job? = null

    private fun changed() {
        version++
        redraw?.cancel()
        redraw = Store.scope.launch {
            delay(250)
            PlayerWidget.refresh(Store.app, force = true)
        }
    }
}
