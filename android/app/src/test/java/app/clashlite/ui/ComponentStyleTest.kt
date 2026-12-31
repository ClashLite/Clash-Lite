package app.clashlite.ui

import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.painter.ColorPainter
import app.clashlite.R
import kotlin.coroutines.EmptyCoroutineContext
import org.junit.Assert.*
import org.junit.Test

class ComponentStyleTest {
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
}
