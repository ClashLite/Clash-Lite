package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.*
import org.json.JSONObject

private data class FeedRow(
    val kind: String, val name: String, val count: Int, val updated: String, val remote: Boolean
) {
    val key get() = "$kind:$name"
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
    val busy: String = "", val error: String = "", val ticket: Long = 0, val warning: String = ""
)

private suspend fun readFeeds(client: ServiceClient, id: String, pages: Int): FeedList? {
    val rows = mutableListOf<FeedRow>()
    var page: JSONObject? = null
    for (i in 0 until pages) {
        val response = client.request("providers", "id" to id, "offset" to rows.size) ?: return null
        if (response.optBoolean("pending") && response.text("error").isEmpty()) return null
        if (page != null && page.optLong("revision") != response.optLong("revision")) return null
        page = response
        val chunk = response.array("rows").objects()
        for (row in chunk) rows.add(FeedRow(row.text("kind"), row.text("name"),
            row.optInt("count"), row.text("updated"), row.text("vehicle") == "HTTP"))
        if (chunk.isEmpty() || rows.size >= response.optInt("count")) break
    }
    return page?.let {
        FeedList(rows.distinctBy(FeedRow::key), it.optInt("count"), it.optInt("empty"),
            it.text("busy").takeIf(String::isNotBlank)?.let { name -> "${it.text("busy_kind")}:$name" }.orEmpty(),
            it.text("error"), it.optLong("ticket"), it.text("warning"))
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
    val failed = tr(R.string.mobile_read_failed)
    val completed = tr(R.string.mobile_feed_success)
    val stale = tr(R.string.profile_stale)
    LaunchedEffect(client.ready, client.generation, state.phase, id, state.providersRevision, pages, reload) {
        if (!client.ready || id.isBlank() || state.phase != "running") {
            pending = null
            feeds = FeedList()
            opened = false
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
        val current = pending ?: return@LaunchedEffect
        when (current.outcome(next.ticket, next.busy, next.error)) {
            FeedOutcome.Waiting -> return@LaunchedEffect
            FeedOutcome.Stale -> client.problem(stale)
            FeedOutcome.Success -> client.success(completed)
            FeedOutcome.Failure -> client.problem(next.error)
        }
        pending = null
    }
    val problem = feeds.empty > 0 || feeds.error.isNotBlank() || feeds.warning.isNotBlank()
    anchor(if (feeds.count > 0 || problem) ProviderEntry(problem) { opened = true } else null)
    if (!opened) return
    val locked = feeds.busy.isNotEmpty() || pending != null || state.busy
    val title = tr(R.string.mobile_feeds_title) + if (feeds.count > 0) " · ${feeds.count}" else ""
    LiteSheet(title, close = { opened = false }, leading = {
        IconTool(R.drawable.ic_refresh, tr(R.string.refresh), enabled = !locked) {
            client.send("reload_providers", "id" to id) { reload++ }
        }
    }) {
        if (feeds.warning.isNotBlank()) Caption(feeds.warning, palette.error)
        else if (feeds.error.isNotBlank()) Caption(feeds.error, palette.error)
        else if (feeds.empty > 0) Caption(tr(R.string.mobile_feed_problem), palette.onSurfaceVariant)
        if (feeds.rows.isEmpty() && feeds.error.isEmpty() && feeds.warning.isEmpty()) {
            Caption(tr(if (feeds.count == 0) R.string.mobile_none else R.string.mobile_loading))
        }
        LazyColumn(Modifier.fillMaxWidth().heightIn(max = 360.dp)) {
            itemsIndexed(feeds.rows, key = { _, row -> row.key }) { index, row ->
                if (index != 0) SettingDivider()
                FeedItem(row, locked, row.key == (pending?.key ?: feeds.busy)) {
                    if (!locked && pending == null) {
                        val issued = FeedRequest(row.key)
                        pending = issued
                        scope.launch {
                            val receipt = client.request("update_provider", "id" to id, "kind" to row.kind,
                                "name" to row.name)
                            if (pending !== issued) return@launch
                            val ticket = receipt?.optLong("ticket") ?: 0L
                            pending = if (ticket > 0) issued.copy(ticket = ticket) else null
                            if (receipt != null && ticket == 0L) client.problem(failed)
                            reload++
                        }
                    }
                }
            }
            if (feeds.rows.size < feeds.count) item("more") {
                LiteTool({ pages++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
            }
        }
    }
}

@Composable
private fun FeedItem(row: FeedRow, locked: Boolean, updating: Boolean, retry: () -> Unit) {
    val label = tr(if (row.kind == "Proxy") R.string.mobile_feed_proxy else R.string.mobile_feed_rule)
    val empty = row.count == 0 && row.remote
    Row(Modifier.fillMaxWidth().padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(row.name, maxLines = 2, overflow = TextOverflow.Ellipsis, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
            val size = if (empty) tr(R.string.mobile_feed_empty) else row.count.toString()
            Caption("$label · $size", if (empty) palette.error else palette.onSurfaceVariant)
            if (row.updated.isNotBlank()) Caption(row.updated)
        }
        if (updating) CircularProgressIndicator(Modifier.padding(14.dp).size(20.dp), strokeWidth = 2.dp)
        else if (row.remote) IconTool(R.drawable.ic_refresh,
            "${tr(if (empty) R.string.mobile_retry else R.string.refresh)} ${row.name}", !locked, onClick = retry)
    }
}
