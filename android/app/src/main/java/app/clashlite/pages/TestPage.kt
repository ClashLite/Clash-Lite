package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.delay
import org.json.JSONObject

// 仅匹配共享服务提供的测速目标 ID 和固定站点域名，不依赖行号、本地化名称或用户流量。
internal fun probeMark(id: String): ChoiceMark.Icon? = when (id) {
    "google", "www.google.com" -> ChoiceMark.Icon(R.drawable.mark_google)
    "cloudflare", "cloudflare.com" -> ChoiceMark.Icon(R.drawable.mark_cloudflare)
    "apple", "www.apple.com" -> ChoiceMark.Icon(R.drawable.mark_apple, monochrome = true)
    "microsoft", "www.microsoft.com" -> ChoiceMark.Icon(R.drawable.mark_microsoft)
    "github.com" -> ChoiceMark.Icon(R.drawable.mark_github, monochrome = true)
    "www.youtube.com" -> ChoiceMark.Icon(R.drawable.mark_youtube)
    "x.com" -> ChoiceMark.Icon(R.drawable.mark_x, monochrome = true)
    "chatgpt.com" -> ChoiceMark.Icon(R.drawable.mark_chatgpt, monochrome = true)
    "gemini.google.com" -> ChoiceMark.Icon(R.drawable.mark_gemini)
    else -> null
}

@Composable
internal fun TestPage(client: ServiceClient, bottom: Dp) {
    val state = client.state
    // 仅在当前测试页保留测速选择，不写入代理分组，也不将节点名保存进 Activity 状态。
    var target by remember(client.generation, state.id, state.mode, state.group) { mutableStateOf<String?>(null) }
    val options by produceState<JSONObject?>(null, client.ready, client.generation) {
        value = if (client.ready) client.request("probe_options") else null
    }
    val tools = rememberNetworkTools(client)
    val diagnose = rememberDiagnosis(client, tools.network)
    val browserCheck = rememberBrowserCheck(client)
    Feed(bottom, fadeTop = true) {
        // Inserting an item above the first visible key makes LazyColumn keep
        // the status card at the top, hiding the probe options on first entry.
        item("probe-options") {
            options?.let { ProbeOptions(client, it) } ?: Spacer(Modifier.height(1.dp))
        }
        item("check") {
            SectionPanel(R.drawable.ic_activity, tr(R.string.mobile_status)) {
                SettingRow(tr(R.string.mobile_engine)) {
                    if (state.phase == "idle" && state.id.isNotEmpty()) {
                        LiteTool({ client.send("refresh") }, enabled = client.ready && state.canStartCore) {
                            Text(tr(R.string.mobile_startcore))
                        }
                    } else CoreStateTag(state)
                }
                SettingDivider()
                SettingRow(tr(R.string.vpn)) {
                    VpnStateTag(state)
                }
                if (state.port != 0) {
                    SettingDivider()
                    SettingRow(tr(R.string.pref_port)) { ValueTag(state.port.toString()) }
                }
                SettingDivider()
                SettingAction(tr(R.string.diagnosis_title), tr(R.string.diagnosis_action),
                    detail = tr(R.string.diagnosis_hint), enabled = diagnose != null) { diagnose?.invoke() }
            }
        }
        if (state.phase == "running" && state.group.isNotEmpty()) item("ping") {
            key(client.generation, state.id, state.mode, state.group) {
                GroupProbe(client, state.group, target) { target = it }
            }
        }
        item("sites") { SiteChecks(client, tools) }
        if (state.phase == "running" && state.group.isNotEmpty()) {
            item("bandwidth") { BandwidthPanel(client, tools) }
        }
        item("streaming") { MediaChecks(client, tools) }
        item("browser-check") {
            Panel {
                SettingAction(tr(R.string.browser_check_title), tr(R.string.browser_check_action),
                    detail = tr(R.string.browser_check_detail), enabled = browserCheck != null) { browserCheck?.invoke() }
            }
        }
    }
}

@Composable
private fun ProbeOptions(client: ServiceClient, data: JSONObject) {
    val state = client.state
    val targets = data.array("targets")
    val ids = List(targets.length()) { targets.getJSONArray(it).getString(0) }
    val names = List(targets.length()) { targets.getJSONArray(it).getString(1) }
    val timeouts = data.array("timeouts")
    val delays = List(timeouts.length()) { timeouts.getInt(it) }
    val enabled = client.ready && !state.testing && !state.bandwidth && !state.busy
    Panel(contentPadding = SettingInsets) {
        SettingSelect(tr(R.string.mobile_probe), names, ids.indexOf(state.probe),
            enabled = enabled, marks = ids.map(::probeMark)) {
            client.send("probe", "target" to ids[it], "timeout" to state.timeout)
        }
        SettingDivider()
        SettingSelect(tr(R.string.mobile_probe_timeout), delays.map { "$it ms" }, delays.indexOf(state.timeout),
            enabled = enabled) {
            client.send("probe", "target" to state.probe, "timeout" to delays[it])
        }
    }
}

