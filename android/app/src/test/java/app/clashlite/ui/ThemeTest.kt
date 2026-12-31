package app.clashlite.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.dp
import app.clashlite.pages.accentSwatches
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ThemeTest {
    @Test fun repeatedNodeFlagsReusePixelsAndEvictTheLeastRecentlyUsed() {
        val flags = RegionImages<Int>()
        var decodes = 0
        repeat(1200) { i ->
            val id = i % 6
            assertEquals(id, flags.get(id) { decodes++; id })
        }
        assertEquals(6, decodes)
        for (id in 6..15) flags.get(id) { id }
        assertEquals(0, flags.get(0) { error("lost a cached flag") })
        flags.get(16) { 16 }
        assertEquals(0, flags.get(0) { error("evicted the most recent flag") })
        assertEquals(100, flags.get(1) { 100 })
    }

    private val swatches = accentSwatches + listOf(
        0xff000000.toInt(), 0xffffffff.toInt(), 0xffff0000.toInt(), 0xfffcbed9.toInt(),
        0xff172131.toInt(), 0xff293950.toInt(), 0xffedf2f9.toInt(), 0xff777777.toInt()
    )

    private fun contrast(a: Color, b: Color): Float {
        val x = a.luminance() + .05f
        val y = b.luminance() + .05f
        return maxOf(x, y) / minOf(x, y)
    }

    @Test fun solidMarksSwitchesAndNavigationRemainVisibleOnEverySwatch() {
        for (dark in listOf(false, true)) for (accent in swatches) {
            val colors = liteColors(dark, accent)
            val key = "dark=$dark accent=" + accent.toUInt().toString(16)
            val nav = colors.navigationIndicator()
            if (accent in accentSwatches) assertEquals("tinted indicator $key", colors.primaryContainer, nav)
            val blackOrWhite = accent == Color.White.toArgb() || accent == Color.Black.toArgb()
            val minimum = if (blackOrWhite) 3f else 2f
            assertTrue("navigation $key", contrast(colors.navigationIcon(true), nav) >= minimum)
            assertTrue("label $key", contrast(colors.accentText(nav), nav) >= 4.5f)
            for (surface in listOf(colors.background, colors.surface, colors.primaryContainer,
                colors.surfaceContainerHigh, colors.menuSelection().second)) {
                assertTrue("glyph $key fill=$surface", contrast(colors.iconInk, surface) >= 3f)
            }
            for (mark in listOf(colors.iconOn(colors.primary), colors.switchThumb(true))) {
                assertTrue("solid $key", mark == Color.White || mark == Color.Black)
                assertTrue("solid $key", contrast(mark, colors.primary) >= 3f)
            }
            assertEquals(Color.White, colors.switchThumb(false))
            if (accent != 0) {
                assertEquals(accent, colors.primary.toArgb())
                for (tone in listOf(Tone.Primary, Tone.Secondary, Tone.Accent, Tone.Plain)) {
                    val (fill, ink) = colors.controlColors(tone, true)
                    assertTrue("$tone $key", contrast(ink, fill) >= 4.5f)
                }
            }
        }
    }

    @Test fun informationalAndSemanticTagsAreIndependentOfAccent() {
        for (dark in listOf(false, true)) {
            val default = liteColors(dark, 0)
            for (accent in swatches) {
                val scheme = liteColors(dark, accent)
                for (tone in listOf(TagTone.Muted, TagTone.Positive, TagTone.Pending)) {
                    assertEquals(default.tagColors(tone), scheme.tagColors(tone))
                }
                for (delay in listOf(-1, 0, 1, 99, 100, 180, 299, 300, 500, 501)) {
                    assertEquals(default.latencyColor(delay), scheme.latencyColor(delay))
                }
            }
        }
    }

    @Test fun performanceColorsStayDistinctReadableAndIndependentOfTheAccent() {
        val mib = 1024L * 1024
        for (dark in listOf(false, true)) {
            val base = liteColors(dark, 0)
            val bands = listOf(99, 100, 300, 501).map(base::latencyColor)
            assertEquals(4, bands.distinct().size)
            for (accent in swatches + 0) {
                val colors = liteColors(dark, accent)
                assertEquals(bands[3], colors.latencyColor(0))
                assertEquals(bands[0], colors.latencyColor(1))
                assertEquals(bands[1], colors.latencyColor(299))
                assertEquals(bands[2], colors.latencyColor(500))
                assertEquals(colors.onSurfaceVariant, colors.latencyColor(-1))
                for ((rate, index) in listOf(0L to 3, (mib - 1) to 3, mib to 2, (5*mib - 1) to 2,
                    5*mib to 1, (10*mib - 1) to 1, 10*mib to 0, Long.MAX_VALUE to 0)) {
                    assertEquals(bands[index], colors.bandwidthColor(rate))
                }
                for (ink in bands) for (fill in listOf(colors.surface, colors.surfaceContainer,
                    colors.primaryContainer, colors.surfaceContainerHigh, colors.background)) {
                    assertTrue("dark=$dark ink=$ink fill=$fill", contrast(ink, fill) >= 4.5f)
                }
            }
        }
    }

    @Test fun pinkAccentIsNeverDarkenedIntoErrorLikeText() {
        val pink = 0xffec4899.toInt()
        for (dark in listOf(false, true)) {
            val colors = liteColors(dark, pink)
            assertEquals(pink, colors.primary.toArgb())
            assertEquals(pink, colors.navigationIcon(true).toArgb())
            val inks = listOf(colors.onPrimaryContainer, colors.menuSelection().first,
                colors.tagColors(TagTone.Accent).first, colors.controlColors(Tone.Accent, true).second)
            for (ink in inks) {
                assertTrue("dark=$dark ink=#" + ink.toArgb().toUInt().toString(16),
                    ink == colors.primary || ink == colors.onSurface)
            }
        }
    }

    @Test fun onlyCurrentNavigationItemUsesTheSwatch() {
        for (dark in listOf(false, true)) {
            val neutral = liteColors(dark, 0).iconInk
            assertEquals(neutral.red, neutral.green, 0f)
            assertEquals(neutral.green, neutral.blue, 0f)
            for (accent in swatches) {
                val colors = liteColors(dark, accent)
                assertEquals(neutral, colors.iconInk)
                for (page in Page.entries) for (open in listOf(false, true)) {
                    val active = activePage(page, open)
                    assertEquals(if (open) Page.More else page, active)
                    for (item in Page.entries) {
                        val expected = if (item == active) colors.primary else neutral
                        assertEquals(expected, colors.navigationIcon(item == active))
                    }
                }
            }
        }
    }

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
            for (accent in swatches) {
                val scheme = liteColors(dark, accent)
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
        for (dark in listOf(false, true)) {
            for (accent in swatches) {
                val colors = liteColors(dark, accent)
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
