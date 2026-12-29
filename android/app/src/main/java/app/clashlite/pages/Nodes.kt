package app.clashlite.pages

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.*
import org.json.JSONObject
import androidx.compose.foundation.lazy.grid.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import app.clashlite.home.ModeChooser
import app.clashlite.home.countryFlag

private data class Server(val name: String, val kind: String, val ms: Int, val selected: Boolean, val region: String)
private data class Group(val name: String, val kind: String)
private data class Members(
    val groups: List<Group>, val group: String, val current: String, val exit: String, val selectable: Boolean,
    val rows: List<Server>, val count: Int, val empty: Boolean
)

@Composable
private fun groupType(kind: String) = when (kind) {
    "Selector" -> tr(R.string.manual)
    "URLTest" -> tr(R.string.auto)
    "LoadBalance" -> tr(R.string.balance)
    "Fallback" -> tr(R.string.mobile_fallback)
    else -> kind
}

private suspend fun readMembers(
    client: ServiceClient, group: String, text: String, pages: Int,
    sorted: Boolean = false, hidden: Boolean = false, pinned: Boolean = false
): Members? {
    val rows = mutableListOf<Server>()
    var result: JSONObject? = null
    for (i in 0 until pages) {
        val current = client.request("nodes", "group" to group, "search" to text,
            "offset" to rows.size, "sort" to sorted, "hide" to hidden, "pinned" to pinned) ?: break
        result = current
        val chunk = current.array("rows").objects()
        for (row in chunk) rows.add(Server(row.text("name"), row.text("kind"),
            row.optInt("delay", -1), row.optBoolean("selected"), row.text("region")))
        if (chunk.isEmpty() || rows.size >= current.getInt("count")) break
    }
    return result?.let { page ->
        Members(page.array("groups").objects().map { Group(it.text("name"), it.text("kind")) },
            page.text("group"), page.text("current"), page.text("exit"), page.optBoolean("selectable"),
            rows.distinctBy(Server::name), page.optInt("count"), page.optBoolean("empty"))
    }
}

