package app.clashlite.pages

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import org.json.JSONObject

internal data class LogQuery(
    val core: Boolean, val mask: Int, val search: String, val ascending: Boolean, val collapse: Boolean
) {
    fun json(): JSONObject = JSONObject().put("core", core).put("mask", mask).put("search", search)
        .put("ascending", ascending).put("collapse", collapse)
}

internal const val LogAll = 15
internal const val LogDefaultCore = 14
internal fun selectLogLevel(current: Int, bit: Int, core: Boolean): Int = when {
    bit == 0 -> LogAll
    !core -> bit
    else -> (current xor bit) and LogAll
}

private data class LogItem(
    val key: String, val index: Int, val time: Long, val level: String, val message: String, val repeat: Int
)
private data class LogBatch(
    val frame: Long, val items: List<LogItem>, val count: Int, val total: Int, val levels: List<Int>
)

private suspend fun ServiceClient.logs(query: LogQuery, frame: Long?, pages: Int): LogBatch? {
    var result: JSONObject? = null
    var token = frame
    val items = mutableListOf<LogItem>()
    val seen = mutableMapOf<String, Int>()
    for (i in 0 until pages) {
        val page = request("logs", "frame" to token, "query" to query.json(), "offset" to items.size) ?: return null
        token = page.getLong("frame")
        result = page
        val entries = page.array("rows").objects()
        for (entry in entries) {
            val time = entry.getLong("time")
            val level = entry.text("level")
            val message = entry.text("message")
            val hash = "$time-$level-${message.hashCode()}"
            val duplicate = seen[hash] ?: 0
            seen[hash] = duplicate + 1
            items.add(LogItem("$hash-$duplicate", entry.getInt("index"), time, level, message, entry.getInt("repeat")))
        }
        if (entries.isEmpty() || items.size >= page.getInt("count")) break
    }
    return result?.let {
        val counts = it.array("levels")
        LogBatch(it.getLong("frame"), items, it.getInt("count"), it.getInt("total"), List(5) { n -> counts.optInt(n) })
    }
}

