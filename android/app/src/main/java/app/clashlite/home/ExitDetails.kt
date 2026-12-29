package app.clashlite.home

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import android.content.Context
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import app.clashlite.pages.SectionTitle
import kotlinx.coroutines.delay
import org.json.JSONObject
import java.util.Locale

private data class ExitRoute(val id: String, val mode: String, val node: String, val connected: Boolean,
                             val port: Int, val started: Long, val generation: Long)
internal class ExitState {
    var result by mutableStateOf<JSONObject?>(null)
    var token by mutableLongStateOf(0L)
    var refresh by mutableIntStateOf(0)
    var loading by mutableStateOf(false)
    var failed by mutableStateOf(false)
    var revealed by mutableStateOf(false)
    var ask by mutableStateOf(false)
}

@Composable
internal fun rememberExit(client: ServiceClient, enabled: Boolean): ExitState {
    val context = LocalContext.current
    val prefs = remember { context.getSharedPreferences("appearance", Context.MODE_PRIVATE) }
    val state = client.state
    var automatic by remember { mutableStateOf(prefs.getBoolean("autoIp", false)) }
    val route = ExitRoute(state.id, state.mode, state.node, state.connected, state.port, state.started, client.generation)
    val canQuery = enabled && client.ready && !state.authorizing && state.phase in listOf("running", "idle")
    val view = remember(route, canQuery) { ExitState() }
    val chinese = LocalConfiguration.current.locales[0].language == "zh"
    suspend fun fetch(): JSONObject? = client.request("exit_result", "token" to view.token,
        "reveal" to view.revealed, "chinese" to chinese)
    val failure = tr(R.string.mobile_ip_error)
    LaunchedEffect(view, automatic, view.refresh) {
        if (!canQuery || (!automatic && view.refresh == 0)) return@LaunchedEffect
        view.loading = true
        view.failed = false
        view.revealed = false
        view.result = null
        try {
            // Let the network settle. A route change cancels the delay and invalidates this result.
            if (view.refresh == 0) delay(450)
            repeat(2) { attempt ->
                if (attempt != 0) delay(2000)
                val job = client.request("start_exit")
                view.token = job?.optLong("token") ?: 0L
                if (view.token != 0L) {
                    for (i in 0 until 32) {
                        delay(if (i < 4) 150L else 350L)
                        val value = fetch() ?: break
                        when (value.text("state")) {
                            "ready" -> {
                                view.result = value
                                return@LaunchedEffect
                            }
                            "pending" -> continue
                            "stale" -> return@LaunchedEffect
                            else -> break
                        }
                    }
                }
            }
            view.failed = true
            if (view.refresh != 0) client.problem(failure)
        } finally { view.loading = false }
    }
    LaunchedEffect(view, view.revealed) {
        if (view.result == null || view.loading) return@LaunchedEffect
        val reply = fetch()
        if (reply?.text("state") == "ready") view.result = reply
        else { view.result = null; view.revealed = false; view.failed = true }
    }
    if (view.ask) LiteDialog(tr(R.string.mobile_ip_lookup), { view.ask = false }) {
        Text(tr(R.string.ip_source))
        DialogFooter {
            LiteTool({ view.ask = false; view.refresh++ }) { Text(tr(R.string.mobile_ip_once)) }
            LiteAction({
                view.ask = false
                automatic = true
                prefs.edit().putBoolean("autoIp", true).apply()
            }) { Text(tr(R.string.mobile_ip_always)) }
        }
    }
    return view
}

@Composable
internal fun ExitDetails(state: Overview, view: ExitState, minimal: Boolean, mapWidth: Dp) {
    val info = view.result
    val source = tr(if (state.connected) R.string.exit_ip else R.string.network_ip)
    val country = info?.text("country") ?: state.region
    val locale = LocalConfiguration.current.locales[0]
    val label = remember(locale, country) {
        if (countryFlag(country).isNotBlank()) Locale.Builder().setRegion(country).build().getDisplayCountry(locale) else ""
    }
    val enabled = !view.loading && !state.authorizing && state.phase in listOf("idle", "running")
    val refresh = {
        if (info == null && !view.failed) view.ask = true else view.refresh++
        Unit
    }
    Column(horizontalAlignment = Alignment.CenterHorizontally, modifier = Modifier.fillMaxWidth()) {
        if (!minimal) SectionTitle(R.drawable.ic_globe_02, source)
        if (country in regionCenters) Box(Modifier.widthIn(max = mapWidth)) { RegionMap(country, label) }
        else if (label.isNotBlank()) Text(countryFlag(country) + " " + label, color = palette.primary)
        if (info == null) {
            if (label.isNotBlank()) Caption(tr(R.string.node_region))
            LiteTool(refresh, enabled = enabled, tone = Tone.Plain) {
                if (view.loading) CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                Text(tr(when {
                    view.loading -> R.string.checking_ip
                    view.failed -> R.string.retry_ip
                    else -> R.string.query_ip
                }))
            }
            return@Column
        }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            val address = info.text("address")
            Text(address, Modifier.weight(1f), fontWeight = FontWeight.SemiBold,
                fontSize = if (':' in address) 15.sp else 20.sp, lineHeight = 24.sp)
            IconTool(R.drawable.ic_refresh, tr(R.string.refresh), enabled, onClick = refresh)
            IconTool(if (view.revealed) R.drawable.ic_eye_off else R.drawable.ic_eye,
                tr(if (view.revealed) R.string.conceal else R.string.reveal)) { view.revealed = !view.revealed }
        }
        val network = tr(when {
            info.optBoolean("mobile") -> R.string.mobile_network
            info.optBoolean("hosting") -> R.string.mobile_ip_dc
            !info.isNull("hosting") -> R.string.mobile_ip_isp
            else -> R.string.mobile_ip_unknown
        })
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Column(Modifier.weight(1f)) {
                if (info.text("location").isNotBlank()) Caption(info.text("location"))
                Caption(if (minimal) "$source · $network" else network)
            }
            RiskBadge(info.optInt("risk", -1))
        }
    }
}

internal fun riskValue(risk: Int?): Int? = risk?.takeIf { it in 0..100 }

@Composable
internal fun RiskBadge(value: Int, showLabel: Boolean = false) {
    val risk = riskValue(value)
    val riskColor = when (risk) {
        null -> palette.onSurfaceVariant
        in 0..24 -> palette.tertiary
        in 25..49 -> if (palette.isDark) Color(0xffedb774) else Color(0xff916300)
        in 50..74 -> if (palette.isDark) Color(0xffffa16e) else Color(0xffb85012)
        else -> palette.error
    }
    val score = risk?.let { "$it/100" } ?: "—"
    val label = stringResource(R.string.risk) + "  " + score
    val compact = !showLabel && androidx.compose.ui.platform.LocalConfiguration.current.screenWidthDp <
        360 * LocalDensity.current.fontScale
    Surface(Modifier.semantics { contentDescription = label }, shape = CircleShape, color = riskColor.copy(.12f)) {
        Text(if (compact) score else label, Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
            fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = riskColor)
    }
}
