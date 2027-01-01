package app.clashlite.ui

import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Recomposer
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.painter.ColorPainter
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import app.clashlite.R
import app.clashlite.android.NoticeKind
import app.clashlite.android.TaskProgress
import app.clashlite.pages.Tool
import io.github.ershisiqiaomingyue.liquidglass.components.GlassTagTone
import io.github.ershisiqiaomingyue.liquidglass.core.GlassIcons
import io.github.ershisiqiaomingyue.liquidglass.components.GlassToastKind
import io.github.ershisiqiaomingyue.liquidglass.core.GlassColors
import io.github.ershisiqiaomingyue.liquidglass.core.GlassTheme
import kotlin.coroutines.EmptyCoroutineContext
import org.junit.Assert.*
import org.junit.Test

class ComponentStyleTest {
    @Test fun speedLensPreservesBothLinesAtLargerTextSizes() {
        val normal = Density(3.25f, fontScale = 1f)
        val large = Density(3.25f, fontScale = 1.5f)
        assertEquals(72f, normal.speedPanelHeight(false).value, .01f)
        assertEquals(52f, normal.speedPanelHeight(true).value, .01f)
        assertTrue(large.speedPanelHeight(false) > normal.speedPanelHeight(false))
        assertTrue(large.speedPanelHeight(true) > normal.speedPanelHeight(true))
    }

    @Test fun settingsHighlightLeavesBothDividersClearWithoutOffsettingText() {
        for (scale in listOf(1f, 3.25f)) for (height in listOf(54f, 82f)) {
            val width = 248f * scale
            val bounds = SettingHighlight.createOutline(
                Size(width, height * scale), LayoutDirection.Ltr, Density(scale)
            ) as Outline.Rounded
            val rect = bounds.roundRect
            assertEquals(4f * scale, rect.top, .01f)
            assertEquals((height - 4f) * scale, rect.bottom, .01f)
            assertEquals(-8f * scale, rect.left, .01f)
            assertEquals(width + 8f * scale, rect.right, .01f)
        }
    }

    private object Original : Modifier.Element
    private object Alternate : Modifier.Element
    private object Layout : Modifier.Element
    private val icon = ColorPainter(Color.Cyan)
    private val defaultIcon = ColorPainter(Color.Gray)
    private val example = object : ComponentStyle {
        @Composable override fun Modifier.surface(spec: ComponentSurface): Modifier =
            if (spec.part == ComponentPart.Select && spec.active && spec.enabled) then(Alternate) else this

        @Composable override fun icon(id: Int) = if (id == R.drawable.ic_search_01) icon else null
    }

    @Composable
    private fun Modifier.sample(part: ComponentPart, enabled: Boolean = true): Modifier =
        componentSurface(part, CircleShape, palette.primary, enabled = enabled, active = true) {
            then(Original)
        }

    private fun compose(block: @Composable () -> Unit) {
        val applier = object : AbstractApplier<Unit>(Unit) {
            override fun insertBottomUp(index: Int, instance: Unit) = Unit
            override fun insertTopDown(index: Int, instance: Unit) = Unit
            override fun move(from: Int, to: Int, count: Int) = Unit
            override fun remove(index: Int, count: Int) = Unit
            override fun onClear() = Unit
        }
        val recomposer = Recomposer(EmptyCoroutineContext)
        val composition = Composition(applier, recomposer)
        try {
            composition.setContent(block)
        } finally {
            composition.dispose()
            recomposer.cancel()
        }
    }

    @Test fun selectiveStyleKeepsTheOriginalLayoutAndRestoresTheOuterTheme() {
        val result = mutableListOf<Modifier>()
        compose {
            LiteTheme(dark = false) {
                assertNull(LocalComponentStyle.current)
                result += Layout.sample(ComponentPart.Select)
                LiteTheme(dark = true, accent = 0xffec4899.toInt(), components = example) {
                    assertTrue(palette.isDark)
                    assertEquals(Color(0xffec4899), palette.primary)
                    assertSame(icon, componentIcon(R.drawable.ic_search_01) { error("overridden") })
                    assertSame(defaultIcon, componentIcon(R.drawable.ic_eye) { defaultIcon })
                    result += Layout.sample(ComponentPart.Select)
                    result += Layout.sample(ComponentPart.Input)
                    result += Layout.sample(ComponentPart.Select, enabled = false)
                }
                assertNull(LocalComponentStyle.current)
                assertSame(defaultIcon, componentIcon(R.drawable.ic_search_01) { defaultIcon })
                result += Layout.sample(ComponentPart.Select)
            }
        }
        val original = Layout.then(Original)
        assertEquals(listOf(original, Layout.then(Alternate), original, original, original), result)
    }

