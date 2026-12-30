package app.clashlite.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ThemeTest {
    @Test fun longGroupsKeepTheNeighbourVisibleWithoutUnboundedWidths() {
        assertEquals(48.dp to 272.dp, groupCellBounds(290.dp))
        assertEquals(22.dp to 22.dp, groupCellBounds(40.dp))
        assertEquals(1.dp to 1.dp, groupCellBounds(0.dp))
        for (width in 18..720) {
            val (minimum, maximum) = groupCellBounds(width.dp)
            assertTrue(minimum > 0.dp && minimum <= maximum && maximum < width.dp)
        }
    }

    @Test fun groupsUseTheirOwnLabelWidthAndScrollToTheRightCell() {
        val sizes = listOf(24, 52, 107, 310).map { segmentWidth(it.dp, false, 290.dp) }
        assertEquals(listOf(48.dp, 70.dp, 125.dp, 290.dp), sizes)
        assertEquals(0.dp, sizes.segmentStart(0))
        assertEquals(118.dp, sizes.segmentStart(2))
        assertEquals(243.dp, sizes.segmentStart(3))
        assertEquals(90.dp, segmentWidth(52.dp, true, 290.dp))
    }

    @Test fun groupsFillTheTrackOnlyWhenTheirLabelsFit() {
        assertTrue(groupWidths(emptyList(), 300.dp).isEmpty())
        assertEquals(listOf(110.dp, 110.dp, 110.dp), groupWidths(listOf(80.dp, 81.dp, 99.dp), 330.dp))
        assertEquals(listOf(70.dp, 80.dp, 150.dp), groupWidths(listOf(60.dp, 70.dp, 140.dp), 300.dp))
        val scroll = listOf(99.dp, 95.dp, 120.dp)
        assertEquals(scroll, groupWidths(scroll, 290.dp))
        assertEquals(scroll, groupWidths(scroll, 0.dp))
    }

    @Test fun selectsAndStatusTagsStayReadableInBothThemes() {
        for (dark in listOf(false, true)) {
            for (accent in listOf(0L, 0xff000000, 0xffffffff, 0xffec4899, 0xff00bcdf)) {
                val scheme = liteColors(dark, accent.toInt())
                assertEquals(scheme.fieldFill(true), scheme.canvasChoice(false))
                assertEquals(scheme.primaryContainer, scheme.canvasChoice(true))
                val normal = scheme.selectColors(true, false)
                val active = scheme.selectColors(true, true)
                val disabled = scheme.selectColors(false, false)
                for (canvas in listOf(true, false)) {
                    val field = scheme.fieldFill(canvas)
                    val selection = scheme.selectColors(true, false, canvas)
                    assertEquals(if (canvas) scheme.surface else scheme.surfaceContainerLow, field)
                    assertEquals(field, selection.second)
                    assertEquals(scheme.onSurface, selection.first)
                    assertTrue(field != scheme.selectColors(true, true, canvas).second)
                    assertEquals(field, scheme.selectColors(false, true, canvas).second)
                }
                assertEquals(disabled, scheme.selectColors(false, true))
                assertEquals(scheme.surfaceContainerLow, disabled.second)
                val pairs = TagTone.entries.map { scheme.tagColors(it) } + listOf(normal, active, disabled)
                for ((ink, fill) in pairs) {
                    val a = ink.luminance() + .05f
                    val b = fill.luminance() + .05f
                    assertTrue("dark=$dark accent=$accent ink=$ink fill=$fill", maxOf(a, b) / minOf(a, b) >= 4.5f)
                }
            }
        }
    }

    @Test fun popupSurfaceAndSelectionStayDistinctFromCardsAndCanvas() {
        fun contrast(a: Color, b: Color): Float {
            val x = a.luminance() + .05f
            val y = b.luminance() + .05f
            return maxOf(x, y) / minOf(x, y)
        }
        for (dark in listOf(false, true)) {
            for (accent in listOf(0L, 0xff000000, 0xffffffff, 0xffec4899, 0xff00bcdf, 0xff293950, 0xffedf2f9)) {
                val colors = liteColors(dark, accent.toInt())
                val popup = colors.surfaceContainerHigh
                val (ink, fill) = colors.menuSelection()
                val kind = "dark=$dark accent=$accent"
                assertEquals(1f, popup.alpha, 0f)
                assertTrue("popup vs card $kind", contrast(popup, colors.surface) >= if (dark) 1.3f else 1.1f)
                assertTrue("popup vs page $kind", contrast(popup, colors.background) >= 1.04f)
                assertTrue("popup text $kind", contrast(popup, colors.onSurface) >= 4.5f)
                assertTrue("popup caption $kind", contrast(popup, colors.onSurfaceVariant) >= 4.5f)
                assertEquals(colors.onSurface, colors.menuActionInk(false))
                assertTrue("popup delete $kind", contrast(popup, colors.menuActionInk(true)) >= 4.5f)
                assertTrue("selected fill $kind", contrast(popup, fill) >= 1.12f)
                assertTrue("selected text $kind", contrast(ink, fill) >= 4.5f)
            }
        }
    }

    @Test fun porcelainLightAndOriginalNightUseIndependentDefaults() {
        val light = liteColors(false, 0)
        val dark = liteColors(true, 0)
        assertEquals(0xfff5f7fa.toInt(), light.background.toArgb())
        assertEquals(0xffffffff.toInt(), light.surface.toArgb())
        assertEquals(0xff1689fa.toInt(), light.primary.toArgb())
        assertEquals(0xff1269c7.toInt(), light.onPrimaryContainer.toArgb())
        assertEquals(0xff0c121e.toInt(), dark.background.toArgb())
        assertEquals(0xff172131.toInt(), dark.surface.toArgb())
        assertEquals(0xff7aa6ff.toInt(), dark.primary.toArgb())
    }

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
