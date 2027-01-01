package app.clashlite.pages

import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.ScrollableState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.foundation.shape.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.*
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.ui.*

@Composable
internal fun Feed(
    bottom: Dp,
    state: LazyListState = rememberLazyListState(),
    spacing: Dp = 14.dp,
    fadeTop: Boolean = false,
    floatingTabs: Boolean = false,
    floatingBar: (@Composable ColumnScope.() -> Unit)? = null,
    body: LazyListScope.() -> Unit
) {
    FloatingList(state, floatingBar = floatingBar, fadeTop = fadeTop, floatingTabs = floatingTabs) { edge, top ->
        LazyColumn(modifier = edge, state = state, contentPadding = PaddingValues(top = top, bottom = bottom),
            verticalArrangement = Arrangement.spacedBy(spacing), content = body)
    }
}

// 普通列表和节点瀑布流共享同一个悬浮层。页脚放在外部，只让列表滚入操作栏下方。
@Composable
internal fun FloatingList(
    state: ScrollableState,
    modifier: Modifier = Modifier,
    floatingBar: (@Composable ColumnScope.() -> Unit)?,
    fadeTop: Boolean = false,
    floatingTabs: Boolean = false,
    canvas: Color = pageCanvasColor(),
    content: @Composable (edge: Modifier, top: Dp) -> Unit
) {
    val overlap = if (floatingBar == null) 0.dp else 30.dp
    val top = if (floatingBar == null) 2.dp else overlap + 12.dp
    val fade = when {
        floatingBar != null -> overlap + 10.dp
        fadeTop -> 14.dp
        else -> 0.dp
    }
    val edge = if (fade == 0.dp) Modifier else Modifier.drawWithCache {
        // 遮住卡片两侧的投影，渐隐只覆盖顶部窄条，正文和操作栏都保持清晰。
        val bleed = 14.dp.toPx()
        val height = fade.toPx()
        val brush = Brush.verticalGradient(
            0f to canvas, .42f to canvas.copy(alpha = .96f),
            .72f to canvas.copy(alpha = .76f), 1f to canvas.copy(alpha = 0f), endY = height
        )
        val origin = Offset(-bleed, 0f)
        val strip = Size(size.width + bleed * 2, height)
        onDrawWithContent {
            drawContent()
            if (state.canScrollBackward) {
                val alpha = if (floatingBar == null && state is LazyListState && state.firstVisibleItemIndex == 0)
                    (state.firstVisibleItemScrollOffset / height).coerceAtMost(1f) else 1f
                drawRect(brush, origin, strip, alpha)
            }
        }
    }
    val tabs = rememberSurfaceLayer(SurfaceArea.Tabs, enabled = floatingTabs && floatingBar != null)
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(-overlap)) {
        if (floatingBar != null) SurfaceOverlay(tabs) {
            Column(Modifier.fillMaxWidth().zIndex(1f), content = floatingBar)
        }
        // 在渐隐之前取样。标签和列表是兄弟层，玻璃不会把文字和滑块重复绘入背景。
        content(edge.then(tabs?.source ?: Modifier), top)
    }
}

@Composable
internal fun SectionPanel(
    icon: Int, title: String, action: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit
) {
    Panel(contentPadding = SettingInsets) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = SettingHeight).padding(vertical = 3.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            Glyph(icon, size = 18.dp)
            Text(title, Modifier.weight(1f).semantics { heading() }, fontWeight = FontWeight.SemiBold,
                fontSize = 16.sp, lineHeight = 22.sp, letterSpacing = (-0.1).sp)
            action?.invoke()
        }
        SettingDivider()
        content()
    }
}

@Composable
fun Toggle(
    label: String, checked: Boolean, subtitle: String? = null, enabled: Boolean = true,
    icon: Int? = null, onChange: (Boolean) -> Unit
) {
    Row(Modifier.fillMaxWidth().settingToggle(checked, enabled, onChange)
        .heightIn(min = SettingHeight), verticalAlignment = Alignment.CenterVertically) {
        if (icon != null) {
            Glyph(icon, size = 17.dp)
            Spacer(Modifier.width(8.dp))
        }
        Column(Modifier.weight(1f).padding(end = 12.dp, top = 6.dp, bottom = 6.dp)) {
            Text(label, fontSize = 14.5.sp, fontWeight = FontWeight.Medium)
            if (!subtitle.isNullOrBlank()) Caption(subtitle)
        }
        LiteSwitch(checked, enabled, onChange)
    }
}

@Composable
fun Options(labels: List<String>, selected: Int, onCanvas: Boolean = false, choose: (Int) -> Unit) {
    if (labels.isEmpty()) return
    ScrollableSegments(
        labels = labels,
        selected = selected.coerceIn(labels.indices),
        compact = true,
        onCanvas = onCanvas,
        choose = choose
    )
}

@Composable
internal fun ResultPaging(page: ResultWindow, shown: Int, total: Int, set: (ResultWindow) -> Unit) {
    if (page.offset == 0 && total <= shown) return
    DialogFooter {
        DialogAction({ set(page.previous()) }, enabled = page.offset > 0, tone = Tone.Secondary) { Text(tr(R.string.mobile_prev_page)) }
        DialogAction({ set(page.next(shown, total)) }, enabled = shown > 0 && page.offset + shown < total, tone = Tone.Secondary) {
            Text(tr(R.string.mobile_next_page))
        }
    }
}

@Composable
fun Entry(value: String, titleId: Int, error: Boolean = false, update: (String) -> Unit) {
    val search = titleId == R.string.search_nodes || titleId == R.string.search
    val numeric = titleId == R.string.test_interval || titleId == R.string.interval
    LiteField(value, tr(titleId), error, search, keyboard = if (numeric) KeyboardType.Number else KeyboardType.Text) {
        if (it.length <= 255) update(it)
    }
}

@Composable
internal fun quantityText(@androidx.annotation.PluralsRes id: Int, count: Int): String =
    androidx.compose.ui.res.pluralStringResource(id, count, count)
