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

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.PersistableBundle

internal fun copySensitiveText(context: Context, client: ServiceClient, text: String) =
    copyText(context, client, text, R.string.copied, R.string.log_copy_failed)

internal fun copyText(context: Context, client: ServiceClient, text: String,
    success: Int, failed: Int, sensitive: Boolean = true) {
    val copied = runCatching {
        val clip = ClipData.newPlainText("ClashLite", text)
        if (sensitive) clip.description.extras = PersistableBundle().apply {
            putBoolean("android.content.extra.IS_SENSITIVE", true)
        }
        requireNotNull(context.getSystemService(ClipboardManager::class.java)).setPrimaryClip(clip)
    }
    if (copied.isSuccess) client.success(context.getString(success))
    else client.problem(context.getString(failed))
}

/** The same profile can restart in the same second. A new service can also reuse core IDs. */
internal data class ConnectionSession(val binding: Long, val profile: String, val core: Long) {
    fun owns(id: String, generation: Long) = profile.isNotEmpty() && core > 0L &&
        profile == id && core == generation
}

internal fun Overview.connectionSession(binding: Long) =
    ConnectionSession(binding, id, if (phase == "running") coreGeneration else 0L)

@Composable
internal fun Diagnostics(client: ServiceClient, bottom: Dp, tool: Tool) {
    if (tool == Tool.Test) {
        TestPage(client, bottom)
        return
    }
    if (tool == Tool.Logs) {
        LogPage(client, bottom)
        return
    }
    val owner = client.state.connectionSession(client.generation)
    key(owner, client.ready) {
        Connections(client, bottom, owner)
    }
}

