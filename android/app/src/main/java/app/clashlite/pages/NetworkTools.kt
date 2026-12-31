package app.clashlite.pages

import androidx.compose.runtime.*
import app.clashlite.android.*
import kotlinx.coroutines.*
import org.json.JSONArray
import org.json.JSONObject

// 只记住本次进入测试页的选择，离开后恢复跟随连接，避免下次误用直连。
internal enum class SiteRoute(val wire: String) { Auto("auto"), Direct("direct"), Proxy("proxy") }

internal data class SiteCheck(
    val index: Int, val name: String, val media: Boolean, val busy: Boolean,
    val code: Int, val ms: Int, val label: String, val error: String, val host: String = "",
) {
    val failed get() = !busy && (code >= 400 || error.isNotBlank())
    fun visibleOn(sameRoute: Boolean) = if (sameRoute || media) this
        else copy(busy = false, code = 0, ms = -1, label = "", error = "")

    companion object {
        fun read(row: JSONObject): SiteCheck {
            val result = row.optJSONObject("result")
            return SiteCheck(row.getInt("index"), row.text("name"), row.optBoolean("media"),
                row.optBoolean("busy"), result?.optInt("code") ?: 0, result?.optInt("ms") ?: -1,
                result?.text("label").orEmpty(), result?.text("error").orEmpty(), row.text("host"))
        }
    }
}

internal fun List<SiteCheck>.retryIds() = filter { !it.media && it.failed }.map(SiteCheck::index)

// 页大小同时受行数和 IPC 字节上限约束，不能用页码乘固定条数。
internal data class ResultWindow(val steps: List<Int> = listOf(0)) {
    val offset get() = steps.last()
    fun previous() = if (steps.size > 1) ResultWindow(steps.dropLast(1)) else this
    fun next(shown: Int, total: Int) = if (shown in 1 until (total - offset)) {
        ResultWindow(steps + (offset + shown))
    } else this
}

// 同名订阅、同秒重启也可能换掉整组节点。收到新报告前先隐藏旧确认框和图表。
internal fun Overview.ownsDownload(profile: String, core: Long, target: String, route: String) =
    phase == "running" && core > 0 && core == coreGeneration && profile == id &&
        target.isNotEmpty() && target == group && route == mode

internal class NetworkTools(private val client: ServiceClient, private val scope: CoroutineScope) {
    private val generation = client.generation
    var network by mutableLongStateOf(0L)
    var checks by mutableStateOf<JSONObject?>(null)
    var bandwidth by mutableStateOf<JSONObject?>(null)
    var loading by mutableStateOf(false)
    var refresh by mutableIntStateOf(0)
    var page by mutableStateOf(ResultWindow())
    var route by mutableStateOf(SiteRoute.Auto)
        private set
    val routeReady get() = checks?.text("route") == route.wire
    val rows get() = checks?.array("rows")?.objects()?.map { SiteCheck.read(it).visibleOn(routeReady) }.orEmpty()
    val checking get() = checks?.optBoolean("busy") == true
    private var transfer = false

    private fun command(block: suspend () -> Unit) {
        if (loading || !client.ready) return
        loading = true
        scope.launch {
            try { block() } finally { loading = false; refresh++ }
        }
    }

    fun chooseRoute(choice: SiteRoute) {
        if (!loading && !checking && client.ready && !client.state.bandwidth) route = choice
    }

    fun check(ids: List<Int>) = command {
        val view = checks ?: return@command
        if (ids.isEmpty() || !routeReady || checking || client.state.bandwidth) return@command
        checks = client.request("run_checks", "network" to network, "indices" to JSONArray(ids),
            "route" to route.wire, "expect_proxy" to view.optBoolean("proxy"))
    }
    fun cancelChecks() = command { client.request("cancel_checks") }

    fun speed(group: String, key: String, auto: Boolean) = command {
        transfer = true
        val result = client.request("run_bandwidth", "group" to group, "auto" to auto,
            "key" to key, "confirmed" to true)
        if (result?.optBoolean("accepted") == true) {
            page = ResultWindow()
            // The service actor acknowledges before the probe child starts.
            delay(350)
        } else transfer = false
    }
    fun cancelSpeed() = command { client.request("cancel_bandwidth") }
    fun release() {
        if (client.ready && client.generation == generation) {
            client.send("cancel_checks")
            if (transfer || client.state.bandwidth) client.send("cancel_bandwidth")
        }
    }

    suspend fun load(group: String) {
        val requested = route
        val view = client.request("checks", "network" to network, "route" to requested.wire)
        if (requested != route) return
        checks = view
        if (group.isEmpty()) { bandwidth = null; return }
        val offset = page.offset
        val report = client.request("bandwidth", "group" to group, "offset" to offset)
        if (offset != page.offset) return
        if (offset > 0 && (report == null || report.optBoolean("running") ||
                offset >= report.optInt("count") || report.text("key") != bandwidth?.text("key"))) {
            page = ResultWindow()
            return
        }
        bandwidth = report?.put("offset", offset)
    }
}

@Composable
internal fun rememberNetworkTools(client: ServiceClient): NetworkTools {
    val network = networkHandle()
    val state = client.state
    val scope = rememberCoroutineScope()
    val tools = remember(client, client.generation) { NetworkTools(client, scope) }
    DisposableEffect(tools) { onDispose { tools.release() } }
    LaunchedEffect(state.group, state.id, state.coreGeneration, state.mode) { tools.page = ResultWindow() }
    LaunchedEffect(tools, client.generation, client.ready, network, state.connected, state.authorizing, state.id, state.node,
        state.phase, state.mode, state.group, state.bandwidth, state.coreGeneration, state.providersRevision,
        tools.refresh, tools.page, tools.route) {
        tools.network = network
        if (!client.ready) { tools.checks = null; tools.bandwidth = null; return@LaunchedEffect }
        val epoch = client.generation
        do {
            tools.load(state.group)
            if (!tools.checking && tools.bandwidth?.optBoolean("running") != true) break
            delay(420)
        } while (client.ready && client.generation == epoch)
    }
    return tools
}
