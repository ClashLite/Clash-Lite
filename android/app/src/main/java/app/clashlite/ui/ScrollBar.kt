package app.clashlite.ui

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.gestures.ScrollableState
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.staggeredgrid.LazyStaggeredGridState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.unit.dp

// 普通列表用行数，瀑布流用卡片数，首尾只计算露出的部分。
internal data class VisibleRows(val start: Float, val end: Float, val count: Int) {
    fun thumbHeight(track: Float, minimum: Float): Float =
        (track * (end - start) / count.coerceAtLeast(1)).coerceIn(minOf(minimum, track), track)

    fun progress(back: Boolean, forward: Boolean): Float = when {
        !back -> 0f
        !forward -> 1f
        else -> (start / (start + (count - end).coerceAtLeast(0f)).coerceAtLeast(.001f)).coerceIn(0f, 1f)
    }
}

// 两列没有共同的行号。一侧的长卡片仍可见时，另一侧可能已滚过多张短卡片。
internal class StaggeredWindow(
    private val total: Int, columns: Int, hasFooter: Boolean,
    private val top: Int, private val bottom: Int
) {
    private val extra = if (hasFooter && total > 0) columns - 1 else 0
    private var through = 0
    private var slots = 0
    private var above = 0f
    private var below = 0f

    fun include(index: Int, y: Int, height: Int) {
        val span = if (index == total - 1) 1 + extra else 1
        through = maxOf(through, index + span)
        slots += span
        above += span * portion(top - y, height)
        below += span * portion(y + height - bottom, height)
    }

    fun range(): VisibleRows? = if (slots == 0) null else
        VisibleRows(through - slots + above, through - below, total + extra)
}

private fun portion(distance: Int, extent: Int) =
    (distance.toFloat() / extent.coerceAtLeast(1)).coerceIn(0f, 1f)

// 普通滚动区按像素计算。首次测量前 maxValue 为 Int.MAX_VALUE。
internal fun scrollWindow(position: Int, viewport: Int, maximum: Int): VisibleRows? {
    if (viewport <= 0 || maximum <= 0 || maximum > Int.MAX_VALUE - viewport) return null
    val offset = position.coerceIn(0, maximum)
    return VisibleRows(offset.toFloat(), (offset + viewport).toFloat(), maximum + viewport)
}

@Composable
internal fun Modifier.scrollBar(state: ScrollState): Modifier = scrollBar(state) {
    scrollWindow(state.value, state.viewportSize, state.maxValue)
}

@Composable
internal fun Modifier.scrollBar(state: LazyListState): Modifier = scrollBar(state) {
    val info = state.layoutInfo
    val items = info.visibleItemsInfo
    if (items.isEmpty()) null else {
        val first = items.first()
        val last = items.last()
        VisibleRows(
            first.index + portion(info.viewportStartOffset - first.offset, first.size),
            last.index + portion(info.viewportEndOffset - last.offset, last.size),
            info.totalItemsCount
        )
    }
}

@Composable
internal fun Modifier.scrollBar(state: LazyStaggeredGridState, columns: Int, hasFooter: Boolean): Modifier =
    scrollBar(state) {
        val info = state.layoutInfo
        val window = StaggeredWindow(info.totalItemsCount, columns, hasFooter,
            info.viewportStartOffset, info.viewportEndOffset)
        for (item in info.visibleItemsInfo) {
            window.include(item.index, item.offset.y, item.size.height)
        }
        window.range()
    }

// 只在绘制阶段读取滚动信息，利用列表右侧现有的留白，不挤压文字和延迟。
@Composable
private fun Modifier.scrollBar(state: ScrollableState, visible: () -> VisibleRows?): Modifier {
    val ink = palette.onSurfaceVariant
    return drawWithContent {
        drawContent()
        val back = state.canScrollBackward
        val forward = state.canScrollForward
        if (!back && !forward) return@drawWithContent
        val rows = visible() ?: return@drawWithContent
        val width = 3.dp.toPx()
        val track = size.height - 2 * width
        if (track <= 0f) return@drawWithContent
        val height = rows.thumbHeight(track, 22.dp.toPx())
        val x = size.width + 4.dp.toPx()
        val y = width + (track - height) * rows.progress(back, forward)
        val corners = CornerRadius(width / 2)
        drawRoundRect(ink.copy(.08f), Offset(x, width), Size(width, track), corners)
        drawRoundRect(ink.copy(if (state.isScrollInProgress) .62f else .36f),
            Offset(x, y), Size(width, height), corners)
    }
}
