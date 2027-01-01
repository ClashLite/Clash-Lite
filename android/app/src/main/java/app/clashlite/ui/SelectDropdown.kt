package app.clashlite.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.Alignment
import io.github.ershisiqiaomingyue.liquidglass.components.GlassDropdownMenu
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.unit.*
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
import androidx.compose.ui.window.SecureFlagPolicy

// 固定在选择器的一侧。搜索结果变少时只缩短列表，不跨过锚点或盖住当前值。
internal data class SelectPlacement(
    val safe: IntRect, val below: Boolean, val maxHeight: Int
) : PopupPositionProvider {
    override fun calculatePosition(anchorBounds: IntRect, windowSize: IntSize,
        layoutDirection: LayoutDirection, popupContentSize: IntSize): IntOffset {
        val x = if (layoutDirection == LayoutDirection.Ltr) anchorBounds.right - popupContentSize.width
            else anchorBounds.left
        val y = if (below) anchorBounds.bottom else anchorBounds.top - popupContentSize.height
        return IntOffset(
            x.coerceIn(safe.left, maxOf(safe.left, safe.right - popupContentSize.width)),
            y.coerceIn(safe.top, maxOf(safe.top, safe.bottom - popupContentSize.height))
        )
    }
}

internal fun selectPlacement(anchor: IntRect, safe: IntRect, preferred: Int): SelectPlacement {
    val above = (minOf(anchor.top, safe.bottom) - safe.top).coerceAtLeast(0)
    val below = (safe.bottom - maxOf(anchor.bottom, safe.top)).coerceAtLeast(0)
    val down = below >= preferred || below >= above
    return SelectPlacement(safe, down, minOf(preferred, if (down) below else above))
}

/** 与 SelectTrigger 放在同一个 Box 中，搜索框固定，列表自行滚动。 */
@Composable
internal fun BoxScope.SelectDropdown(
    close: () -> Unit,
    content: @Composable ColumnScope.() -> Unit
) {
    var anchor by remember { mutableStateOf<IntRect?>(null) }
    Spacer(Modifier.matchParentSize().onGloballyPositioned {
        anchor = it.boundsInWindow().roundToIntRect()
    })
    val bounds = anchor ?: return
    val screen = LocalWindowInfo.current.containerSize
    val density = LocalDensity.current
    val direction = LocalLayoutDirection.current
    val insets = WindowInsets.safeDrawing
    val margin = with(density) { 10.dp.roundToPx() }
    val safe = IntRect(insets.getLeft(density, direction) + margin, insets.getTop(density) + margin,
        screen.width - insets.getRight(density, direction) - margin, screen.height - insets.getBottom(density) - margin)
    val placement = selectPlacement(bounds, safe, with(density) { 318.dp.roundToPx() })
    if (safe.width <= 0 || placement.maxHeight <= 0) return
    val width = minOf(264.dp, with(density) { safe.width.toDp() })
    val height = with(density) { placement.maxHeight.toDp() }
    val properties = PopupProperties(focusable = true, securePolicy = SecureFlagPolicy.SecureOn)
    if (glassComponents) {
        GlassDropdownMenu(true, close, menuWidth = width, maxHeight = height,
            properties = properties, scrollable = false, offset = IntOffset.Zero,
            alignment = if (placement.below) Alignment.BottomEnd else Alignment.TopEnd, content = content)
        return
    }
    Popup(popupPositionProvider = placement, onDismissRequest = close, properties = properties) {
        val shape = RoundedCornerShape(16.dp)
        val fill = palette.surfaceContainerHigh
        LiteOverlay(Modifier.width(width).heightIn(max = height), shape = shape,
            elevation = 8.dp, fill = fill) {
            Column(Modifier.fillMaxWidth().componentSurface(ComponentPart.SelectMenu, shape, fill) { this }
                .padding(vertical = 6.dp), content = content)
        }
    }
}
