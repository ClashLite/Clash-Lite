package app.clashlite.ui

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import io.github.ershisiqiaomingyue.liquidglass.components.glassFieldFocus
import io.github.ershisiqiaomingyue.liquidglass.core.GlassSurface
import io.github.ershisiqiaomingyue.liquidglass.core.liquidGlass

// 多行编辑器仅替换材质，保留编辑状态和键盘行为。
@Composable
internal fun Modifier.glassControl(spec: ComponentSurface): Modifier {
    // 定高的 GlassInput 无法承载多行 YAML、光标选区或只读编辑器。
    if (spec.part != ComponentPart.Input && spec.part != ComponentPart.Search) return this
    return liquidGlass(shape = spec.shape, surface = GlassSurface.Hybrid, backdrop = null)
        .glassFieldFocus(spec.active, spec.error, spec.shape).clip(spec.shape)
}
