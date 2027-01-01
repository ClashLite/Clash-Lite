package app.clashlite.home

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.clickable
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import kotlinx.coroutines.delay
import org.json.JSONObject
import java.util.Locale

// Binder 解绑只会暂停查询。首页保留同一路由的掩码，重绑后由服务核对缓存和有效期。
internal data class ExitRoute(val network: Long, val profile: String, val mode: String, val node: String,
                              val connected: Boolean, val port: Int, val started: Long, val core: Long)

internal fun Overview.exitRoute(network: Long) =
    ExitRoute(network, id, mode, node, connected, port, started, coreGeneration)

// 自动查询仅走已连接的出口。未连接时只响应用户主动查询，避免暴露本地公网地址。
internal fun automaticExitLookup(connected: Boolean, network: Long, enabled: Boolean): Boolean =
    connected && network != 0L && enabled

internal class ExitState(val automatic: Boolean = false) {
    var result by mutableStateOf<JSONObject?>(null)
    var token by mutableLongStateOf(0L)
    var refresh by mutableIntStateOf(0)
    private var handled = 0
    var recheck by mutableIntStateOf(0)
        private set
    private var retried = false

    fun takeRefresh(): Boolean {
        if (handled == refresh) return false
        handled = refresh
        return true
    }

    fun retryAutomatic() {
        if (automatic && !retried) {
            retried = true
            recheck++
        }
    }

    fun expire() {
        clearResult()
        if (automatic) {
            retried = false
            recheck++
        }
    }
    var loading by mutableStateOf(false)
    var failed by mutableStateOf(false)
    private var sequence = 0L
    private var visible by mutableStateOf<String?>(null)
    var disclosure by mutableLongStateOf(0L)
        private set
    val revealed get() = disclosure != 0L

    // 详情始终保留遮蔽后的值。隐藏立即清除明文，迟到的回复不能把它放回去。
    fun address(masked: String) = visible ?: masked

    fun toggle() {
        if (revealed) hide() else disclosure = ++sequence
    }

    fun hide() {
        disclosure = 0
        visible = null
    }

    fun show(request: Long, value: String) {
        if (request != 0L && request == disclosure) visible = value
    }

    fun clearResult() {
        hide()
        result = null
        token = 0
    }
}

@Composable
internal fun rememberExit(client: ServiceClient, foreground: Boolean): ExitState {
    val state = client.state
    val network = networkHandle()
    val route = state.exitRoute(network)
    val canQuery = foreground && client.ready && !state.authorizing && state.phase in listOf("running", "idle")
    val automatic = automaticExitLookup(state.connected, network, client.autoIp)
    val chinese = LocalConfiguration.current.locales[0].language == "zh"
    val view = remember(route, automatic, chinese) { ExitState(automatic) }
    StartedEffect(view) { view::hide }
    val binding = client.generation
    suspend fun fetch(reveal: Boolean): JSONObject? = client.request("exit_result", "token" to view.token,
        "network" to network, "reveal" to reveal, "chinese" to chinese)
    val failure = tr(R.string.mobile_ip_error)
    LaunchedEffect(view, canQuery, binding, view.refresh, view.recheck) {
        view.hide()
        if (!canQuery) return@LaunchedEffect
        val manual = view.takeRefresh()
        var pending = 0L
        if (!manual) {
            val cached = client.request("cached_exit", "network" to network, "chinese" to chinese)
            if (!client.ready || binding != client.generation) return@LaunchedEffect
            when (cached?.text("state")) {
                "ready" -> {
                    view.token = cached.optLong("token")
                    view.failed = false
                    view.result = cached
                    return@LaunchedEffect
                }
                "pending" -> pending = cached.optLong("token")
                "failed" -> {
                    view.clearResult()
                    view.failed = true
                    return@LaunchedEffect
                }
            }
            if (pending == 0L && !view.automatic) {
                view.clearResult()
                return@LaunchedEffect
            }
        }
        view.loading = true
        view.failed = false
        view.clearResult()
        try {
            // 切回首页时接续已有请求，手动刷新不改变自动查询偏好。
            if (!manual && pending == 0L) delay(450)
            view.token = if (pending != 0L) pending else
                client.request("start_exit", "network" to network, "refresh" to manual)?.optLong("token") ?: 0L
            if (view.token != 0L) {
                for (i in 0 until 32) {
                    delay(if (i < 4) 150L else 350L)
                    val value = fetch(reveal = false) ?: break
                    when (value.text("state")) {
                        "ready" -> {
                            view.result = value
                            return@LaunchedEffect
                        }
                        "pending" -> continue
                        "stale" -> {
                            // 分组快照可能在第一次查询期间才就绪。只补查一次当前出口。
                            view.retryAutomatic()
                            return@LaunchedEffect
                        }
                        else -> break
                    }
                }
            }
            view.failed = true
            if (manual) client.problem(failure)
        } finally { view.loading = false }
    }
    LaunchedEffect(view, canQuery, view.failed) {
        if (canQuery && view.automatic && view.failed && state.connected) {
            // 等内核的 30 秒失败缓存失效，自动查询最多重试一次。
            delay(31_000)
            view.retryAutomatic()
        }
    }
    val masked = view.result
    LaunchedEffect(view, masked) {
        if (masked == null) return@LaunchedEffect
        val seconds = masked.optLong("ttl").coerceIn(0, 900)
        delay(seconds * 1000)
        if (view.result === masked) view.expire()
    }
    val request = view.disclosure
    LaunchedEffect(view, canQuery, binding, request) {
        if (!canQuery || request == 0L || view.result == null || view.loading) return@LaunchedEffect
        val reply = fetch(reveal = true)
        if (request != view.disclosure) return@LaunchedEffect
        if (reply?.text("state") == "ready") view.show(request, reply.text("address"))
        else { view.clearResult(); view.failed = true }
    }
    return view
}

