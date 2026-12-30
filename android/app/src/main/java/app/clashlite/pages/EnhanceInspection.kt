package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import org.json.JSONObject

internal sealed class ExtensionInspection(val title: Int) {
    data object Library : ExtensionInspection(R.string.enhance_impact)
    class History(val id: String, val index: Int) : ExtensionInspection(R.string.history)
    class Changes(val job: Long) : ExtensionInspection(R.string.enhance_changes_show)

    fun query(ticket: Long, offset: Int) = when (this) {
        Library -> ExtensionAction("precheck_page", "ticket" to ticket, "offset" to offset)
        is History -> ExtensionAction("history", "id" to id, "index" to index)
        is Changes -> ExtensionAction("changes", "job" to job, "offset" to offset)
    }
}

private class Report(
    val client: ServiceClient, val profile: String?, val version: Long,
    val inspection: ExtensionInspection
) {
    private val generation = client.generation
    private val library = client.state.results
    private var ticket = 0L
    private var disposed = false
    private val names = mutableMapOf<String, String>()
    private var read = 0
    var done by mutableIntStateOf(0)
    var total by mutableIntStateOf(0)
    val stale get() = generation != client.generation || !client.ready || library != client.state.results

    fun close() {
        disposed = true
        if (ticket > 0 && client.ready && generation == client.generation) {
            client.send("enhance", "command" to ExtensionAction("close_precheck", "ticket" to ticket).command())
        }
        ticket = 0
    }

    private suspend fun start(): Boolean {
        // If the dialog closes while Binder returns the ticket, cancel that
        // exact job. A belated close must not cancel a newer review.
        withContext(NonCancellable) {
            val result = client.extension(null, version, ExtensionAction("precheck", "confirmed" to true))
            ticket = result?.optLong("ticket") ?: 0
            total = result?.optInt("count") ?: 0
            if (disposed) close()
        }
        return ticket > 0 && !disposed
    }

    suspend fun load(offset: Int): JSONObject? {
        if (inspection === ExtensionInspection.Library && ticket == 0L && !start()) return null
        while (!disposed && !stale) {
            val data = client.extension(profile, version, inspection.query(ticket, offset)) ?: return null
            if (!data.optBoolean("busy")) {
                if (inspection === ExtensionInspection.Library && !labels(data)) return null
                return data.takeUnless { stale || disposed }
            }
            done = data.optInt("done")
            delay(300)
        }
        return null
    }

    // The report itself contains IDs only. Reuse existing profile labels in
    // this secure window and discard them when it closes.
    private suspend fun labels(data: JSONObject): Boolean {
        val rows = data.array("rows").objects()
        while (rows.any { it.text("id") !in names }) {
            if (stale) return false
            val chunk = client.request("profiles", "offset" to read) ?: return false
            val items = chunk.array("rows").objects()
            if (items.isEmpty()) return false
            items.forEach { names[it.text("id")] = it.text("name") }
            read += items.size
            if (read >= chunk.optInt("count")) break
        }
        rows.forEach { row -> row.put("name", names[row.text("id")] ?: return false) }
        return true
    }
}