@Composable
internal fun LogPage(client: ServiceClient, bottom: Dp) {
    val context = LocalContext.current
    val resources = LocalResources.current
    val clock = remember(androidx.compose.ui.platform.LocalConfiguration.current.locales[0]) {
        DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.MEDIUM)
    }
    val write = rememberReportWriter(client)
    val scope = rememberCoroutineScope()
    var core by rememberSaveable { mutableStateOf(false) }
    var appMask by rememberSaveable { mutableIntStateOf(LogAll) }
    var coreMask by rememberSaveable { mutableIntStateOf(LogDefaultCore) }
    var ascending by rememberSaveable { mutableStateOf(false) }
    var collapse by rememberSaveable { mutableStateOf(true) }
    var search by remember { mutableStateOf("") }
    var paused by remember { mutableStateOf<Long?>(null) }
    var showLevels by remember { mutableStateOf(false) }
    var showActions by remember { mutableStateOf(false) }
    var clear by remember { mutableStateOf(false) }
    var detail by remember { mutableStateOf<String?>(null) }
    val mask = if (core) coreMask else appMask
    val query = LogQuery(core, mask, search.trim(), ascending, collapse)
    var pages by remember(query) { mutableIntStateOf(1) }
    var refresh by remember { mutableIntStateOf(0) }
    var data by remember(query, refresh) { mutableStateOf<LogBatch?>(null) }
    var failed by remember(query, refresh) { mutableStateOf(false) }
    val snapshot = data
    val hold = showActions || showLevels || clear || detail != null
    LaunchedEffect(client.generation, client.ready, query, pages, paused, refresh, hold) {
        if (!client.ready) {
            paused = null
            data = null
            detail = null
            return@LaunchedEffect
        }
        if (hold && data != null) return@LaunchedEffect
        if (query.search.isNotEmpty() && data == null) delay(160)
        val epoch = client.generation
        while (isActive && client.ready && client.generation == epoch) {
            val next = client.logs(query, paused, pages)
            if (next == null) { failed = true; break }
            data = next
            failed = false
            if (paused != null || hold) break
            delay(1200)
        }
    }
    val labels = listOf(R.string.mobile_all_logs, R.string.mobile_log_debug, R.string.mobile_log_info,
        R.string.mobile_log_warn, R.string.mobile_log_error)
    val single = if (mask.countOneBits() == 1) mask.countTrailingZeroBits() + 1 else 0
    val label = if (single > 0 || mask == LogAll) tr(labels[single]) else quantityText(R.plurals.log_n_levels, mask.countOneBits())
    fun openLine(item: LogItem, copy: Boolean) {
        if (snapshot == null) return
        scope.launch {
            val line = client.request("log_line", "query" to query.json(), "frame" to snapshot.frame,
                "index" to item.index)?.text("text")?.trimEnd() ?: return@launch
            if (copy) copySensitiveText(context, client, line) else detail = line
        }
    }
    Feed(bottom, floatingTabs = true, floatingBar = {
        Row(Modifier.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            LiteSegments(listOf(tr(R.string.mobile_app), tr(R.string.mobile_kernel)), if (core) 1 else 0,
                Modifier.weight(1f), compact = true, onCanvas = true) { core = it == 1 }
            Spacer(Modifier.width(8.dp))
            IconTool(R.drawable.ic_sliders_horizontal, tr(R.string.log_options)) { showActions = true }
        }
        Row(Modifier.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) {
                LiteField(search, tr(R.string.search), search = true, onCanvas = true) { search = it }
            }
            Spacer(Modifier.width(8.dp))
            LiteTool({ paused = if (paused != null) null else snapshot?.frame },
                enabled = paused != null || snapshot != null) {
                Text(tr(if (paused != null) R.string.mobile_resume else R.string.mobile_pause))
            }
        }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) { ChoiceAnchor("", label, showLevels, { showLevels = true }, onCanvas = true) {} }
            IconTool(if (ascending) R.drawable.ic_arrow_up_01 else R.drawable.ic_arrow_down_01,
                tr(if (ascending) R.string.log_order_new else R.string.log_order_old)) { ascending = !ascending }
            Caption(quantityText(R.plurals.log_count, snapshot?.total ?: 0))
        }
    }) {
        if (failed) {
            item("failure") {
                EmptyHint(tr(R.string.mobile_service_failed), Modifier.fillParentMaxHeight()) {
                    LiteTool({ paused = null; refresh++ }) { Text(tr(R.string.mobile_retry)) }
                }
            }
            return@Feed
        }
        if (snapshot == null || snapshot.items.isEmpty()) {
            item("empty") {
                EmptyHint(tr(when {
                    snapshot == null -> R.string.mobile_loading
                    query.search.isNotEmpty() || mask != LogAll && mask != LogDefaultCore -> R.string.mobile_none
                    else -> R.string.mobile_no_logs
                }), Modifier.fillParentMaxHeight())
            }
            return@Feed
        }
        items(snapshot.items, key = LogItem::key) { item ->
            Panel(contentPadding = PaddingValues(14.dp), contentSpacing = CardContentGap) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f).clickable(onClickLabel = tr(R.string.log_full)) { openLine(item, false) },
                        verticalArrangement = Arrangement.spacedBy(CardContentGap)) {
                        val color = when (item.level) {
                            "ERROR" -> readableInk(palette.error, palette.surface)
                            "WARN" -> readableInk(palette.amber, palette.surface)
                            else -> palette.onSurfaceVariant
                        }
                        Text(clock.format(Date(item.time * 1000)) + "   " + item.level,
                            fontWeight = FontWeight.SemiBold, fontSize = 13.sp, color = color)
                        Caption(item.message)
                    }
                    if (item.repeat > 1) StatusTag("×" + item.repeat)
                    IconTool(R.drawable.ic_copy, tr(R.string.log_copy), compact = true) { openLine(item, true) }
                }
            }
        }
        if (snapshot.count > snapshot.items.size) item {
            LiteTool({ pages++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
        }
    }
    if (showLevels) LiteSheet(tr(R.string.log_levels), { showLevels = false }) {
        val choices = if (core) listOf(0, 1, 2, 3, 4) else listOf(0, 2, 3, 4)
        choices.forEachIndexed { position, i ->
            if (position > 0) SettingDivider()
            val bit = if (i == 0) 0 else 1 shl (i - 1)
            val selected = when {
                bit == 0 -> mask == LogAll
                core -> mask and bit != 0
                else -> mask == bit
            }
            val title = tr(labels[i]) + " · " + (snapshot?.levels?.getOrNull(i) ?: 0)
            fun toggle() {
                val next = selectLogLevel(mask, bit, core)
                if (next == 0) client.say(resources.getString(R.string.log_level_zero))
                else if (core) coreMask = next
                else { appMask = next; showLevels = false }
            }
            if (core && i > 0) Toggle(title, selected) { toggle() }
            else LiteMenuOption(title, selected, onClick = ::toggle)
        }
        if (core) LiteAction({ showLevels = false }, Modifier.fillMaxWidth()) { Text(tr(R.string.done)) }
    }
    if (showActions) LiteSheet(tr(R.string.log_options), { showActions = false }) {
        Toggle(tr(R.string.log_merge_repeats), collapse) { collapse = it }
        SettingDivider()
        if (snapshot != null && (snapshot.levels.firstOrNull() ?: 0) > 0) {
            SettingRow(tr(if (core) R.string.log_export_core else R.string.log_export_app),
                tr(R.string.log_source_scope),
                open = { write(ReportFilter(query, snapshot.frame, source = true)); showActions = false }) {
                Glyph(R.drawable.ic_arrow_right_01, size = 16.dp)
            }
            SettingDivider()
        }
        if (snapshot != null && snapshot.total > 0) {
            SettingRow(tr(R.string.log_filtered), quantityText(R.plurals.log_filtered_note, snapshot.total),
                open = { write(ReportFilter(query, snapshot.frame)); showActions = false }) {
                Glyph(R.drawable.ic_arrow_right_01, size = 16.dp)
            }
            SettingDivider()
        }
        SettingRow(tr(R.string.log_diagnostic_export), tr(R.string.log_diagnostic_privacy),
            open = { write(null); showActions = false }) {
            Glyph(R.drawable.ic_arrow_right_01, size = 16.dp)
        }
        SettingDivider()
        SheetAction(R.drawable.ic_delete_02, tr(R.string.log_all_clear), danger = true) {
            showActions = false
            clear = true
        }
    }
    if (clear) LiteDialog(tr(R.string.log_all_clear), { clear = false }) {
        Caption(tr(R.string.log_all_confirm))
        DialogFooter {
            DialogAction({ clear = false }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            DialogAction({
                client.send("clear_logs", "confirmed" to true) {
                    clear = false; paused = null; refresh++
                    client.success(resources.getString(R.string.log_cleared))
                }
            }, tone = Tone.Danger) { Text(tr(R.string.log_all_clear)) }
        }
    }
    detail?.let { line ->
        LiteDialog(tr(R.string.log_full), { detail = null }, secure = true) {
            SelectionContainer { Text(line) }
            Caption(tr(R.string.log_share_hint))
            LiteTool({ copySensitiveText(context, client, line) }, Modifier.fillMaxWidth()) { Text(tr(R.string.log_copy)) }
        }
    }
}
