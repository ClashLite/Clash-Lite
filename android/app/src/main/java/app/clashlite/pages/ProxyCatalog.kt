package app.clashlite.pages

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.clashlite.R
import app.clashlite.ui.*

internal fun OverlaySection.newTitle() = if (this == OverlaySection.Group)
    R.string.overlay_new_group else R.string.overlay_new_chain

internal fun OverlaySection.editorTitle(existing: Boolean) = when {
    !existing -> newTitle()
    this == OverlaySection.Group -> R.string.overlay_group_edit
    else -> R.string.overlay_chain_edit
}

// 菜单跟随当前行。切换分组、刷新或开始保存时不保留旧行的操作。
@Composable
internal fun ProxyActions(
    label: String, enabled: Boolean, commands: @Composable ColumnScope.(close: () -> Unit) -> Unit
) {
    var open by remember(enabled, label) { mutableStateOf(false) }
    Box {
        IconTool(R.drawable.ic_more, tr(R.string.overlay_more_actions, label),
            enabled = enabled, compact = true) { open = true }
        LitePopupMenu(open, { open = false }, actions = true) {
            commands { open = false }
        }
    }
}

@Composable
internal fun MoveActions(index: Int, total: Int, close: () -> Unit, move: (Int) -> Unit) {
    if (index > 0) LiteMenuAction(R.drawable.ic_arrow_up_line, tr(R.string.overlay_up)) {
        close()
        move(index - 1)
    }
    if (index + 1 < total) LiteMenuAction(R.drawable.ic_arrow_down_line, tr(R.string.overlay_down)) {
        close()
        move(index + 1)
    }
}

@Composable
internal fun ProxyCatalog(
    section: OverlaySection, page: OverlayPage?, search: String, locked: Boolean,
    select: (OverlaySection) -> Unit, query: (String) -> Unit, create: () -> Unit, more: () -> Unit,
    open: (OverlayRow) -> Unit, move: (Int, Int) -> Unit
) {
    val group = section == OverlaySection.Group
    val tabs = listOf(OverlaySection.Group, OverlaySection.Chain)
    Spacer(Modifier.height(12.dp))
    LiteSegments(tabs.map { tr(it.label) }, tabs.indexOf(section), enabled = !locked, compact = true,
        icons = listOf(R.drawable.ic_layers to true, R.drawable.ic_link_01 to true)) { select(tabs[it]) }
    if (page?.total == 0 && search.isEmpty()) {
        Column(Modifier.fillMaxWidth().padding(top = 24.dp, bottom = 6.dp),
            horizontalAlignment = Alignment.CenterHorizontally) {
            ProxyGlyph(if (group) R.drawable.ic_layers else R.drawable.ic_link_01)
            Spacer(Modifier.height(10.dp))
            Text(tr(if (group) R.string.overlay_empty_groups else R.string.overlay_empty_chains),
                color = palette.onSurfaceVariant, fontSize = 14.sp)
            Spacer(Modifier.height(10.dp))
            LiteTool(create, enabled = !locked, icon = R.drawable.ic_plus_sign) { Text(tr(section.newTitle())) }
        }
        return
    }
    Spacer(Modifier.height(10.dp))
    LiteField(search, tr(R.string.search), search = true, update = query)
    if (page == null) return
    if (page.rows.isEmpty()) {
        EmptyHint(tr(R.string.no_results), Modifier.fillMaxWidth().padding(vertical = 22.dp))
        return
    }
    Spacer(Modifier.height(6.dp))
    val state = rememberLazyListState()
    LaunchedEffect(section, search) { state.scrollToItem(0) }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val compact = compactProxyRow(maxWidth.value, LocalDensity.current.fontScale)
        LazyColumn(Modifier.fillMaxWidth().heightIn(max = 352.dp).scrollBar(state), state = state) {
            itemsIndexed(page.rows, key = { _, row -> row.index }) { pos, row ->
                if (pos != 0) Box(Modifier.padding(start = 50.dp)) { SettingDivider() }
                ProxySummary(row, group, compact, locked, { open(row) }) {
                    if (page.total > 1 && search.isBlank()) {
                        ProxyActions(row.name, !locked) { close ->
                            LiteMenuAction(R.drawable.ic_pencil, tr(R.string.edit)) {
                                close()
                                open(row)
                            }
                            MoveActions(row.index, page.total, close) { move(row.index, it) }
                        }
                    } else Glyph(R.drawable.ic_arrow_right_01, tint = palette.onSurfaceVariant, size = 16.dp)
                }
            }
            if (page.rows.size < page.count) item {
                LiteTool(more, Modifier.fillMaxWidth(), enabled = !locked) { Text(tr(R.string.mobile_load_more)) }
            }
        }
    }
}

// 扣除图标、行尾按钮和间隙后，窄屏把数量并进副标题，优先留出完整的名称。
internal fun compactProxyRow(widthDp: Float, fontScale: Float) =
    widthDp - 108f < 196f * fontScale.coerceAtLeast(1f)

@Composable
private fun ProxyGlyph(icon: Int) {
    Box(Modifier.size(38.dp).background(palette.primaryContainer, RoundedCornerShape(13.dp)),
        contentAlignment = Alignment.Center) {
        Glyph(icon, tint = palette.onPrimaryContainer, size = 19.dp)
    }
}

@Composable
private fun ProxySummary(
    row: OverlayRow, group: Boolean, compact: Boolean, locked: Boolean, open: () -> Unit, controls: @Composable () -> Unit
) {
    val icon = when {
        !group -> R.drawable.ic_link_01
        row.kind == "url-test" -> R.drawable.ic_flash
        row.kind == "load-balance" -> R.drawable.ic_sorting_05
        row.kind == "fallback" -> R.drawable.ic_activity
        else -> R.drawable.ic_layers
    }
    val count = quantityText(if (group) R.plurals.overlay_nodes_count else R.plurals.overlay_hops, row.size)
    Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).optionHover()
        .clickable(enabled = !locked, role = Role.Button, onClick = open)
        .heightIn(min = 68.dp).padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        ProxyGlyph(icon)
        val detail = when {
            group -> overlayKind(row.kind)
            row.entry.isNotBlank() && row.exit.isNotBlank() -> tr(R.string.overlay_first_last, row.entry, row.exit)
            else -> tr(R.string.overlay_chains)
        }
        val lines = if (compact) 3 else 2
        NodeLabel(row.name, if (compact) "$count · $detail" else detail, Modifier.weight(1f),
            maxLines = lines, detailLines = lines)
        if (!compact) ValueTag(count, TagTone.Muted)
        controls()
    }
}
