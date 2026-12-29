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

import java.text.DateFormat
import java.util.Date
import app.clashlite.home.bytesLabel
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.PersistableBundle

private data class TimelineRow(val key: String, val title: String, val detail: String, val extra: String = "")

private fun copyLog(context: Context, client: ServiceClient, row: TimelineRow) {
    val copied = runCatching {
        val clip = ClipData.newPlainText("ClashLite", row.title + "\n" + row.detail)
        clip.description.extras = PersistableBundle().apply {
            putBoolean("android.content.extra.IS_SENSITIVE", true)
        }
        requireNotNull(context.getSystemService(ClipboardManager::class.java)).setPrimaryClip(clip)
    }
    if (copied.isSuccess) client.success(context.getString(R.string.copied))
    else client.problem(context.getString(R.string.log_copy_failed))
}

@Composable
internal fun Diagnostics(client: ServiceClient, bottom: Dp, tool: Tool) {
    if (tool == Tool.Test) {
        TestPage(client, bottom)
        return
    }
    val logs = tool == Tool.Logs
    val report = rememberExport(client)
    val context = LocalContext.current
    val locale = androidx.compose.ui.platform.LocalConfiguration.current.locales[0]
    val clock = remember(locale) { DateFormat.getTimeInstance(DateFormat.MEDIUM, locale) }
    val id = client.state.id
    var core by rememberSaveable { mutableStateOf(false) }
    var paused by rememberSaveable { mutableStateOf(false) }
    var query by remember { mutableStateOf("") }
    var filter by rememberSaveable { mutableIntStateOf(0) }
    val codes = listOf(null, "INFO", "WARN", "ERROR", "DEBUG")
    val labels = if (logs) listOf(R.string.mobile_all_logs, R.string.mobile_log_info, R.string.mobile_log_warn,
        R.string.mobile_log_error, R.string.mobile_log_debug)
        else listOf(R.string.mobile_route_all, R.string.mobile_via_proxy, R.string.mobile_via_direct)
    var pages by remember(query, core, filter) { mutableIntStateOf(1) }
    val source = if (logs) "logs" else id
    var rows by remember(source, core, filter, query) { mutableStateOf<List<TimelineRow>>(emptyList()) }
    var count by remember(source, core, filter, query) { mutableIntStateOf(0) }
    var processing by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf(false) }
    var disconnectAll by remember(id) { mutableStateOf(false) }
    var convert by remember(id) { mutableStateOf<JSONObject?>(null) }
    var refresh by remember { mutableIntStateOf(0) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(client.ready, source, core, query, filter, pages, paused, refresh) {
        if (!client.ready) return@LaunchedEffect
        if (paused && rows.isNotEmpty()) {
            processing = false
            return@LaunchedEffect
        }
        processing = true
        if (query.isNotBlank()) delay(160)
        while (isActive) {
            val next = mutableListOf<TimelineRow>()
            val seen = mutableMapOf<String, Int>()
            var unavailable = false
            for (page in 0 until pages) {
                val result = if (logs) client.request("logs", "core" to core, "level" to codes[filter],
                    "search" to query, "offset" to next.size)
                else client.request("connections", "route" to filter, "search" to query, "offset" to next.size)
                if (result == null || result.text("error").isNotEmpty()) {
                    unavailable = true
                    break
                }
                count = result.optInt("count")
                val batch = result.array("rows").objects()
                for (obj in batch) {
                    next += if (logs) {
                        val time = obj.optLong("time")
                        val level = obj.text("level")
                        val message = obj.text("message")
                        val hash = "$time-$level-${message.hashCode()}"
                        val index = seen[hash] ?: 0
                        seen[hash] = index + 1
                        TimelineRow("$hash-$index", clock.format(Date(time * 1000)) + "   " + level, message)
                    } else TimelineRow(
                        obj.text("id"), obj.text("host").ifEmpty { obj.text("network") },
                        listOf("process", "rule", "chain").map { obj.text(it) }.filter(String::isNotEmpty).joinToString("  ·  "),
                        "↓ " + bytesLabel(obj.optLong("down")) + "   ↑ " + bytesLabel(obj.optLong("up"))
                    )
                }
                if (batch.isEmpty() || next.size >= count) break
            }
            failed = unavailable
            if (!unavailable) rows = next.distinctBy(TimelineRow::key)
            processing = false
            if (paused) break
            delay(1200)
        }
    }
    if (logs) {
        Row(Modifier.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            LiteSegments(listOf(tr(R.string.mobile_app), tr(R.string.mobile_kernel)), if (core) 1 else 0,
                Modifier.weight(1f), compact = true, onCanvas = true) { core = it == 1 }
            Spacer(Modifier.width(8.dp))
            LiteTool(report, tone = Tone.Accent) { Text(tr(R.string.mobile_output)) }
        }
    }
    Row(Modifier.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f)) {
            LiteField(query, tr(R.string.search), search = true, onCanvas = true) { query = it }
        }
        Spacer(Modifier.width(8.dp))
        LiteTool({ paused = !paused }) { Text(tr(if (paused) R.string.mobile_resume else R.string.mobile_pause)) }
    }
    Row(Modifier.fillMaxWidth().padding(bottom = 8.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Box(Modifier.weight(1f)) {
            ChoiceMenu("", labels.map { tr(it) }, filter) { filter = it }
        }
        Caption(count.toString())
        if (!logs && rows.isNotEmpty()) {
            LiteTool({ disconnectAll = true }, enabled = !failed && !paused, tone = Tone.Danger) {
                Text(tr(R.string.close_all))
            }
        }
    }
    if (logs) {
        Caption(tr(R.string.log_diagnostic_privacy))
        Spacer(Modifier.height(4.dp))
    }
    if (failed) EmptyHint(tr(if (logs) R.string.mobile_service_failed else R.string.mobile_connection_error),
        Modifier.fillMaxSize().padding(bottom = bottom)) {
        LiteTool({ paused = false; refresh++ }) { Text(tr(R.string.mobile_retry)) }
    }
    else if (rows.isEmpty()) EmptyHint(tr(when {
        processing -> R.string.mobile_loading
        query.isNotEmpty() || filter > 0 -> R.string.mobile_none
        logs -> R.string.mobile_no_logs
        else -> R.string.mobile_no_connections
    }), Modifier.fillMaxSize().padding(bottom = bottom))
    else Feed(bottom) {
        items(rows, key = TimelineRow::key) { row ->
            Panel(contentPadding = PaddingValues(14.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(row.title, Modifier.weight(1f), fontWeight = FontWeight.SemiBold,
                        fontSize = 14.sp, color = palette.primary, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    if (logs) LiteTool({ copyLog(context, client, row) }) { Text(tr(R.string.log_copy)) }
                }
                if (row.detail.isNotBlank()) {
                    Spacer(Modifier.height(6.dp))
                    Caption(row.detail)
                }
                if (!logs) {
                    Spacer(Modifier.height(6.dp))
                    Caption(row.extra)
                    Row(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        LiteTool({
                            scope.launch { convert = client.request("rule_for_connection", "profile" to id, "id" to row.key) }
                        }, Modifier.weight(1f), enabled = !paused && id.isNotEmpty()) { Text(tr(R.string.mobile_make_rule)) }
                        LiteTool({ client.send("close_connection", "id" to row.key) { refresh++ } },
                            Modifier.weight(1f), enabled = !paused && row.key.isNotEmpty(),
                            tone = Tone.Danger) { Text(tr(R.string.mobile_end_connection)) }
                    }
                }
            }
        }
        if (count > rows.size && !paused) item {
            LiteTool({ pages++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
        }
    }
    if (disconnectAll) LiteDialog(tr(R.string.confirm_close), { disconnectAll = false }) {
        Caption(tr(R.string.mobile_close_scope))
        DialogFooter {
            LiteTool({ disconnectAll = false }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            LiteAction({
                client.send("close_all", "profile" to id, "confirmed" to true) { disconnectAll = false; refresh++ }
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
        app.isEmpty() -> false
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
            Targets(data.array("rows").strings(), data.getInt("count")), current, id, close)
    }
}
