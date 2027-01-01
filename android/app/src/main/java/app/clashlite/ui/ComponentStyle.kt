package app.clashlite.ui

import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.runtime.Composable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.painter.Painter

internal enum class ComponentPart {
    Card, Button, Filter, Input, Search, Select, SelectMenu, Tag, SwitchTrack, SwitchThumb,
    SegmentTrack, SegmentIndicator, Navigation, NavigationIndicator, Power, HomeNode
}

// 仅暴露绘制所需的状态，不向主题传递输入内容、订阅或业务回调。
internal data class ComponentSurface(
    val part: ComponentPart,
    val shape: Shape,
    val fill: Color,
    val interactions: InteractionSource?,
    val enabled: Boolean,
    val active: Boolean,
    val error: Boolean
)

/** 只追加绘制效果。空装饰或未指定的图标沿用默认实现，布局和事件由原控件处理。 */
internal interface ComponentStyle {
    @Composable fun Modifier.surface(spec: ComponentSurface): Modifier = this
    @Composable fun icon(id: Int): Painter? = null
}

internal val LocalComponentStyle = staticCompositionLocalOf<ComponentStyle?> { null }

@Composable
internal inline fun componentIcon(id: Int, fallback: @Composable () -> Painter): Painter =
    LocalComponentStyle.current?.icon(id) ?: fallback()

@Composable
internal inline fun Modifier.componentSurface(
    part: ComponentPart, shape: Shape, fill: Color, interactions: InteractionSource? = null,
    enabled: Boolean = true, active: Boolean = false, error: Boolean = false,
    fallback: Modifier.() -> Modifier
): Modifier {
    // 默认主题直接复用原有 Modifier，不为每个控件创建样式对象。
    val style = LocalComponentStyle.current ?: return fallback()
    val spec = ComponentSurface(part, shape, fill, interactions, enabled, active, error)
    // 样式只从空链开始绘制，避免替换控件已有的大小、点击和语义。
    val decoration = with(style) { Modifier.surface(spec) }
    return if (decoration === Modifier) fallback() else then(decoration)
}
