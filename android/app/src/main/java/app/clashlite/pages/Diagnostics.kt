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

import app.clashlite.home.bytesLabel
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.PersistableBundle

private data class TimelineRow(val key: String, val title: String, val detail: String, val extra: String = "")

internal fun copySensitiveText(context: Context, client: ServiceClient, text: String) {
    val copied = runCatching {
        val clip = ClipData.newPlainText("ClashLite", text)
        clip.description.extras = PersistableBundle().apply {
            putBoolean("android.content.extra.IS_SENSITIVE", true)
        }
        requireNotNull(context.getSystemService(ClipboardManager::class.java)).setPrimaryClip(clip)
    }
    if (copied.isSuccess) client.success(context.getString(R.string.copied))
    else client.problem(context.getString(R.string.log_copy_failed))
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
    var pages by remember(query, filter) { mutableIntStateOf(1) }
    var rows by remember(filter, query) { mutableStateOf<List<TimelineRow>>(emptyList()) }
    var count by remember(filter, query) { mutableIntStateOf(0) }
    var processing by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf(false) }
    var disconnectAll by remember { mutableStateOf(false) }
    var convert by remember { mutableStateOf<JSONObject?>(null) }
    var refresh by remember { mutableIntStateOf(0) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(query, filter, pages, paused, refresh) {
        if (!client.ready || id.isEmpty() || owner.core <= 0L) return@LaunchedEffect
        if (paused && rows.isNotEmpty()) {
            processing = false
            return@LaunchedEffect
        }
        processing = true
        if (query.isNotBlank()) delay(160)
        while (isActive && client.ready && client.generation == owner.binding) {
            val next = mutableListOf<TimelineRow>()
            var unavailable = false
            for (page in 0 until pages) {
                val result = client.request("connections", "route" to filter, "search" to query, "offset" to next.size)
                if (result == null || result.text("error").isNotEmpty()) {
                    unavailable = true
                    break
                }
                // A page from the new core can arrive before the next status sample.
                if (!owner.owns(result.text("active"), result.optLong("core_generation"))) {
                    disconnectAll = false
                    convert = null
                    rows = emptyList()
                    count = 0
                    processing = false
                    return@LaunchedEffect
                }
                count = result.optInt("count")
                val batch = result.array("rows").objects()
                for (obj in batch) {
                    next += TimelineRow(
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
        if (rows.isNotEmpty()) {
            LiteTool({ disconnectAll = true }, enabled = !failed && !paused, tone = Tone.Danger) {
                Text(tr(R.string.close_all))
            }
        }
    }
    if (failed) EmptyHint(tr(R.string.mobile_connection_error),
        Modifier.fillMaxSize().padding(bottom = bottom)) {
        LiteTool({ paused = false; refresh++ }) { Text(tr(R.string.mobile_retry)) }
    }
    else if (rows.isEmpty()) EmptyHint(tr(when {
        processing -> R.string.mobile_loading
        query.isNotEmpty() || filter > 0 -> R.string.mobile_none
        else -> R.string.mobile_no_connections
    }), Modifier.fillMaxSize().padding(bottom = bottom))
    else Feed(bottom) {
        items(rows, key = TimelineRow::key) { row ->
            Panel(contentPadding = PaddingValues(14.dp), contentSpacing = CardContentGap) {
                Text(row.title, fontWeight = FontWeight.SemiBold,
                    fontSize = 14.sp, color = palette.primary, maxLines = 2, overflow = TextOverflow.Ellipsis)
                if (row.detail.isNotBlank()) Caption(row.detail)
                Caption(row.extra)
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    LiteTool({
                        scope.launch {
                            convert = client.request("rule_for_connection", "profile" to id,
                                "core_generation" to owner.core, "id" to row.key)
                        }
                    }, Modifier.weight(1f), enabled = !paused && id.isNotEmpty()) { Text(tr(R.string.mobile_make_rule)) }
                    LiteTool({
                        client.send("close_connection", "profile" to id,
                            "core_generation" to owner.core, "id" to row.key) { refresh++ }
                    },
                        Modifier.weight(1f), enabled = !paused && row.key.isNotEmpty(),
                        tone = Tone.Danger) { Text(tr(R.string.mobile_end_connection)) }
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