@Composable
internal fun ExtensionReport(
    client: ServiceClient, profile: String?, version: Long, target: ExtensionInspection,
    close: () -> Unit, restore: (ExtensionInspection.History) -> Unit
) {
    var attempt by remember(target) { mutableIntStateOf(if (target === ExtensionInspection.Library) 0 else 1) }
    val report = remember(target, attempt) { Report(client, profile, version, target) }
    var window by remember(report) { mutableStateOf(ResultWindow()) }
    var data by remember(report, window) { mutableStateOf<JSONObject?>(null) }
    var loading by remember(report, window) { mutableStateOf(true) }
    val stale = report.stale || report.version != version
    DisposableEffect(report) { onDispose(report::close) }
    LaunchedEffect(report, window, stale) {
        if (attempt > 0 && !stale) {
            data = report.load(window.offset)
            loading = false
        }
    }
    if (stale && client.ready) return ExpiredEditor(client, close, R.string.check_stale)
    LiteDialog(tr(target.title), close, secure = true) {
        val current = data
        when {
            !client.ready -> LinearProgressIndicator(Modifier.fillMaxWidth())
            attempt == 0 -> {
                Caption(tr(R.string.enhance_impact_note))
                DialogFooter {
                    DialogAction(close, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                    DialogAction({ attempt++ }, enabled = !client.state.busy) { Text(tr(R.string.enhance_impact_start)) }
                }
            }
            loading -> {
                LinearProgressIndicator(Modifier.fillMaxWidth())
                if (report.total > 0) Caption("${report.done} / ${report.total}")
                LiteTool(close) { Text(tr(R.string.cancel)) }
            }
            current == null -> {
                Caption(tr(R.string.check_no_reply), palette.error)
                LiteTool({ attempt++ }, enabled = !client.state.busy) { Text(tr(R.string.mobile_retry)) }
            }
            target is ExtensionInspection.History -> {
                Text(current.text("name"))
                val date = current.optLong("time")
                val kind = ExtensionKind.entries.firstOrNull { it.wire == current.text("kind") }
                val time = if (date in 1..253402300799L)
                    DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.SHORT).format(Date(date * 1000)) else null
                Caption(listOfNotNull(kind?.let { tr(it.label) }, "v${current.optLong("revision")}", time).joinToString(" · "))
                Text(current.text("body"), fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
                LiteAction({ restore(target) }, enabled = !client.state.busy) { Text(tr(R.string.enhance_restore)) }
            }
            else -> {
                val total = current.optInt("count")
                val rows = current.array("rows").objects()
                if (target === ExtensionInspection.Library) {
                    Caption(tr(R.string.enhance_impact_done, total, current.optInt("failed")))
                } else if (current.optBoolean("truncated")) Caption(tr(R.string.enhance_changes_limit, total))
                if (rows.isEmpty()) Caption(tr(R.string.enhance_impact_no_change))
                ResultPaging(window, rows.size, total) { window = it }
                rows.forEachIndexed { index, row ->
                    if (index != 0) SettingDivider()
                    if (target === ExtensionInspection.Library) ImpactRow(row) else ChangeRow(row)
                }
                if (target === ExtensionInspection.Library) LiteTool({ attempt++ }, enabled = !client.state.busy) {
                    Text(tr(R.string.check_retry))
                }
            }
        }
    }
}

@Composable
private fun ImpactRow(row: JSONObject) {
    val message = when (row.text("status")) {
        "ok" -> tr(R.string.enhance_diff, row.optInt("steps"), row.optInt("added"),
            row.optInt("removed"), row.optInt("changed"))
        "no_match" -> tr(R.string.enhance_impact_no_change)
        "skipped" -> tr(R.string.enhance_impact_skip)
        else -> tr(when (row.text("reason")) {
            "source" -> R.string.enhance_impact_source
            "timeout" -> R.string.enhance_check_time
            "script" -> R.string.enhance_impact_js
            else -> R.string.enhance_impact_failed
        })
    }
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(row.text("name"), style = MaterialTheme.typography.bodyMedium)
        Caption(message, if (row.text("status") == "failed") palette.error else palette.onSurfaceVariant)
    }
}

@Composable
private fun ChangeRow(row: JSONObject) {
    val field = row.text("field")
    SettingRow(if (field == "$") tr(R.string.enhance_field_other) else field) {
        val (text, tone) = when (row.text("change")) {
            "added" -> R.string.enhance_change_add to TagTone.Positive
            "removed" -> R.string.enhance_change_remove to TagTone.Pending
            else -> R.string.enhance_change_edit to TagTone.Muted
        }
        ValueTag(tr(text), tone)
    }
}
