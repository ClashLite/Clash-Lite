package app.clashlite.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.clickable
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.*
import app.clashlite.R
import io.github.ershisiqiaomingyue.liquidglass.components.glassMenuFeedback

internal val SettingHeight = 54.dp
internal val SettingInsets = PaddingValues(horizontal = 18.dp, vertical = 6.dp)

// 留出分割线上下的空隙，左右借用卡片内边距。只改变底色，整行仍能点按。
internal object SettingHighlight : Shape {
    override fun createOutline(size: Size, layoutDirection: LayoutDirection, density: Density): Outline =
        with(density) {
            val side = 8.dp.toPx()
            val gap = 4.dp.toPx().coerceAtMost(size.height / 2)
            Outline.Rounded(RoundRect(-side, gap, size.width + side, size.height - gap, CornerRadius(12.dp.toPx())))
        }
}

@Composable
private fun Modifier.settingFeedback(source: MutableInteractionSource): Modifier {
    if (glassComponents) return glassMenuFeedback(source, shape = SettingHighlight)
    val hovered by source.collectIsHoveredAsState()
    val pressed by source.collectIsPressedAsState()
    val focused by source.collectIsFocusedAsState()
    val tint by animateColorAsState(
        palette.primary.copy(alpha = when {
            pressed -> .16f
            hovered || focused -> .10f
            else -> 0f
        }), tween(if (pressed) 0 else 90), label = "settingHighlight"
    )
    return background(tint, SettingHighlight)
}

@Composable
internal fun Modifier.settingClick(open: () -> Unit): Modifier {
    val source = remember { MutableInteractionSource() }
    return settingFeedback(source).clickable(source, null, role = Role.Button, onClick = open)
}

@Composable
internal fun Modifier.settingToggle(checked: Boolean, enabled: Boolean, change: (Boolean) -> Unit): Modifier {
    val source = remember { MutableInteractionSource() }
    return (if (enabled) settingFeedback(source) else graphicsLayer { alpha = .55f })
        .toggleable(checked, source, null, enabled = enabled, role = Role.Switch, onValueChange = change)
}

// 按实际字体排布完整标签。优先一行，空间不足时均分两行，大字号回退到下拉选择。
internal fun tabColumns(available: Int, cell: Int, count: Int): Int = when {
    available >= count * cell -> count
    available >= ((count + 1) / 2) * cell -> (count + 1) / 2
    else -> 1
}

@Composable
internal fun AdaptiveTabs(labels: List<String>, selected: Int, choose: (Int) -> Unit) {
    val measure = rememberTextMeasurer()
    val density = LocalDensity.current
    val style = LocalTextStyle.current.copy(fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
    val widest = remember(labels, measure, style) {
        labels.maxOf { measure.measure(it, style, softWrap = false).size.width }
    }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val columns = with(density) {
            tabColumns(constraints.maxWidth - 6.dp.roundToPx(), maxOf(48.dp.roundToPx(), widest + 15.dp.roundToPx()), labels.size)
        }
        if (columns == 1) {
            ChoiceMenu("", labels, selected, onCanvas = true, choose = choose)
        } else Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
            labels.chunked(columns).forEachIndexed { row, items ->
                val start = row * columns
                LiteSegments(items, (selected - start).takeIf { it in items.indices } ?: -1,
                    compact = true, onCanvas = true) { choose(start + it) }
            }
        }
    }
}

