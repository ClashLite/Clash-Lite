package app.clashlite.home

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.clickable
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import androidx.core.content.edit
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import android.content.Context
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import kotlinx.coroutines.delay
import org.json.JSONObject
import java.util.Locale

private data class ExitRoute(val network: Long, val mode: String, val node: String, val connected: Boolean,
                             val port: Int, val started: Long, val core: Long, val generation: Long)

// 缺少偏好表示尚未询问。明确关闭和「仅本次」都不能因下次连接而变成持续授权。
internal fun offerExitLookup(connected: Boolean, hasNetwork: Boolean, decided: Boolean): Boolean =
    connected && hasNetwork && !decided

internal class ExitState(automatic: Boolean = false) {
    var automatic by mutableStateOf(automatic)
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
    var ask by mutableStateOf(false)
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
    val context = LocalContext.current
    val prefs = remember { context.getSharedPreferences("appearance", Context.MODE_PRIVATE) }
    val state = client.state
    val network = networkHandle()
    val route = ExitRoute(network, state.mode, state.node, state.connected, state.port, state.started,
        state.coreGeneration, client.generation)
    val canQuery = foreground && client.ready && !state.authorizing && state.phase in listOf("running", "idle")
    val view = remember(route, state.id, canQuery) { ExitState(prefs.getBoolean("autoIp", false)) }
    StartedEffect(view) { view::hide }
    val chinese = LocalConfiguration.current.locales[0].language == "zh"
    suspend fun fetch(reveal: Boolean): JSONObject? = client.request("exit_result", "token" to view.token,
        "network" to network, "reveal" to reveal, "chinese" to chinese)
    val failure = tr(R.string.mobile_ip_error)
    LaunchedEffect(view, view.automatic, view.refresh, view.recheck) {
        if (!canQuery) return@LaunchedEffect
        val manual = view.takeRefresh()
        var pending = 0L
        if (!manual) {
            val cached = client.request("cached_exit", "network" to network, "chinese" to chinese)
            when (cached?.text("state")) {
                "ready" -> {
                    view.token = cached.optLong("token")
                    view.result = cached
                    return@LaunchedEffect
                }
                "pending" -> pending = cached.optLong("token")
                "failed" -> {
                    view.failed = true
                    return@LaunchedEffect
                }
            }
            if (pending == 0L && (!view.automatic || network == 0L)) {
                if (offerExitLookup(state.connected, network != 0L, prefs.contains("autoIp"))) {
                    delay(650)
                    if (!prefs.contains("autoIp")) view.ask = true
                }
                return@LaunchedEffect
            }
        }
        view.loading = true
        view.failed = false
        view.clearResult()
        try {
            // 已有请求只接续轮询。单次授权离开首页后不再额外发起查询。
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
    LaunchedEffect(view, view.failed) {
        if (canQuery && view.automatic && view.failed && state.connected) {
            // 等内核的 30 秒失败缓存失效，不在后台或首次单次授权后重试。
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
    LaunchedEffect(view, request) {
        if (request == 0L || view.result == null || view.loading) return@LaunchedEffect
        val reply = fetch(reveal = true)
        if (request != view.disclosure) return@LaunchedEffect
        if (reply?.text("state") == "ready") view.show(request, reply.text("address"))
        else { view.clearResult(); view.failed = true }
    }
    fun decide(automatic: Boolean) {
        prefs.edit { putBoolean("autoIp", automatic) }
        view.automatic = automatic
        view.ask = false
    }
    if (view.ask) LiteDialog(tr(R.string.mobile_ip_lookup), { decide(false) }) {
        Text(tr(R.string.ip_source))
        DialogFooter {
            DialogAction({ decide(false); view.refresh++ }, tone = Tone.Secondary) { Text(tr(R.string.mobile_ip_once)) }
            DialogAction({ decide(true) }) { Text(tr(R.string.mobile_ip_always)) }
        }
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
private fun RiskBadge(value: Int) {
    val risk = riskValue(value) ?: return
    val (title, color) = when (risk) {
        in 0..24 -> R.string.zen_low to palette.tertiary
        in 25..49 -> R.string.zen_medium to palette.amber
        in 50..74 -> R.string.zen_high to if (palette.isDark) Color(0xffffa16e) else Color(0xffb85012)
        else -> R.string.zen_severe to palette.error
    }
    val description = tr(R.string.risk) + " $risk/100"
    Surface(Modifier.semantics { contentDescription = description }, shape = CircleShape, color = color.copy(.11f)) {
        Text(tr(title) + " · " + risk, Modifier.padding(horizontal = 9.dp, vertical = 3.dp),
            lineHeight = 16.sp, fontSize = 11.5.sp, fontWeight = FontWeight.SemiBold, color = color)
    }
}

private fun ExitState.requestLookup() {
    hide()
    if (!automatic && result == null && !failed) ask = true else refresh++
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
        if (view.loading) CircularProgressIndicator(Modifier.padding(10.dp).size(18.dp), strokeWidth = 2.dp)
        else IconTool(R.drawable.ic_refresh, tr(R.string.refresh), enabled, compact = true, onClick = view::requestLookup)
        IconTool(if (view.revealed) R.drawable.ic_eye_off else R.drawable.ic_eye,
            tr(if (view.revealed) R.string.conceal else R.string.reveal), address.isNotEmpty(),
            compact = true, onClick = view::toggle)
    }
}

@Composable
private fun Location(state: Overview, view: ExitState, full: Boolean = false, open: (() -> Unit)? = null) {
    val info = view.result
    val source = tr(if (state.connected) R.string.exit_ip else R.string.network_ip)
    val location = info?.text("location").orEmpty()
    val subtitle = if (full) location else location.substringAfterLast(" · ")
    val detail = listOf(source, subtitle).filter { it.isNotBlank() }.joinToString(" · ")
    val network = if (info == null) "" else tr(when {
        info.optBoolean("mobile") -> R.string.mobile_network
        info.optBoolean("hosting") -> R.string.mobile_ip_dc
        !info.isNull("hosting") -> R.string.mobile_ip_isp
        else -> R.string.mobile_ip_unknown
    })
    val interaction = if (open == null) Modifier else Modifier.clip(CircleShape)
        .clickable(role = Role.Button, onClickLabel = tr(R.string.zen_address), onClick = open)
    Row(Modifier.fillMaxWidth().then(interaction), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
        Text(detail, Modifier.weight(1f, fill = false), color = palette.onSurfaceVariant,
            fontSize = 12.5.sp, lineHeight = 18.sp, maxLines = if (full) 3 else 1, overflow = TextOverflow.Ellipsis)
        if (info != null) RiskBadge(info.optInt("risk", -1))
    }
    if (full && network.isNotEmpty()) Caption(network)
}

@Composable
private fun AddressDetails(state: Overview, view: ExitState, close: () -> Unit) {
    LiteDialog(tr(R.string.zen_address), close, secure = true) {
        AddressLine(state, view)
        Location(state, view, full = true)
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