// 星图与地址共享一次查询。节点地区只提供初始朝向，绝不作为出口标注。
internal fun measuredCountry(status: String, address: String, code: String): String =
    if (status == "ready" && address.isNotBlank() && flagResource(code) != null) code else ""

@Composable
internal fun ExitMap(state: Overview, view: ExitState, mapWidth: Dp, pulse: State<Float>?, active: Boolean) {
    val country = view.result?.takeUnless { view.loading || view.failed }?.let {
        measuredCountry(it.text("state"), it.text("address"), it.text("country"))
    }.orEmpty()
    val locale = LocalConfiguration.current.locales[0]
    val label = remember(locale, country) {
        if (country.isNotEmpty()) Locale.Builder().setRegion(country).build().getDisplayCountry(locale) else ""
    }
    val point = remember(view.result, country) {
        val coordinates = view.result?.optJSONArray("map_point")
        exitPoint(country, coordinates?.optDouble(0), coordinates?.optDouble(1))
    }
    val hint = if (state.connected && state.mode != "direct") state.region else ""
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        Box(Modifier.widthIn(max = mapWidth)) {
            RegionMap(country, label, point, hint, state.connected, view.loading, active, pulse)
        }
    }
}

internal fun riskValue(risk: Int?): Int? = risk?.takeIf { it in 0..100 }

@Composable
private fun RiskBadge(value: Int, full: Boolean = false) {
    val risk = riskValue(value) ?: return
    val (title, color) = when (risk) {
        in 0..24 -> R.string.zen_low to palette.tertiary
        in 25..49 -> R.string.zen_medium to palette.amber
        in 50..74 -> R.string.zen_high to if (palette.isDark) Color(0xffffa16e) else Color(0xffb85012)
        else -> R.string.zen_severe to palette.error
    }
    val description = tr(R.string.risk) + " $risk/100"
    LitePill(tr(title) + " · " + (if (full) "$risk/100" else risk.toString()),
        color, color.copy(.11f), Modifier.semantics { contentDescription = description })
}

internal fun ExitState.requestLookup() {
    hide()
    refresh++
}

@Composable
private fun ExitState.readyLabel(): String = tr(when {
    loading -> R.string.checking_ip
    failed -> R.string.retry_ip
    else -> R.string.query_ip
})

private fun ExitState.canRefresh(state: Overview) = !loading && !state.authorizing &&
    (state.phase == "idle" || state.phase == "running")

