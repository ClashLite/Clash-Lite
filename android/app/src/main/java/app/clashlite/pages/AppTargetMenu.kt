package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.delay

internal data class AppSelection(val name: String, val target: String?, val version: Long)

private data class AppAccess(val editable: Boolean, val warning: String)

// 只取下一屏需要的节点。筛选不完整的订阅时，搜索交由 Rust 处理。
internal const val TARGETS_PER_PAGE = 48

internal fun Targets.appPage(query: String, offset: Int): Targets? {
    val complete = count == rows.size
    if (!complete && (query.isNotEmpty() || offset >= rows.size)) return null
    val matched = if (query.isEmpty()) rows else rows.filter { it.contains(query, ignoreCase = true) }
    return Targets(matched.drop(offset).take(TARGETS_PER_PAGE), if (complete) matched.size else count)
}

@Composable
internal fun BoxScope.AppTargetMenu(
    client: ServiceClient, choice: AppSelection, targets: Targets, close: () -> Unit, select: (String?) -> Unit
) {
    var retry by remember { mutableIntStateOf(0) }
    var access by remember(choice, retry) { mutableStateOf<AppAccess?>(null) }
    var failed by remember(choice, retry) { mutableStateOf(false) }
    LaunchedEffect(choice, retry) {
        if (!supportsAppRoutes) {
            access = AppAccess(false, "")
            return@LaunchedEffect
        }
        val check = client.request("app_status", "package" to choice.name)
        if (check == null) failed = true
        else access = AppAccess(check.optBoolean("editable"), check.text("warning"))
    }
    SelectDropdown(close) {
        val status = access
        when {
            failed -> LiteMenuAction(R.drawable.ic_refresh, tr(R.string.mobile_retry)) { retry++ }
            status == null -> LinearProgressIndicator(Modifier.fillMaxWidth())
            !status.editable -> MenuNote(tr(if (supportsAppRoutes) R.string.mobile_owner_required else R.string.mobile_owner_unavailable))
            else -> {
                var search by remember { mutableStateOf("") }
                Box(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 2.dp)) {
                    LiteField(search, tr(R.string.zen_find_node), search = true) { search = it }
                }
                val query = search.trim()
                key(choice, targets, query) {
                    TargetList(client, targets, query, choice.target, status.warning.isNotBlank(), close, select)
                }
            }
        }
        // 已卸载、共享 UID 和低版本系统均能清除旧指派，不能新增指派。
        if (choice.target != null && (failed || status?.editable == false)) {
            LiteMenuAction(R.drawable.ic_delete_02, tr(R.string.mobile_clear_app_route)) { select(null) }
        }
    }
}

@Composable
private fun MenuNote(text: String) {
    Box(Modifier.width(248.dp).padding(horizontal = 14.dp, vertical = 8.dp)) { Caption(text) }
}

@Composable
private fun ColumnScope.TargetList(
    client: ServiceClient, targets: Targets, query: String, current: String?, bypass: Boolean,
    close: () -> Unit, select: (String?) -> Unit
) {
    val list = rememberLazyListState()
    val id = client.state.id
    var data by remember { mutableStateOf(targets.appPage(query, 0)) }
    var failed by remember { mutableStateOf(false) }
    val extra = listOf("DIRECT", "REJECT").filter {
        it.contains(query, true) || targetLabel(it).contains(query, true)
    }
    val rows = data?.rows.orEmpty()
    val more = data == null || rows.size < (data?.count ?: 0)
    LazyColumn(Modifier.fillMaxWidth().weight(1f, fill = false).scrollBar(list),
        state = list, contentPadding = PaddingValues(end = 4.dp, top = 2.dp)) {
        if (bypass && query.isEmpty()) item { MenuNote(tr(R.string.mobile_route_bypass)) }
        if (query.isEmpty() && current != null) item {
            LiteMenuAction(R.drawable.ic_delete_02, tr(R.string.mobile_clear_app_route)) { select(null) }
            LiteMenuDivider()
        }
        items(extra + rows, key = { it }) { name ->
            LiteMenuOption(targetLabel(name), current == name, maxLines = 1) {
                if (current == name) close() else select(name)
            }
        }
        if (more) item {
            if (failed) LiteMenuAction(R.drawable.ic_refresh, tr(R.string.mobile_retry)) { failed = false }
            else {
                LinearProgressIndicator(Modifier.fillMaxWidth())
                LaunchedEffect(rows.size) {
                    val offset = rows.size
                    if (offset == 0) delay(160)
                    val next = targets.appPage(query, offset) ?: client.request("targets", "id" to id,
                        "search" to query, "offset" to offset)?.let {
                        Targets(it.array("rows").strings().take(TARGETS_PER_PAGE), it.getInt("count"))
                    }
                    val combined = next?.let { rows + it.rows }
                    // 订阅在翻页中发生变化时拒绝重复条目，原规则版本仍由服务校验。
                    if (next == null || combined == null || next.count < combined.size ||
                        (next.count > offset && next.rows.isEmpty()) ||
                        combined.distinct().size != combined.size) failed = true
                    else data = Targets(combined, next.count)
                }
            }
        } else if (extra.isEmpty() && rows.isEmpty()) item { MenuNote(tr(R.string.no_results)) }
        if (targets.count == 0 && client.state.phase == "idle") item {
            LiteMenuAction(R.drawable.ic_refresh, tr(R.string.mobile_startcore)) {
                close()
                client.send("refresh")
            }
        }
    }
}
