package app.clashlite.ui

import androidx.compose.foundation.border
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import io.github.ershisiqiaomingyue.liquidglass.core.GlassSurface
import io.github.ershisiqiaomingyue.liquidglass.core.liquidGlass

// 多行编辑器仅替换材质，保留编辑状态和键盘行为。
@Composable
internal fun Modifier.glassControl(spec: ComponentSurface): Modifier {
    // 定高的 GlassInput 无法承载多行 YAML、光标选区或只读编辑器。
    if (spec.part != ComponentPart.Input && spec.part != ComponentPart.Search) return this
    val c = palette
    val face = liquidGlass(shape = spec.shape, surface = GlassSurface.Hybrid, backdrop = null)
    val edge = when {
        spec.error -> c.error
        spec.active -> c.primary
        else -> Color.Transparent
    }
    val input = face.clip(spec.shape)
    return if (edge == Color.Transparent) input else input.border(1.25.dp, edge, spec.shape)
}