// 组内测速结果按延迟排序，单测目标可能落在首页之外。按名称检索后仍须精确匹配。
internal suspend fun findProbeNode(first: Members, name: String, lookup: suspend (Int) -> Members?): Server? {
    first.rows.firstOrNull { it.name == name }?.let { return it }
    if (first.count <= first.rows.size) return null
    var offset = 0
    while (true) {
        val page = lookup(offset) ?: return null
        if (page.group != first.group || page.revision != first.revision || page.rows.isEmpty()) return null
        page.rows.firstOrNull { it.name == name }?.let { return it }
        offset += page.rows.size
        if (offset >= page.count) return null
    }
}

@Composable
private fun GroupProbe(client: ServiceClient, group: String, target: String?, choose: (String?) -> Unit) {
    val state = client.state
    var members by remember { mutableStateOf<Members?>(null) }
    var single by remember(target) { mutableStateOf<Server?>(null) }
    var loading by remember(target) { mutableStateOf(true) }
    LaunchedEffect(client.generation, client.ready, state.revision, state.testing, target, group) {
        if (!client.ready) return@LaunchedEffect
        val fresh = readMembers(client, group, "", 1, sorted = true)?.takeIf { it.group == group }
        single = if (target != null && fresh != null) findProbeNode(fresh, target) { offset ->
            readMembers(client, group, target, 1, offset = offset)
        } else null
        members = fresh
        loading = false
    }
    val page = members
    val available = page != null && page.rows.isNotEmpty() && (target == null || single != null)
    SectionPanel(R.drawable.ic_layers, tr(R.string.mobile_test_group),
        action = { PingButton(client, if (available) group else "", target, requireVpn = false) }) {
        if (page == null || page.rows.isEmpty()) {
            SettingRow(tr(R.string.mobile_test_node), group) {
                Caption(tr(if (loading) R.string.mobile_loading else R.string.mobile_no_node))
            }
            return@SectionPanel
        }
        ProbeChoice(client, page, target, choose)
        if (target != null) {
            SettingDivider()
            SettingRow(tr(R.string.mobile_test_latency)) {
                val result = single
                when {
                    state.testingNode == target -> CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                    result != null -> DelayLabel(result.ms)
                    else -> Caption(tr(if (loading) R.string.mobile_loading else R.string.mobile_no_node))
                }
            }
        } else for (node in page.rows.asSequence().filter { it.ms >= 0 }.take(8)) {
            SettingDivider()
            SettingRow(node.name) { DelayLabel(node.ms) }
        }
    }
}

@Composable
private fun ProbeChoice(client: ServiceClient, page: Members, target: String?, choose: (String?) -> Unit) {
    val title = tr(R.string.mobile_test_node)
    val all = tr(R.string.mobile_test_all)
    val enabled = client.ready && !client.state.testing && !client.state.bandwidth && !client.state.busy
    if (page.count <= 8 && (target == null || page.rows.any { it.name == target })) {
        val names = page.rows.map(Server::name)
        SettingSelect(title, listOf(all) + names, if (target == null) 0 else names.indexOf(target) + 1,
            enabled, detail = page.group) { choose(names.getOrNull(it - 1)) }
        return
    }
    var open by remember(enabled) { mutableStateOf(false) }
    SettingRow(title, page.group) {
        SelectTrigger(target ?: all, open, enabled = enabled, maxLines = 1) { open = true }
    }
    if (!open) return
    LiteDialog(title, { open = false }, tr(R.string.cancel), secure = true) {
        var query by remember { mutableStateOf("") }
        LiteField(query, tr(R.string.zen_find_node), search = true) { query = it }
        val text = query.trim()
        key(text, page.group, page.revision) {
            var data by remember { mutableStateOf(if (text.isEmpty()) page else null) }
            var loading by remember { mutableStateOf(text.isNotEmpty()) }
            LaunchedEffect(loading) {
                if (!loading) return@LaunchedEffect
                val previous = data
                if (previous == null) delay(140)
                val result = readMembers(client, page.group, text, 1, sorted = true, offset = previous?.rows?.size ?: 0)
                if (result != null && result.group == page.group && result.revision == page.revision) {
                    data = if (previous == null) result else if (previous.sameListing(result)) {
                        previous.copy(rows = previous.rows + result.rows)
                    } else previous
                }
                loading = false
            }
            val rows = data?.rows.orEmpty()
            LazyColumn(Modifier.fillMaxWidth().heightIn(max = 340.dp)) {
                if (text.isEmpty()) item(-1) {
                    LiteMenuOption(all, target == null) { open = false; choose(null) }
                }
                items(rows, key = Server::name) { node ->
                    LiteMenuOption(node.name, node.name == target, maxLines = 1,
                        trailing = if (node.ms >= 0) ({ DelayLabel(node.ms) }) else null) {
                        open = false
                        choose(node.name)
                    }
                }
                if (loading) item(-2) { LinearProgressIndicator(Modifier.fillMaxWidth()) }
                else if (rows.isEmpty()) item(-3) { Caption(tr(R.string.no_results)) }
                else if (rows.size < (data?.count ?: 0)) item(-4) {
                    LiteTool({ loading = true }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
                }
            }
        }
    }
}
