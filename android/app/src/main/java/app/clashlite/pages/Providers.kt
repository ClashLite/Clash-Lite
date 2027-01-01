package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.*
import org.json.JSONObject

internal data class FeedRow(
    val kind: String, val name: String, val count: Int, val updated: String, val remote: Boolean,
    val setIndex: Int = -1, val inUse: Boolean = true
) {
    val key get() = "$kind:$name"
    val custom get() = kind == "Rule" && remote && setIndex >= 0
    val empty get() = remote && count == 0
}

// 确认时只接受打开菜单时的那一份列表。来源行号不是自定义规则集的索引。
internal data class FeedRemoval(val row: FeedRow, val version: Long) {
    fun valid(current: Long, rows: List<FeedRow>) = version >= 0 && version == current &&
        row.custom && !row.inUse && rows.any { it.key == row.key && it.custom && !it.inUse && it.setIndex == row.setIndex }
}

internal enum class FeedOutcome { Waiting, Success, Failure, Stale }

internal data class FeedRequest(val key: String, val ticket: Long = 0) {
    fun outcome(receipt: Long, busy: String, error: String): FeedOutcome = when {
        ticket == 0L -> FeedOutcome.Waiting
        receipt != ticket || (busy.isNotEmpty() && busy != key) -> FeedOutcome.Stale
        busy.isNotEmpty() -> FeedOutcome.Waiting
        error.isNotEmpty() -> FeedOutcome.Failure
        else -> FeedOutcome.Success
    }
}

private data class FeedList(
    val rows: List<FeedRow> = emptyList(), val count: Int = 0, val empty: Int = 0,
    val busy: String = "", val error: String = "", val ticket: Long = 0,
    val ruleWarning: Boolean = false, val version: Long = -1
)

private suspend fun readFeeds(client: ServiceClient, id: String, pages: Int): FeedList? {
    val rows = mutableListOf<FeedRow>()
    var page: JSONObject? = null
    for (i in 0 until pages) {
        val response = client.request("providers", "id" to id, "offset" to rows.size) ?: return null
        if (response.optBoolean("pending") && response.text("error").isEmpty()) return null
        if (page != null && (page.optLong("revision") != response.optLong("revision") ||
                page.optLong("version") != response.optLong("version"))) return null
        page = response
        val chunk = response.array("rows").objects()
        for (row in chunk) rows.add(FeedRow(row.text("kind"), row.text("name"),
            row.optInt("count"), row.text("updated"), row.text("vehicle") == "HTTP",
            row.optInt("set_index", -1), row.optBoolean("in_use", true)))
        if (chunk.isEmpty() || rows.size >= response.optInt("count")) break
    }
    return page?.let {
        FeedList(rows.distinctBy(FeedRow::key), it.optInt("count"), it.optInt("empty"),
            it.text("busy").takeIf(String::isNotBlank)?.let { name -> "${it.text("busy_kind")}:$name" }.orEmpty(),
            it.text("error"), it.optLong("ticket"), it.text("warning").isNotBlank(), it.optLong("version", -1))
    }
}

internal class ProviderEntry(val problem: Boolean, val open: () -> Unit)

