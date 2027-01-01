package app.clashlite.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.*
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import io.github.ershisiqiaomingyue.liquidglass.components.*
import io.github.ershisiqiaomingyue.liquidglass.core.GlassSize

@Composable
internal fun glassChoiceMarks(ids: List<Int>): List<ChoiceMark.Icon>? =
    if (glassComponents) remember(ids) { ids.map { ChoiceMark.Icon(it, monochrome = true) } } else null

// 用索引作为值，避免同名节点或翻译相同的选项相互覆盖。显示名称只替换触发器。
internal fun glassOptions(labels: List<String>, selected: Int, display: String?): List<GlassSelectOption> =
    labels.mapIndexed { i, label ->
        GlassSelectOption(i.toString(), if (i == selected && display != null) display else label)
    }

@Composable
internal fun GlassChoice(
    labels: List<String>, selected: Int, enabled: Boolean = true, marks: List<ChoiceMark?>? = null,
    display: String? = null, fill: Boolean = false, choose: (Int) -> Unit
) {
    val options = remember(labels, selected, display) { glassOptions(labels, selected, display) }
    val mark = marks?.getOrNull(selected)
    val modifier = if (fill) Modifier.fillMaxWidth() else {
        val density = LocalDensity.current
        val measurer = rememberTextMeasurer()
        val style = LocalTextStyle.current.copy(fontSize = 14.sp, fontWeight = FontWeight.Medium)
        val width = remember(options, marks, density, measurer, style) {
            val longest = options.asSequence().take(32)
                .maxOfOrNull { measurer.measure(it.label, style, softWrap = false).size.width } ?: 0
            with(density) { (longest.toDp() + if (marks == null) 64.dp else 84.dp).coerceAtLeast(108.dp) }
        }
        Modifier.width(width)
    }
    GlassSelect(options, selected.takeIf { it in labels.indices }?.toString(), onValueChange = { key ->
        key.toIntOrNull()?.takeIf { enabled && it in labels.indices }?.let(choose)
    }, modifier = modifier.padding(vertical = 4.dp), size = GlassSize.Md,
        placeholder = display ?: "—", enabled = enabled && labels.isNotEmpty(),
        leadingContent = if (mark == null) null else ({ Box(Modifier.padding(start = 6.dp)) { SelectMark(mark) } }),
        search = if (options.size > 12) stringResource(R.string.search) else null,
        empty = stringResource(R.string.no_results),
        optionContent = { option, active ->
            val index = option.value.toInt()
            Row(Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                marks?.getOrNull(index)?.let { SelectMark(it) }
                Text(labels.getOrNull(index) ?: option.label, fontSize = 13.sp, lineHeight = 17.sp,
                    maxLines = 3, overflow = TextOverflow.Ellipsis,
                    fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal)
            }
        })
}

// 应用分流和远端分页要先校验权限、异步取数，菜单不能提前自行打开。
@Composable
internal fun GlassChoiceTrigger(
    label: String, expanded: Boolean, modifier: Modifier, enabled: Boolean,
    fill: Boolean, mark: ChoiceMark?, click: () -> Unit
) {
    val arrow by animateFloatAsState(if (expanded) 180f else 0f, label = "glassChoice")
    GlassButton(click, modifier.padding(vertical = 4.dp), size = GlassSize.Md, enabled = enabled,
        contentPadding = PaddingValues(horizontal = 12.dp), pull = false) {
        if (mark != null) SelectMark(mark)
        Text(label, Modifier.weight(1f, fill), fontSize = 13.sp, lineHeight = 18.sp,
            fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Box(Modifier.graphicsLayer { rotationZ = arrow }) { Glyph(R.drawable.ic_arrow_down_01, size = 14.dp) }
    }
}