@Composable
internal fun SettingRow(
    title: String, detail: String? = null, icon: Int? = null,
    open: (() -> Unit)? = null, mark: ChoiceMark? = null, detailLines: Int = Int.MAX_VALUE,
    detailEnd: (@Composable () -> Unit)? = null, trailing: @Composable () -> Unit
) {
    val interaction = if (open == null) Modifier else Modifier.settingClick(open)
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val limit = maxWidth * .54f
        Row(Modifier.fillMaxWidth().then(interaction).heightIn(min = SettingHeight).padding(vertical = 3.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            if (mark != null) SelectMark(mark, iconSize = 20.dp)
            else if (icon != null) Glyph(icon, size = 19.dp)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(title, fontSize = 14.5.sp, lineHeight = 20.sp, fontWeight = FontWeight.Medium)
                if (detailEnd != null) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        if (!detail.isNullOrBlank()) Text(detail, Modifier.weight(1f, fill = false),
                            fontSize = 12.5.sp, lineHeight = 18.sp, color = palette.onSurfaceVariant,
                            maxLines = detailLines, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
                        detailEnd()
                    }
                } else if (!detail.isNullOrBlank()) Caption(detail, maxLines = detailLines)
            }
            Box(Modifier.widthIn(max = limit), contentAlignment = Alignment.CenterEnd) { trailing() }
        }
    }
}

@Composable
internal fun SheetAction(icon: Int, label: String, detail: String? = null,
    danger: Boolean = false, drillIn: Boolean = false, enabled: Boolean = true, click: () -> Unit) {
    val ink = if (danger) palette.error else palette.onSurface
    val source = remember { MutableInteractionSource() }
    val glass = glassComponents
    Row(Modifier.fillMaxWidth().clip(controlShape).menuFeedback(source, enabled, danger = danger)
        .then(if (enabled) Modifier else Modifier.graphicsLayer { alpha = .48f })
        .clickable(source, if (glass) null else LocalIndication.current,
            enabled = enabled, role = Role.Button, onClick = click)
        .heightIn(min = 50.dp).padding(horizontal = if (glass) 10.dp else 4.dp, vertical = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        Glyph(icon, size = 19.dp)
        Text(label, Modifier.weight(1f), fontSize = 14.5.sp, lineHeight = 20.sp, fontWeight = FontWeight.Medium, color = ink)
        if (detail != null) Caption(detail)
        if (drillIn) Glyph(R.drawable.ic_arrow_right_01, size = 15.dp)
    }
}

@Composable
internal fun SettingAction(
    title: String, action: String, detail: String? = null, icon: Int? = null,
    enabled: Boolean = true, tone: Tone = Tone.Accent, click: () -> Unit
) {
    SettingRow(title, detail, icon) {
        LiteTool(click, enabled = enabled, tone = tone) { Text(action) }
    }
}

// 行尾最多占 54%。大字或窄屏时按完整文字测量，避免英文单词从中间断开。
internal fun stackedSelect(available: Int, title: Int, trigger: Int): Boolean =
    title > available * .46f && title + trigger > available

@Composable
internal fun SettingSelect(
    title: String, labels: List<String>, selected: Int, enabled: Boolean = true,
    detail: String? = null, marks: List<ChoiceMark?>? = null, selectedText: String? = null, icon: Int? = null,
    choose: (Int) -> Unit
) {
    var open by remember(enabled) { mutableStateOf(false) }
    val label = selectedText ?: labels.getOrNull(selected) ?: "—"
    val menu: @Composable (Boolean) -> Unit = { stacked ->
        if (glassComponents) {
            GlassChoice(labels, selected, enabled, marks, selectedText, stacked) {
                if (it != selected) choose(it)
            }
        } else {
            SelectTrigger(label, open, enabled = enabled && labels.isNotEmpty(), fill = stacked,
                modifier = if (stacked) Modifier.fillMaxWidth() else Modifier,
                mark = marks?.getOrNull(selected)) { open = true }
            LitePopupMenu(open, { open = false }, compact = true) {
                labels.forEachIndexed { index, label ->
                    LiteMenuOption(label, index == selected, mark = marks?.getOrNull(index), compact = true) {
                        open = false
                        if (index != selected) choose(index)
                    }
                }
            }
        }
    }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val measure = rememberTextMeasurer()
        val text = LocalTextStyle.current
        val density = LocalDensity.current
        val width = constraints.maxWidth
        val glass = glassComponents
        val stack = remember(width, title, label, icon, marks, text, density, measure, glass) {
            val left = measure.measure(title, text.copy(fontSize = 14.5.sp, fontWeight = FontWeight.Medium),
                softWrap = false).size.width
            val right = measure.measure(label, text.copy(fontSize = 13.sp, fontWeight = FontWeight.SemiBold),
                softWrap = false).size.width
            with(density) {
                val chrome = if (glass) (if (marks == null) 64.dp else 82.dp)
                    else (if (marks == null) 44.dp else 66.dp)
                val labelWidth = right + chrome.roundToPx()
                (glass && labelWidth > width * .54f) ||
                    stackedSelect(width, left + (if (icon == null) 10.dp else 39.dp).roundToPx(), labelWidth)
            }
        }
        if (stack) {
            Column(Modifier.fillMaxWidth().padding(top = 6.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    if (icon != null) Glyph(icon, size = 19.dp)
                    Text(title, fontSize = 14.5.sp, lineHeight = 20.sp, fontWeight = FontWeight.Medium)
                }
                if (!detail.isNullOrBlank()) Caption(detail)
                Box(Modifier.fillMaxWidth()) { menu(true) }
            }
        } else SettingRow(title, detail, icon) { menu(false) }
    }
}

