package app.clashlite.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.dp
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

    private fun contrast(a: Color, b: Color): Float {
        val x = a.luminance() + .05f
        val y = b.luminance() + .05f
        return maxOf(x, y) / minOf(x, y)
    }

    @Test fun solidMarksSwitchesAndNavigationRemainVisibleInBothThemes() {
        for (dark in listOf(false, true)) {
            val colors = liteColors(dark)
            val key = "dark=$dark"
            val nav = colors.navigationIndicator()
            assertTrue("navigation $key", contrast(colors.navigationIcon(true), nav) >= 2f)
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
        }
    }

    @Test fun floatingNavigationSeparatesFromTheCardAndThePageInBothThemes() {
        for (dark in listOf(false, true)) {
            val colors = liteColors(dark)
            val active = colors.navigationIndicator()
            for (blurred in listOf(false, true)) {
                val plate = colors.navigationSurface(blurred)
                if (!blurred) assertEquals(1f, plate.alpha, 0f)
                for (behind in listOf(colors.surface, colors.background)) {
                    val result = plate.compositeOver(behind)
                    if (dark) {
                        assertTrue(contrast(result, colors.surface) >= 1.15f)
                        assertTrue(contrast(result, colors.background) >= 1.10f)
                    } else {
                        // 卡片和悬浮底片均近白，投影负责区分明度相近的页面背景。
                        assertTrue(contrast(result, Color.White) in 1.04f..1.08f)
                        assertTrue(result.red >= .96f && result.green >= .96f && result.blue >= .96f)
                        assertTrue(maxOf(result.red, result.green, result.blue) -
                            minOf(result.red, result.green, result.blue) <= .01f)
                    }
                    assertTrue("selection $dark $blurred", contrast(result, active) >= 1.045f)
                    assertTrue("label $dark $blurred", contrast(colors.iconInk, result) >= 4.5f)
                }
            }
        }
    }

    @Test fun semanticTagsAndLatencyDoNotUseThePrimaryButtonFill() {
        for (dark in listOf(false, true)) {
            val standard = liteColors(dark)
            for (fill in listOf(Color.Magenta, Color.White, Color.Black)) {
                val scheme = standard.copy(primary = fill)
                for (tone in listOf(TagTone.Muted, TagTone.Positive, TagTone.Pending)) {
                    assertEquals(standard.tagColors(tone), scheme.tagColors(tone))
                }
                for (delay in listOf(-1, 0, 1, 99, 100, 180, 299, 300, 500, 501)) {
                    assertEquals(standard.latencyColor(delay), scheme.latencyColor(delay))
                }
            }
        }
    }

    @Test fun performanceColorsStayDistinctAndReadable() {
        val mib = 1024L * 1024
        for (dark in listOf(false, true)) {
            val colors = liteColors(dark)
            val bands = listOf(99, 100, 300, 501).map(colors::latencyColor)
            assertEquals(4, bands.distinct().size)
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

    @Test fun theTwoStylesAlwaysReturnTheirOwnBlueAfterSwitching() {
        for (dark in listOf(false, true)) {
            val expected = if (dark) Color(0xff7aa6ff) else Color(0xff1689fa)
            repeat(2) {
                assertEquals(expected, liteColors(dark).primary)
                assertEquals(glassColors(dark).accentVibrant, glassColors(dark).materialColors().primary)
                assertEquals(expected, liteColors(dark).navigationIcon(true))
            }
        }
    }

    @Test fun onlyCurrentNavigationItemUsesTheBrandColor() {
        for (dark in listOf(false, true)) {
            val colors = liteColors(dark)
            val neutral = colors.iconInk
            assertEquals(neutral.red, neutral.green, 0f)
            assertEquals(neutral.green, neutral.blue, 0f)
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
            val scheme = liteColors(dark)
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
                assertTrue("dark=$dark ink=$ink fill=$fill", maxOf(a, b) / minOf(a, b) >= 4.5f)
            }
        }
    }

    @Test fun popupSurfaceAndSelectionStayDistinctFromCardsAndCanvas() {
        for (dark in listOf(false, true)) {
            val colors = liteColors(dark)
            val popup = colors.surfaceContainerHigh
            val (ink, fill) = colors.menuSelection()
            val kind = "dark=$dark"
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

    @Test fun porcelainLightAndOriginalNightUseIndependentDefaults() {
        val light = liteColors(false)
        val dark = liteColors(true)
        assertEquals(0xfff5f7fa.toInt(), light.background.toArgb())
        assertEquals(0xffffffff.toInt(), light.surface.toArgb())
        assertEquals(0xff1689fa.toInt(), light.primary.toArgb())
        assertEquals(0xff1269c7.toInt(), light.onPrimaryContainer.toArgb())
        assertEquals(0xff0c121e.toInt(), dark.background.toArgb())
        assertEquals(0xff172131.toInt(), dark.surface.toArgb())
        assertEquals(0xff7aa6ff.toInt(), dark.primary.toArgb())
    }

    @Test fun primaryLabelsUseTheSystemPaletteAndStayReadable() {
        for (dark in listOf(false, true)) {
            val colors = liteColors(dark)
            assertTrue(contrast(colors.primaryContainer, colors.onPrimaryContainer) >= 4.5f)
            for (tone in listOf(Tone.Secondary, Tone.Accent, Tone.Plain)) {
                val (fill, ink) = colors.controlColors(tone, true)
                assertTrue("$tone dark=$dark", contrast(ink, fill) >= 4.5f)
            }
        }
    }
}