    @Test fun unhandledComponentsKeepTheirDefaultDrawingInBothPalettes() {
        val visited = mutableListOf<ComponentSurface>()
        val observe = object : ComponentStyle {
            @Composable override fun Modifier.surface(spec: ComponentSurface): Modifier {
                visited += spec
                return this
            }
        }
        compose {
            for (dark in listOf(false, true)) LiteTheme(dark, components = observe) {
                for (part in ComponentPart.entries) {
                    assertEquals(Layout.then(Original), Layout.sample(part))
                }
            }
        }
        assertEquals(ComponentPart.entries + ComponentPart.entries, visited.map { it.part })
        assertEquals(setOf(liteColors(false, 0).primary, liteColors(true, 0).primary), visited.map { it.fill }.toSet())
    }

    @Test fun glassControlsDoNotRequireOrCaptureAnOverlay() {
        // 直接使用库组件的场景不能再套第二层材质。只有多行输入保留原编辑器。
        val controls = setOf(ComponentPart.Input, ComponentPart.Search)
        val parts = mapOf(
            SurfaceArea.Home to emptySet(),
            SurfaceArea.Dock to setOf(ComponentPart.Navigation, ComponentPart.NavigationIndicator),
            SurfaceArea.Tabs to setOf(ComponentPart.SegmentTrack, ComponentPart.SegmentIndicator)
        )
        val original = Layout.then(Original)
        compose {
            CompositionLocalProvider(LocalDensity provides Density(1f)) {
                for (dark in listOf(false, true)) {
                    LiteTheme(dark) {
                        assertEquals(palette.background, pageCanvasColor())
                        for (area in parts.keys) assertNull(rememberSurfaceLayer(area))
                        for (part in ComponentPart.entries) assertEquals(original, Layout.sample(part))
                    }
                    LiteTheme(dark, accent = 0xffec4899.toInt(), components = GlassComponentStyle) {
                        assertEquals(Color(0xffec4899), palette.primary)
                        assertEquals(dark, GlassTheme.colors.isDark)
                        assertEquals(palette.primary, GlassTheme.colors.accent)
                        assertEquals(GlassTheme.colors.pageBg, pageCanvasColor())
                        assertEquals(GlassTheme.colors.text, palette.onSurface)
                        assertTrue(palette.onSurface.contrastAgainst(pageCanvasColor()) >= 4.5f)
                        for (part in ComponentPart.entries) {
                            assertEquals("Standalone/$part", part in controls, Layout.sample(part) != original)
                        }
                        assertEquals(original, Layout.sample(ComponentPart.Select, enabled = false))
                        for ((area, expected) in parts) {
                            assertNull(rememberSurfaceLayer(area, enabled = false))
                            val layer = requireNotNull(rememberSurfaceLayer(area, sample = false))
                            assertSame(Modifier, layer.source)
                            SurfaceOverlay(layer) {
                                for (part in ComponentPart.entries) {
                                    val rendered = Layout.sample(part)
                                    assertEquals("$area/$part", part in expected || part in controls, rendered != original)
                                }
                            }
                        }
                        // 同样的标签选择器在滚动列表、编辑器或抽屉里没有浮层上下文。
                        assertEquals(original, Layout.sample(ComponentPart.SegmentTrack))
                    }
                }
            }
        }
    }

    @Test fun stockColorsAndCustomAccentsAreScopedToTheCurrentStyle() {
        for (dark in listOf(false, true)) {
            val stock = if (dark) GlassColors.Dark else GlassColors.Light
            assertSame(stock, glassColors(dark, 0))
            val regular = liteColors(dark, 0)
            for (accent in listOf(0, 0xffec4899.toInt(), 0xffffffff.toInt(), 0xff000000.toInt())) {
                val tokens = glassColors(dark, accent)
                val glass = tokens.materialColors()
                assertEquals(stock.pageBg, glass.background)
                assertEquals(stock.panelBg, glass.surface)
                assertEquals(stock.text, glass.onSurface)
                assertEquals(if (accent == 0) stock.accentVibrant else Color(accent), glass.primary)
                assertTrue(glass.onSurfaceVariant.contrastAgainst(glass.surface) >= 4.5f)
                assertTrue(glass.onPrimaryContainer.contrastAgainst(glass.primaryContainer) >= 4.5f)
                for (ms in listOf(30, 140, 365, 700)) assertEquals(regular.latencyColor(ms), glass.latencyColor(ms))
                assertNotEquals(regular.background, glass.background)
            }
        }
    }