@Composable
internal fun NumericSetting(title: String, value: Int, range: IntRange, enabled: Boolean, save: (Int) -> Unit) {
    var editing by remember(value, enabled) { mutableStateOf(false) }
    SettingRow(title) {
        LiteTool({ editing = true }, enabled = enabled) {
            Text(value.toString())
            if (enabled) Glyph(R.drawable.ic_arrow_right_01, size = 15.dp)
        }
    }
    if (editing && enabled) {
        var draft by remember { mutableStateOf(value.toString()) }
        val number = draft.toIntOrNull()
        val valid = number != null && number in range
        LiteDialog(title, { editing = false }, stringResource(R.string.cancel)) {
            LiteField(draft, "${range.first}–${range.last}", error = !valid, keyboard = KeyboardType.Number) { input ->
                if (input.length <= range.last.toString().length && input.all { it in '0'..'9' }) draft = input
            }
            DialogFooter(divided = true) {
                DialogAction({ editing = false }, tone = Tone.Plain) { Text(stringResource(R.string.cancel)) }
                DialogAction({
                    if (number != null && number in range) save(number)
                    editing = false
                }, enabled = valid && number != value) { Text(stringResource(R.string.save)) }
            }
        }
    }
}

internal class ButtonAction(
    val label: String, val icon: Int, val enabled: Boolean = true,
    val tone: Tone = Tone.Secondary, val click: () -> Unit
)

// 独立操作按钮不维护选中项。按当前文字宽度为图标、间距和点击区域留出空间。
@Composable
internal fun ActionGrid(actions: List<ButtonAction>) {
    if (actions.isEmpty()) return
    val measure = rememberTextMeasurer()
    val style = MaterialTheme.typography.labelLarge.copy(fontSize = 14.sp, fontWeight = FontWeight.SemiBold, letterSpacing = 0.sp)
    val density = LocalDensity.current
    val widest = remember(actions.map { it.label }, measure, style) {
        actions.maxOf { measure.measure(it.label, style, softWrap = false).size.width }
    }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val columns = with(density) {
            tabColumns(constraints.maxWidth + 4.dp.roundToPx(), widest + 64.dp.roundToPx(), actions.size)
        }
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            actions.chunked(columns).forEach { line ->
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    line.forEach { action ->
                        LiteAction(action.click, Modifier.weight(1f), enabled = action.enabled,
                            tone = action.tone, icon = action.icon) { Text(action.label) }
                    }
                    repeat(columns - line.size) { Spacer(Modifier.weight(1f)) }
                }
            }
        }
    }
}