@Composable
private fun AddressLine(state: Overview, view: ExitState) {
    val info = view.result
    val address = view.address(info?.text("address").orEmpty())
    val enabled = view.canRefresh(state)
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(2.dp, Alignment.CenterHorizontally)) {
        if (address.isEmpty()) {
            Text(view.readyLabel(), Modifier.clip(CircleShape)
                .clickable(enabled, role = Role.Button, onClick = view::requestLookup)
                .padding(vertical = 9.dp, horizontal = 8.dp), color = palette.onPrimaryContainer,
                fontWeight = FontWeight.SemiBold, fontSize = 15.sp)
        } else {
            Text(address, Modifier.weight(1f, fill = false).padding(horizontal = 4.dp),
                fontFamily = FontFamily.Monospace, fontWeight = FontWeight.SemiBold,
                fontSize = if (':' in address) 14.sp else 21.sp, lineHeight = if (':' in address) 18.sp else 25.sp,
                letterSpacing = (-.35).sp, maxLines = 3, overflow = TextOverflow.Ellipsis)
        }
        if (view.loading) LiteLoader(Modifier.padding(10.dp).size(18.dp), strokeWidth = 2.dp)
        else IconTool(R.drawable.ic_refresh, tr(R.string.refresh), enabled, compact = true, onClick = view::requestLookup)
        IconTool(if (view.revealed) R.drawable.ic_eye_off else R.drawable.ic_eye,
            tr(if (view.revealed) R.string.conceal else R.string.reveal), address.isNotEmpty(),
            compact = true, onClick = view::toggle)
    }
}

@Composable
private fun Location(state: Overview, view: ExitState, open: (() -> Unit)? = null) {
    val info = view.result
    val source = tr(if (state.connected) R.string.exit_ip else R.string.network_ip)
    val location = info?.text("location").orEmpty()
    val subtitle = location.substringAfterLast(" · ")
    val detail = listOf(source, subtitle).filter { it.isNotBlank() }.joinToString(" · ")
    val interaction = if (open == null) Modifier else Modifier.clip(CircleShape)
        .clickable(role = Role.Button, onClickLabel = tr(R.string.zen_address), onClick = open)
    Row(Modifier.fillMaxWidth().then(interaction), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
        Text(detail, Modifier.weight(1f, fill = false), color = palette.onSurfaceVariant,
            fontSize = 12.5.sp, lineHeight = 18.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (info != null) RiskBadge(info.optInt("risk", -1))
    }
}

internal fun exitNetworkLabel(mobile: Boolean, hosting: Boolean?): Int = when {
    mobile -> R.string.mobile_network
    hosting == true -> R.string.mobile_ip_dc
    hosting == false -> R.string.mobile_ip_isp
    else -> R.string.mobile_ip_unknown
}

@Composable
private fun AddressDetails(state: Overview, view: ExitState, close: () -> Unit) {
    LiteDialog(tr(if (state.connected) R.string.exit_ip else R.string.network_ip), close, secure = true) {
        LiteInsetPanel {
            Box(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 8.dp)) {
                AddressLine(state, view)
            }
        }
        view.result?.let { info ->
            val network = exitNetworkLabel(info.optBoolean("mobile"), info.opt("hosting") as? Boolean)
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                RegionBadge(info.text("country"), 22.dp, describe = false)
                Text(info.text("location").ifBlank { "—" }, Modifier.weight(1f), fontSize = 14.sp,
                    fontWeight = FontWeight.Medium, lineHeight = 20.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                ValueTag(tr(network), TagTone.Muted)
            }
            riskValue(info.optInt("risk", -1))?.let { score ->
                SettingDivider()
                SettingRow(tr(R.string.risk)) { RiskBadge(score, full = true) }
            }
        }
    }
}

@Composable
internal fun ExitDetails(state: Overview, view: ExitState, mapWidth: Dp, compact: Boolean, narrow: Boolean, mapLift: Dp, pulse: State<Float>?, active: Boolean = true) {
    var details by remember(view) { mutableStateOf(false) }
    val address: @Composable () -> Unit = {
        Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
            AddressLine(state, view)
            if (!compact) Spacer(Modifier.height(5.dp))
            Location(state, view, open = if (view.result != null) ({ details = true }) else null)
        }
    }
    if (narrow) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) { ExitMap(state, view, 132.dp, pulse, active) }
            Box(Modifier.weight(1.6f)) { address() }
        }
    } else {
        Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
            ExitMap(state, view, mapWidth, pulse, active)
            if (!compact) Spacer(Modifier.height(10.dp + mapLift))
            address()
        }
    }
    if (details) AddressDetails(state, view) { view.hide(); details = false }
}