@Composable
internal fun Nodes(client: ServiceClient, bottom: Dp, go: (Page) -> Unit) {
    val state = client.state
    var search by rememberSaveable { mutableStateOf(false) }
    var text by rememberSaveable { mutableStateOf("") }
    var sorted by rememberSaveable { mutableStateOf(false) }
    var hidden by rememberSaveable { mutableStateOf(false) }
    var columns by rememberSaveable { mutableStateOf(false) }
    var group by rememberSaveable(state.id, state.mode) { mutableStateOf("") }
    val ready = state.phase == "running"
    var data by remember(state.id, state.mode, ready) { mutableStateOf<Members?>(null) }
    var pages by remember(state.id, group, sorted, hidden, text) { mutableIntStateOf(1) }
    val scroll = rememberLazyGridState()
    val active = data
    fun closeSearch() { search = false; text = "" }
    BackHandler(search) { closeSearch() }
    LaunchedEffect(group, sorted, hidden, text, state.id, state.mode) {
        scroll.scrollToItem(0)
    }
    LaunchedEffect(client.ready, ready, group, state.revision, state.mode, state.id, text, pages, hidden, sorted) {
        if (!client.ready || !ready) return@LaunchedEffect
        if (text.isNotEmpty()) delay(140)
        data = readMembers(client, group, text, pages, sorted, hidden)
    }
    PageHeader(Page.Nodes) {
        if (ready && active != null && active.groups.isNotEmpty()) {
            IconTool(if (columns) R.drawable.ic_list else R.drawable.ic_grid,
                tr(if (columns) R.string.mobile_single else R.string.mobile_grid)) { columns = !columns }
            IconTool(if (search) R.drawable.ic_cancel_01 else R.drawable.ic_search_01, tr(R.string.search)) {
                if (search) closeSearch() else search = true
            }
            PingButton(client, active.group.takeUnless { active.empty }.orEmpty())
        }
    }
    when {
        state.id.isEmpty() -> NoProfile(bottom, go)
        !ready -> EmptyHint(tr(if (state.phase == "starting") R.string.mobile_loading else R.string.mobile_start_needed),
            Modifier.fillMaxSize().padding(bottom = bottom)) {
            if (state.phase == "idle") LiteAction({ client.send("refresh") }, enabled = !state.busy) {
                Text(tr(R.string.mobile_startcore))
            }
        }
        active == null || active.groups.isEmpty() -> {
            ModeChooser(client)
            ProviderButton(client)
            EmptyHint(tr(if (active == null) R.string.mobile_loading else R.string.mobile_no_node),
                Modifier.fillMaxSize().padding(bottom = bottom)) {
                LiteTool({ client.send("refresh") }) { Text(tr(R.string.refresh)) }
            }
        }
        else -> {
            val groups = active.groups
            val selected = groups.indexOfFirst { it.name == active.group }.coerceAtLeast(0)
            Column(Modifier.fillMaxSize().padding(bottom = bottom)) {
                Spacer(Modifier.height(6.dp))
                if (search) LiteField(text, tr(R.string.search), search = true, onCanvas = true) { text = it }
                else ScrollableSegments(groups.map(Group::name), selected, onCanvas = true) {
                    if (it != selected) group = groups[it].name
                }
                Row(Modifier.fillMaxWidth().padding(vertical = 5.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(groupType(groups[selected].kind), Modifier.weight(1f), color = palette.onSurfaceVariant,
                        fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    ProviderButton(client)
                    IconToggleTool(sorted, R.drawable.ic_sorting_05, tr(R.string.sort)) { sorted = it }
                    IconToggleTool(hidden, R.drawable.ic_filter, tr(R.string.hide)) { hidden = it }
                }
                if (active.rows.isEmpty()) EmptyHint(tr(if (active.empty) R.string.mobile_group_empty else R.string.mobile_none),
                    Modifier.weight(1f))
                else LazyVerticalGrid(GridCells.Fixed(if (columns) 2 else 1), Modifier.weight(1f),
                    state = scroll, verticalArrangement = Arrangement.spacedBy(9.dp),
                    horizontalArrangement = Arrangement.spacedBy(9.dp), contentPadding = PaddingValues(bottom = 8.dp)) {
                    items(active.rows, key = Server::name) { item ->
                        NodeCard(client, item, active, columns)
                    }
                    if (active.count > active.rows.size) item(span = { GridItemSpan(maxLineSpan) }) {
                        LiteTool({ pages++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
                    }
                }
                HorizontalDivider(color = palette.outlineVariant)
                Row(Modifier.padding(top = 10.dp).heightIn(min = 28.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(tr(R.string.mobile_current) + "  " + active.exit.ifEmpty { "—" },
                        Modifier.weight(1f), maxLines = 1, fontSize = 13.sp, overflow = TextOverflow.Ellipsis)
                    Spacer(Modifier.width(8.dp))
                    Caption("${active.rows.size}/${active.count}")
                }
            }
        }
    }
}

@Composable
internal fun PingButton(client: ServiceClient, group: String) {
    val testing = client.state.testing
    LiteTool({ if (testing) client.send("cancel_delay") else client.send("delay", "group" to group) },
        enabled = !client.state.busy && (testing || group.isNotEmpty()), tone = Tone.Accent,
        icon = if (testing) null else R.drawable.ic_flash) {
        if (testing) CircularProgressIndicator(Modifier.size(16.dp), color = LocalContentColor.current, strokeWidth = 2.dp)
        Text(tr(if (testing) R.string.cancel else R.string.ping))
    }
}

private fun displayName(node: Server): String {
    val flag = countryFlag(node.region)
    return if (flag.isBlank() || flag in node.name) node.name else "$flag  ${node.name}"
}

@Composable
private fun NodeCard(client: ServiceClient, node: Server, data: Members, compact: Boolean) {
    val state = client.state
    val canChange = data.selectable && !node.selected && !state.busy
    val clickable = Modifier.clip(panelShape).clickable(enabled = canChange) {
        client.send("select", "group" to data.group, "node" to node.name)
    }
    Panel(clickable, highlighted = node.selected, contentPadding = PaddingValues(horizontal = 13.dp, vertical = 9.dp)) {
        val speed: @Composable () -> Unit = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                DelayLabel(node.ms)
                if (state.testingNode == node.name) CircularProgressIndicator(Modifier.padding(10.dp).size(18.dp), strokeWidth = 2.dp)
                else IconTool(R.drawable.ic_flash, tr(R.string.ping), !state.testing && !state.busy) {
                    client.send("delay_node", "node" to node.name)
                }
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (node.selected) {
                Glyph(R.drawable.ic_tick_02, size = 16.dp, tint = palette.primary)
                Spacer(Modifier.width(6.dp))
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(displayName(node), fontSize = 15.sp, lineHeight = 20.sp, fontWeight = FontWeight.SemiBold,
                    maxLines = 2, overflow = TextOverflow.Ellipsis)
                if (node.kind.isNotBlank()) Caption(groupType(node.kind))
            }
            if (!compact) speed()
        }
        if (compact) Box(Modifier.align(Alignment.End)) { speed() }
    }
}

@Composable
fun DelayLabel(ms: Int) {
    Text(
        if (ms < 0) "—" else if (ms > 0) "$ms ms" else tr(R.string.timeout),
        fontSize = 13.sp,
        lineHeight = 18.sp,
        fontWeight = if (ms > 0) FontWeight.SemiBold else FontWeight.Medium,
        color = palette.latencyColor(ms),
        maxLines = 1,
        style = LocalTextStyle.current.copy(fontFeatureSettings = "tnum")
    )
}

@Composable
internal fun QuickNodes(client: ServiceClient, close: () -> Unit, manage: () -> Unit) {
    val state = client.state
    var query by remember { mutableStateOf("") }
    var group by remember { mutableStateOf(state.group) }
    var target by remember { mutableStateOf<String?>(null) }
    var data by remember(group) { mutableStateOf<Members?>(null) }
    var pages by remember(group, query) { mutableIntStateOf(1) }
    val scroll = rememberLazyListState()
    val context = LocalContext.current
    LaunchedEffect(group, query) { scroll.scrollToItem(0) }
    LaunchedEffect(client.ready, state.revision, group, query, pages) {
        if (!client.ready || state.phase != "running") return@LaunchedEffect
        if (query.isNotBlank()) delay(140)
        val next = readMembers(client, group, query, pages, pinned = true)
        data = next
        if (target != null && target == next?.current) {
            client.success(context.getString(R.string.mobile_node_changed))
            close()
        }
    }
    LaunchedEffect(target) {
        if (target == null) return@LaunchedEffect
        delay(5500)
        target = null
        client.problem(context.getString(R.string.mobile_timeout))
    }
    val page = data
    Panel(Modifier.fillMaxWidth(), contentPadding = PaddingValues(12.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) { LiteField(query, tr(R.string.search), search = true) { query = it } }
            IconTool(R.drawable.ic_sliders_horizontal, tr(R.string.nodes), onClick = manage)
        }
        Spacer(Modifier.height(10.dp))
        if (state.mode == "direct") {
            ModeChooser(client)
            return@Panel
        }
        if (page == null) {
            EmptyHint(tr(R.string.mobile_loading))
            return@Panel
        }
        if (page.groups.size > 1) {
            ScrollableSegments(page.groups.map(Group::name), page.groups.indexOfFirst { it.name == page.group }.coerceAtLeast(0)) {
                if (target == null) group = page.groups[it].name
            }
            Spacer(Modifier.height(10.dp))
        }
        if (page.rows.isEmpty()) {
            EmptyHint(tr(if (page.empty) R.string.mobile_group_empty else R.string.mobile_none))
            return@Panel
        }
        if (!page.selectable) Caption(groupType(page.groups.firstOrNull { it.name == page.group }?.kind.orEmpty()))
        LazyColumn(Modifier.fillMaxWidth().heightIn(max = 340.dp), state = scroll,
            verticalArrangement = Arrangement.spacedBy(4.dp)) {
            items(page.rows, key = Server::name) { node ->
                val enabled = node.selected || (page.selectable && !state.busy && target == null)
                Row(Modifier.fillMaxWidth().clip(panelShape)
                    .background(if (node.selected) palette.primary.copy(.11f) else palette.surfaceContainerLow)
                    .clickable(enabled = enabled) {
                        if (node.selected) close()
                        else client.send("select", "group" to page.group, "node" to node.name) {
                            target = node.name
                        }
                    }.heightIn(min = 52.dp).padding(vertical = 10.dp, horizontal = 12.dp),
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (node.selected) Glyph(R.drawable.ic_tick_02, size = 16.dp, tint = palette.primary)
                    Text(displayName(node), Modifier.weight(1f), maxLines = 2, overflow = TextOverflow.Ellipsis,
                        fontSize = 15.sp, lineHeight = 20.sp, fontWeight = FontWeight.Medium)
                    if (target == node.name) CircularProgressIndicator(Modifier.size(15.dp), strokeWidth = 2.dp)
                    else DelayLabel(node.ms)
                }
            }
            if (page.rows.size < page.count) item(0) {
                LiteTool({ pages++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
            }
        }
    }
}