    @Test fun glassOptionsKeepRepeatedNamesAndAlternateDisplayTextDistinct() {
        val names = listOf("auto", "auto", "US")
        val options = glassOptions(names, 1, "auto · Direct")
        assertEquals(listOf("0", "1", "2"), options.map { it.value })
        assertEquals(listOf("auto", "auto · Direct", "US"), options.map { it.label })
        assertEquals(names, glassOptions(names, -1, "none").map { it.label })
        assertTrue(glassOptions(emptyList(), -1, null).isEmpty())
    }

    @Test fun toolbarMatchesIconsAndRetainsTheActionContract() {
        for (page in Page.entries) assertNotNull(glassGlyph(page.icon))
        assertNull(glassGlyph(R.drawable.ic_clash_lite))
        var calls = 0
        val item = ActionItem(R.drawable.ic_delete_02, "删除", danger = true, dividerAfter = true) { calls++ }
        val button = item.asGlassItem(2)
        assertNotNull(button.icon)
        assertTrue(button.destructive && button.dividerAfter)
        assertFalse(item.copy(enabled = false).asGlassItem(2).enabled)
        assertEquals(0, calls)
        button.onClick()
        assertEquals(1, calls)
    }

    @Test fun tappingTheCurrentToolOpensTheMenuExactlyOnce() {
        val selected = mutableListOf<Page>()
        for (i in -1..Page.entries.size) reselectDock(i) { selected.add(it) }
        assertEquals(listOf(Page.More), selected)
    }

    @Test fun shortcutsUseDistinctNetworkDiagnosticsLogAndSettingsGlyphs() {
        assertEquals(listOf(GlassIcons.Network, GlassIcons.Gauge, GlassIcons.FileText, GlassIcons.Sliders),
            Tool.entries.map { dockCommandGlyph(it.icon) })
        assertEquals(GlassIcons.Link, glassGlyph(R.drawable.ic_link_01))
        assertEquals(GlassIcons.Code, glassGlyph(R.drawable.ic_code))
    }

    @Test fun labelsUseSemanticTonesIndependentlyOfThePickedAccent() {
        assertEquals(GlassTagTone.Neutral, TagTone.Muted.glassTone())
        assertEquals(GlassTagTone.Success, TagTone.Positive.glassTone())
        assertEquals(GlassTagTone.Accent, TagTone.Accent.glassTone())
        assertEquals(GlassTagTone.Warning, TagTone.Pending.glassTone())
    }

    @Test fun lensDoesNotConsumeScrollOrCreateASelectionInAnEmptyRow() {
        assertTrue(useGlassTabs(0, true, false, false, 1f))
        assertFalse(useGlassTabs(-1, true, false, false, 1f))
        assertFalse(useGlassTabs(1, false, false, false, 1f))
        assertFalse(useGlassTabs(0, true, true, false, 1f))
        assertFalse(useGlassTabs(0, true, false, true, 1f))
        assertFalse(useGlassTabs(0, true, false, false, 1.5f))
    }

    @Test fun glassProgressRespectsIndeterminateAndVerifiedStates() {
        val download = TaskProgress(R.string.task_subscription, done = 512L, total = 1024L, download = true)
        assertEquals(50, download.glassProgress().percent)
        assertEquals(99, download.copy(done = 1024L).glassProgress().percent)
        assertEquals(100, download.copy(completed = true).glassProgress().percent)
        for (total in listOf(0L, -1L, 511L)) {
            val unknown = download.copy(total = total).glassProgress()
            assertNull(unknown.percent)
            assertFalse(unknown.detail.isNullOrBlank())
        }
        assertNull(download.copy(download = false, total = 0).glassProgress().detail)
        assertEquals(GlassToastKind.Info, NoticeKind.Normal.glassKind())
        assertEquals(GlassToastKind.Success, NoticeKind.Success.glassKind())
        assertEquals(GlassToastKind.Error, NoticeKind.Failure.glassKind())
    }
}