@Composable
private fun Connections(client: ServiceClient, bottom: Dp, owner: ConnectionSession) {
    val id = owner.profile
    var paused by remember { mutableStateOf(false) }
    var query by remember { mutableStateOf("") }
    var filter by rememberSaveable { mutableIntStateOf(0) }
    val labels = listOf(R.string.mobile_route_all, R.string.mobile_via_proxy, R.string.mobile_via_direct)
    var order by remember { mutableStateOf(FlowOrder()) }
    var detail by remember { mutableStateOf<ConnectionRow?>(null) }
    var toggling by remember { mutableStateOf(false) }
    var pages by remember(query, filter, order) { mutableIntStateOf(1) }
    var rows by remember(filter, query, order) { mutableStateOf<List<ConnectionRow>>(emptyList()) }
    var count by remember(filter, query, order) { mutableIntStateOf(0) }
    var total by remember(filter, query, order) { mutableIntStateOf(0) }
    var processing by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf(false) }
    var disconnectAll by remember { mutableStateOf(false) }
    var convert by remember { mutableStateOf<JSONObject?>(null) }
    var refresh by remember { mutableIntStateOf(0) }
    val scope = rememberCoroutineScope()
    fun pause(value: Boolean) {
        if (toggling || !client.ready) return
        toggling = true
        scope.launch {
            try {
                val result = client.request("pause_connections", "profile" to id,
                    "core_generation" to owner.core, "paused" to value)
                if (result != null) {
                    paused = result.optBoolean("paused")
                    refresh++
                }
            } finally { toggling = false }
        }
    }
    val hold = detail != null || disconnectAll || convert != null
    LaunchedEffect(query, filter, order, pages, paused, refresh, hold) {
        if (!client.ready || id.isEmpty() || owner.core <= 0L) return@LaunchedEffect
        if (hold && rows.isNotEmpty()) {
            processing = false
            return@LaunchedEffect
        }
        processing = true
        if (query.isNotBlank()) delay(160)
        while (isActive && client.ready && client.generation == owner.binding) {
            val next = mutableListOf<ConnectionRow>()
            var frame: Long? = null
            var matches = 0
            var all = 0
            var unavailable = false
            for (page in 0 until pages) {
                val result = client.request("connections", "route" to filter, "search" to query,
                    "order" to order.metric, "descending" to order.descending, "offset" to next.size, "frame" to frame)
                if (result == null || result.text("error").isNotEmpty()) {
                    unavailable = true
                    break
                }
                // A page from the new core can arrive before the next status sample.
                if (!owner.owns(result.text("active"), result.optLong("core_generation"))) {
                    disconnectAll = false
                    convert = null
                    detail = null
                    rows = emptyList()
                    count = 0
                    processing = false
                    return@LaunchedEffect
                }
                val serial = result.optLong("frame")
                if (serial == 0L || frame != null && frame != serial) {
                    unavailable = true
                    break
                }
                frame = serial
                matches = result.optInt("count")
                all = result.optInt("total")
                val offset = next.size
                val batch = withContext(Dispatchers.Default) {
                    result.array("rows").objects().mapIndexed { i, obj -> ConnectionRow.read(obj, offset + i) }
                }
                next.addAll(batch)
                if (batch.isEmpty() || next.size >= matches) break
            }
            failed = unavailable
            if (!unavailable) {
                rows = next.distinctBy(ConnectionRow::key)
                count = matches
                total = all
            }
            processing = false
            if (paused || hold || unavailable) break
            delay(1200)
        }
    }
    Feed(bottom, floatingBar = {
        Row(Modifier.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) {
                LiteField(query, tr(R.string.search), search = true, onCanvas = true) { query = it }
            }
            Spacer(Modifier.width(8.dp))
            FlowOrdering(order) { order = it }
            LiteTool({ pause(!paused) }, enabled = client.ready && owner.core > 0L && !toggling) {
                Text(tr(if (paused) R.string.mobile_resume else R.string.mobile_pause))
            }
        }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Box(Modifier.weight(1f)) {
                ChoiceMenu("", labels.map { tr(it) }, filter, onCanvas = true) { filter = it }
            }
            Caption(if (total == count) count.toString() else "$count / $total")
            if (rows.isNotEmpty()) {
                LiteTool({ disconnectAll = true }, enabled = !failed && !paused, tone = Tone.Danger) {
                    Text(tr(R.string.close_all))
                }
            }
        }
    }) {
        if (failed) {
            item("failure") {
                EmptyHint(tr(R.string.mobile_connection_error), Modifier.fillParentMaxHeight()) {
                    LiteTool({ if (paused) pause(false) else refresh++ }) { Text(tr(R.string.mobile_retry)) }
                }
            }
            return@Feed
        }
        if (rows.isEmpty()) {
            item("empty") {
                EmptyHint(tr(when {
                    processing -> R.string.mobile_loading
                    query.isNotEmpty() || filter > 0 -> R.string.mobile_none
                    else -> R.string.mobile_no_connections
                }), Modifier.fillParentMaxHeight())
            }
            return@Feed
        }
        items(rows, key = ConnectionRow::key) { row ->
            Panel(contentPadding = PaddingValues(14.dp), contentSpacing = CardContentGap) {
                Column(Modifier.fillMaxWidth().clickable(onClickLabel = tr(R.string.connection_heading)) {
                    detail = row
                }, verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(row.title, fontWeight = FontWeight.SemiBold,
                        fontSize = 14.sp, color = palette.accentText(palette.surface), maxLines = 2, overflow = TextOverflow.Ellipsis)
                    if (row.info.isNotBlank()) Caption(row.info)
                    Caption(row.traffic)
                    Caption(row.speeds)
                }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    LiteTool({
                        scope.launch {
                            convert = client.request("rule_for_connection", "profile" to id,
                                "core_generation" to owner.core, "id" to row.id)
                        }
                    }, Modifier.weight(1f), enabled = !paused && row.id.isNotEmpty()) { Text(tr(R.string.mobile_make_rule)) }
                    LiteTool({
                        client.send("close_connection", "profile" to id,
                            "core_generation" to owner.core, "id" to row.id) { refresh++ }
                    },
                        Modifier.weight(1f), enabled = !paused && row.id.isNotEmpty(),
                        tone = Tone.Danger) { Text(tr(R.string.mobile_end_connection)) }
                }
            }
        }
        if (count > rows.size) item {
            LiteTool({ pages++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
        }
    }
    detail?.let { row -> ConnectionDetails(client, row) { detail = null } }
    if (disconnectAll) LiteDialog(tr(R.string.confirm_close), { disconnectAll = false }) {
        Caption(tr(R.string.mobile_close_scope))
        DialogFooter {
            DialogAction({ disconnectAll = false }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            DialogAction({
                disconnectAll = false
                client.send("close_all", "profile" to id, "core_generation" to owner.core,
                    "confirmed" to true) { refresh++ }
            }, enabled = rows.isNotEmpty() && !failed && !paused, tone = Tone.Danger) { Text(tr(R.string.close_all)) }
        }
    }
    convert?.let { data -> ConvertRule(client, id, data) { convert = null } }
}

@Composable
private fun ConvertRule(client: ServiceClient, id: String, data: JSONObject, close: () -> Unit) {
    val app = data.text("app")
    val site = data.text("site")
    var selected by remember(data) { mutableStateOf(when {
        app.isEmpty() || (!supportsAppRoutes && site.isNotEmpty()) -> false
        site.isEmpty() -> true
        else -> null
    }) }
    val isApp = selected
    if (isApp == null) LiteDialog(tr(R.string.mobile_make_rule), close) {
        SettingRow(tr(R.string.apps), app, open = { selected = true }) { Glyph(R.drawable.ic_arrow_right_01) }
        SettingDivider()
        SettingRow(tr(R.string.sites), site, open = { selected = false }) { Glyph(R.drawable.ic_arrow_right_01) }
    } else {
        val current = data.text(if (isApp) "app_target" else "site_target").ifEmpty { null }
        RouteEditor(client, if (isApp) app else site, isApp,
            Targets(data.array("rows").strings(), data.getInt("count")), current, id, data.getLong("version"), close)
    }
}
