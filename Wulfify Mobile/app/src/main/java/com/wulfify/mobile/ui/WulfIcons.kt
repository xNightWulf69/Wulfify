package com.wulfify.mobile.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathBuilder
import androidx.compose.ui.graphics.vector.path
import androidx.compose.ui.unit.dp

// The same lyrics, queue and download icons as Wulfify for Windows (drawn from the PC app's shapes,
// with the same coordinates around the centre). Tinted by Icon() like any other icon.
object WulfIcons {
    private fun line(name: String, box: Float, sw: Float, filled: (PathBuilder.() -> Unit)? = null, block: PathBuilder.() -> Unit): ImageVector {
        val b = ImageVector.Builder(name, 24.dp, 24.dp, box, box)
        b.path(stroke = SolidColor(Color.Black), strokeLineWidth = sw, strokeLineCap = StrokeCap.Round,
            strokeLineJoin = StrokeJoin.Round, fill = null, pathBuilder = block)
        if (filled != null) b.path(fill = SolidColor(Color.Black), pathBuilder = filled)
        return b.build()
    }

    // PC: three lines, the middle one shorter (centre 12, box 24).
    val Lyrics: ImageVector by lazy {
        line("Lyrics", 24f, 1.8f) {
            moveTo(3f, 6f); lineTo(21f, 6f)
            moveTo(3f, 12f); lineTo(16f, 12f)
            moveTo(3f, 18f); lineTo(21f, 18f)
        }
    }

    // PC: three lines with a play triangle on the right.
    val Queue: ImageVector by lazy {
        line("Queue", 24f, 1.8f, filled = {
            moveTo(17f, 7f); lineTo(17f, 17f); lineTo(23f, 12f); close()
        }) {
            moveTo(3f, 6f); lineTo(15f, 6f)
            moveTo(3f, 12f); lineTo(15f, 12f)
            moveTo(3f, 18f); lineTo(15f, 18f)
        }
    }

    // PC: an arrow down onto a line (centre 10, box 20).
    val Download: ImageVector by lazy {
        line("Download", 20f, 1.6f) {
            moveTo(10f, 3f); lineTo(10f, 13f)
            moveTo(6f, 9f); lineTo(10f, 13f); lineTo(14f, 9f)
            moveTo(4f, 17f); lineTo(16f, 17f)
        }
    }

    // PC: a circle with a tick.
    val Downloaded: ImageVector by lazy {
        line("Downloaded", 20f, 1.6f) {
            moveTo(18f, 10f)
            arcTo(8f, 8f, 0f, true, true, 2f, 10f)
            arcTo(8f, 8f, 0f, true, true, 18f, 10f)
            close()
            moveTo(6f, 10f); lineTo(9f, 13f); lineTo(14f, 6.5f)
        }
    }
}
