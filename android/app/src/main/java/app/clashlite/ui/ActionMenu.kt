package app.clashlite.ui

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.graphics.vector.ImageVector
import app.clashlite.R
import io.github.ershisiqiaomingyue.liquidglass.core.GlassIcons
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import io.github.ershisiqiaomingyue.liquidglass.components.GlassDropdownMenu
import io.github.ershisiqiaomingyue.liquidglass.components.GlassMenuItem

// 两套菜单共用同一份指令，图标、可执行条件和危险标记都由调用方指定。
internal data class ActionItem(
    val icon: Int?, val title: String, val enabled: Boolean = true, val danger: Boolean = false,
    val dividerAfter: Boolean = false, val checked: Boolean? = null, val run: () -> Unit
)

internal fun ActionItem.asGlassItem(index: Int, glyph: ImageVector? = icon?.let(::glassGlyph)) = GlassMenuItem(
    id = index.toString(), label = title, icon = glyph,
    checked = checked, destructive = danger, dividerAfter = dividerAfter, enabled = enabled,
    onClick = run
)

@Composable
internal fun LiteActionMenu(
    open: Boolean, close: () -> Unit, actions: @Composable () -> List<ActionItem>
) {
    if (!open) return
    val items = actions()
    if (items.isEmpty()) return
    if (glassComponents) {
        GlassDropdownMenu(expanded = true, onDismissRequest = close,
            items = items.mapIndexed { i, item -> item.asGlassItem(i) },
            offset = with(LocalDensity.current) { IntOffset(0, 5.dp.roundToPx()) })
    } else LitePopupMenu(true, close, actions = items.first().icon != null) {
        items.forEach { item ->
            val action = { close(); item.run() }
            if (item.icon != null) LiteMenuAction(item.icon, item.title, item.danger, item.enabled, action)
            else LiteMenuOption(item.title, item.checked == true, onClick = action)
            if (item.dividerAfter) LiteMenuDivider()
        }
    }
}

// 包含标题、可编辑选项等非标准菜单项时保留原插槽。
@Composable
internal fun GlassOptionPopup(
    expanded: Boolean, close: () -> Unit, modifier: Modifier, content: @Composable ColumnScope.() -> Unit
) {
    GlassDropdownMenu(expanded, close, modifier, menuWidth = 244.dp,
        offset = with(LocalDensity.current) { IntOffset(0, 4.dp.roundToPx()) },
        alignment = Alignment.BottomEnd, content = content)
}

// 「连接」是活动网络连接，「日志」是记录。普通链接和代码仍使用原图标。
internal fun dockCommandGlyph(icon: Int) = when (icon) {
    R.drawable.ic_link_01 -> GlassIcons.Network
    R.drawable.ic_activity -> GlassIcons.Gauge
    R.drawable.ic_code -> GlassIcons.FileText
    R.drawable.ic_settings_02 -> GlassIcons.Sliders
    else -> glassGlyph(icon)
}

@Composable
internal fun GlassDockMenu(
    label: String, items: List<ActionItem>, close: () -> Unit,
    modifier: Modifier
) {
    BoxWithConstraints(modifier) {
        val menu = items.mapIndexed { index, item ->
            item.asGlassItem(index, item.icon?.let(::dockCommandGlyph))
        }
        GlassDropdownMenu(true, close, menu, Modifier.semantics { paneTitle = label },
            menuWidth = maxWidth, offset = IntOffset.Zero)
    }
}
