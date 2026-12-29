package app.clashlite.ui

import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ThemeTest {
    @Test fun preservesAccentAndKeepsLegibleForeground() {
        for (dark in listOf(false, true)) {
            for (choice in listOf(0xffec4899, 0xffffffff, 0xff00bcdf, 0xff000000, 0xff2f63d0)) {
                val colors = liteColors(dark, choice.toInt())
                assertEquals(choice.toInt(), colors.primary.toArgb())
                for ((bg, fg) in listOf(colors.primary to colors.onPrimary,
                    colors.primaryContainer to colors.onPrimaryContainer)) {
                    val a = bg.luminance() + .05f
                    val b = fg.luminance() + .05f
                    assertTrue(maxOf(a, b) / minOf(a, b) >= 4.5f)
                }
            }
        }
    }
}