// 将请求和详情页放在下拉菜单之外。关闭菜单时保留来源状态及正在进行的刷新。
@Composable
internal fun ProviderAccess(client: ServiceClient, anchor: @Composable (ProviderEntry?) -> Unit) {
    val state = client.state
    val id = state.id
    val scope = rememberCoroutineScope()
    var feeds by remember(id, client.generation) { mutableStateOf(FeedList()) }
    var pages by remember(id) { mutableIntStateOf(1) }
    var opened by rememberSaveable(id) { mutableStateOf(false) }
    var pending by remember(id, client.generation) { mutableStateOf<FeedRequest?>(null) }
    var reload by remember(id) { mutableIntStateOf(0) }
    var removal by remember(id, client.generation, state.coreGeneration) { mutableStateOf<FeedRemoval?>(null) }
    val failed = tr(R.string.mobile_read_failed)
    val completed = tr(R.string.mobile_feed_success)
    val stale = tr(R.string.profile_stale)
    LaunchedEffect(client.ready, client.generation, state.phase, id, state.providersRevision,
        state.results, pages, reload) {
        if (!client.ready || id.isBlank() || state.phase != "running") {
            pending = null
            feeds = FeedList()
            opened = false
            removal = null
            return@LaunchedEffect
        }
        val next = readFeeds(client, id, pages)
        if (next == null) {
            // The first lookup starts an asynchronous read. A new revision restarts this effect.
            delay(6000)
            if (pending != null) client.problem(failed)
            feeds = feeds.copy(error = failed, busy = "")
            pending = null
            return@LaunchedEffect
        }
        feeds = next
        if (next.count == 0 && next.error.isEmpty()) opened = false
        val current = pending ?: return@LaunchedEffect
        when (current.outcome(next.ticket, next.busy, next.error)) {
            FeedOutcome.Waiting -> return@LaunchedEffect
            FeedOutcome.Stale -> client.problem(stale)
            FeedOutcome.Success -> client.success(completed)
            FeedOutcome.Failure -> client.problem(next.error)
        }
        pending = null
    }
    val problem = feeds.empty > 0 || feeds.error.isNotBlank() || feeds.ruleWarning
    anchor(if (feeds.count > 0 || problem) ProviderEntry(problem) { opened = true } else null)
    if (!opened) return
    val locked = feeds.busy.isNotEmpty() || pending != null || state.busy || !client.ready
    val used = tr(R.string.overlay_used)
    fun refresh(row: FeedRow) {
        if (locked || pending != null) return
        val issued = FeedRequest(row.key)
        pending = issued
        scope.launch {
            val receipt = client.request("update_provider", "id" to id, "kind" to row.kind, "name" to row.name)
            if (pending !== issued) return@launch
            val ticket = receipt?.optLong("ticket") ?: 0L
            pending = if (ticket > 0) issued.copy(ticket = ticket) else null
            if (receipt != null && ticket == 0L) client.problem(failed)
            reload++
        }
    }
    LiteSheet(tr(R.string.mobile_feeds_title), close = { opened = false; removal = null },
        scrollBody = false, leading = {
            if (feeds.count > 1 || feeds.error.isNotBlank() || feeds.rows.singleOrNull()?.remote == false) {
                IconTool(R.drawable.ic_refresh, tr(R.string.mobile_feed_reload), enabled = !locked) {
                    client.send("reload_providers", "id" to id) { reload++ }
                }
            }
        }) {
        val scroll = rememberLazyListState()
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            val compact = compactProxyRow(maxWidth.value, LocalDensity.current.fontScale)
            LazyColumn(Modifier.fillMaxWidth().heightIn(max = 360.dp).scrollBar(scroll), state = scroll,
                contentPadding = PaddingValues(vertical = 6.dp)) {
                if (feeds.error.isNotBlank()) item("error") {
                    Caption(feeds.error, palette.error)
                }
                if (feeds.rows.isEmpty() && feeds.error.isEmpty()) item("empty") {
                    EmptyHint(tr(if (feeds.count == 0) R.string.mobile_none else R.string.mobile_loading),
                        Modifier.fillMaxWidth().padding(vertical = 16.dp))
                }
                itemsIndexed(feeds.rows, key = { _, row -> row.key }) { index, row ->
                    if (index != 0) Box(Modifier.padding(start = 48.dp)) { SettingDivider() }
                    FeedItem(row, compact, locked, row.key == (pending?.key ?: feeds.busy), { refresh(row) }) {
                        if (row.inUse) client.problem(used)
                        else removal = FeedRemoval(row, feeds.version)
                    }
                }
                if (feeds.rows.size < feeds.count) item("more") {
                    LiteTool({ pages++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
                }
                if (feeds.empty > 0 || feeds.ruleWarning) item("warning") {
                    Caption(tr(if (feeds.ruleWarning) R.string.mobile_feed_risk else R.string.mobile_feed_problem))
                }
            }
        }
    }
    removal?.let { target ->
        FeedRemovalDialog(client, target, feeds, locked, cancel = { removal = null }) {
            removal = null
            pages = 1
            client.send("reload_providers", "id" to id) { reload++ }
        }
    }
}

@Composable
private fun FeedRemovalDialog(
    client: ServiceClient, target: FeedRemoval, feeds: FeedList, locked: Boolean,
    cancel: () -> Unit, done: () -> Unit
) {
    val save = rememberRouteSave(client, target.version, done)
    val valid = save.current && target.valid(feeds.version, feeds.rows)
    val stale = tr(R.string.profile_stale)
    LaunchedEffect(valid, save.pending) {
        if (!valid && !save.pending) {
            cancel()
            client.problem(stale)
        }
    }
    fun dismiss() { if (!save.pending) cancel() }
    LiteDialog(tr(R.string.mobile_feed_delete), ::dismiss, secure = true) {
        Text(tr(R.string.mobile_feed_confirm, target.row.name))
        ConfirmActions(tr(R.string.cancel), tr(R.string.remove), ::dismiss,
            enabled = valid && !locked && !save.pending) {
            save.submit("overlay", "change" to overlayRemoval(OverlaySection.Set, target.row.setIndex))
        }
    }
}

@Composable
private fun FeedItem(
    row: FeedRow, compact: Boolean, locked: Boolean, updating: Boolean, retry: () -> Unit, remove: () -> Unit
) {
    val proxy = row.kind == "Proxy"
    val label = tr(when {
        proxy -> R.string.mobile_feed_proxy
        row.custom -> R.string.mobile_feed_custom
        else -> R.string.mobile_feed_rule
    })
    val count = quantityText(if (proxy) R.plurals.mobile_count else R.plurals.mobile_feed_rules, row.count)
    val action = tr(if (row.empty) R.string.mobile_retry else R.string.refresh)
    val detail = if (row.updated.isBlank()) label else "$label · ${row.updated}"
    Row(Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        ProxyGlyph(if (proxy) R.drawable.ic_rss else R.drawable.ic_filter)
        NodeLabel(row.name, if (compact) "$count · $detail" else detail, Modifier.weight(1f),
            detailLines = if (compact) 3 else 2)
        if (!compact) ValueTag(count, if (row.empty) TagTone.Pending else TagTone.Muted)
        if (row.custom && !updating) {
            ProxyActions(row.name, !locked) {
                listOf(
                    ActionItem(R.drawable.ic_refresh, action, dividerAfter = true) { retry() },
                    ActionItem(R.drawable.ic_delete_02, tr(R.string.remove), danger = true) { remove() }
                )
            }
        } else if (row.remote) {
            IconTool(R.drawable.ic_refresh, "$action ${row.name}", enabled = !locked,
                compact = true, loading = updating, onClick = retry)
        }
    }
}
