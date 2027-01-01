package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.ServiceClient
import app.clashlite.android.array
import app.clashlite.android.objects
import app.clashlite.android.text
import app.clashlite.ui.*
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject

internal data class ReviewResult(
    val syntax: Boolean, val blocked: Boolean, val kernel: String,
    val pending: Int, val errors: Int, val warnings: Int, val changes: Int
) {
    val passed get() = syntax && !blocked && kernel == "passed" && pending == 0 && errors == 0
    val canReview get() = syntax && !blocked && pending > 0 && errors == 0
    val summary get() = "ClashLite · config_check\nsyntax=$syntax blocked=$blocked kernel=$kernel pending=$pending\nerrors=$errors warnings=$warnings changes=$changes"

    companion object {
        fun from(v: JSONObject) = ReviewResult(v.optBoolean("syntax"), v.optBoolean("blocked", true),
            v.text("kernel").takeIf { it in listOf("passed", "failed", "unavailable") } ?: "skipped",
            v.optInt("pending"), v.optInt("errors"), v.optInt("warnings"), v.optInt("changes"))
    }
}

private class ConfigReview(val client: ServiceClient, val id: String, val draft: Long?) {
    private val binding = client.generation
    private var ticket = 0L
    private var revision = -1L
    private var ipv6 = false
    var page by mutableStateOf<JSONObject?>(null)
    var waiting by mutableStateOf(false)
    val newRequest get() = revision == -1L
    val stale get() = binding != client.generation || !client.ready ||
        revision != client.state.results || ipv6 != client.state.ipv6

    private suspend fun send(args: JSONObject) =
        client.request("config_check", "id" to id, "command" to args)

    suspend fun read(offset: Int = 0, start: Boolean = false, confirm: Int? = null) {
        if (waiting || !client.ready || client.state.busy || (!start && stale)) return
        waiting = true
        page = null
        try {
            if (start || confirm != null) {
                revision = client.state.results
                ipv6 = client.state.ipv6
                val request = if (confirm != null) {
                    JSONObject().put("action", "accept").put("ticket", ticket).put("index", confirm)
                } else JSONObject().put("action", "start").put("draft", draft)
                ticket = send(request)?.getLong("ticket") ?: return
            }
            // The service worker owns the potentially slow kernel check. A
            // single poll never holds the Binder thread waiting for Concord.
            val query = JSONObject().put("action", "page").put("ticket", ticket).put("offset", offset)
            while (!stale) {
                val data = send(query) ?: return
                if (!data.optBoolean("busy")) {
                    if (!stale) page = data
                    return
                }
                delay(260)
            }
        } finally {
            waiting = false
        }
    }

    fun release() {
        if (ticket != 0L && client.ready && binding == client.generation) {
            client.send("config_check", "id" to id, "command" to JSONObject()
                .put("action", "close").put("ticket", ticket))
        }
        ticket = 0
    }
}

@Composable
internal fun ConfigCheck(client: ServiceClient, id: String, draft: Long?, close: () -> Unit) {
    val context = LocalContext.current
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    val review = remember(client, client.generation, id, draft) { ConfigReview(client, id, draft) }
    DisposableEffect(review) { onDispose(review::release) }
    val ready = client.ready && !client.state.busy
    LaunchedEffect(review, ready) { if (ready && review.newRequest) review.read(start = true) }
    val enabled = ready && !review.waiting
    val page = review.page
    val stale = review.stale
    val again: () -> Unit = { scope.launch { review.read(start = true) } }
    if (review.waiting) {
        LinearProgressIndicator(Modifier.fillMaxWidth())
        Caption(tr(R.string.check_running))
    } else if (page == null || stale) {
        if (stale) {
            if (ready && !review.newRequest) LaunchedEffect(review) {
                client.problem(resources.getString(R.string.check_stale))
            }
        } else Caption(tr(R.string.check_no_reply), palette.error)
        LiteTool(again, enabled = enabled) { Text(tr(R.string.mobile_retry)) }
    } else {
        val result = ReviewResult.from(page)
        val offset = page.optInt("offset")
        val count = page.optInt("count")
        val total = page.optInt("total")
        val rows = page.array("rows").objects()
        Row(verticalAlignment = Alignment.CenterVertically) {
            val status = when {
                result.passed -> R.string.check_ok
                result.canReview && result.kernel == "passed" -> R.string.check_pending
                result.kernel == "unavailable" -> R.string.check_unavailable
                else -> R.string.check_failed
            }
            ValueTag(tr(status), if (result.passed) TagTone.Positive else TagTone.Pending)
            Spacer(Modifier.weight(1f))
            IconTool(R.drawable.ic_copy, tr(R.string.check_copy), compact = true) {
                copySensitiveText(context, client, result.summary)
            }
            IconTool(R.drawable.ic_refresh, tr(R.string.check_retry), compact = true, enabled = enabled, onClick = again)
        }
        Caption(tr(if (draft == null) R.string.check_readonly else R.string.check_draft))
        SettingRow(tr(R.string.check_syntax)) { ReviewTag(result.syntax) }
        SettingDivider()
        SettingRow(tr(R.string.check_policy)) {
            if (!result.syntax) Caption(tr(R.string.check_skipped))
            else if (result.canReview) ValueTag(tr(R.string.check_waiting, result.pending), TagTone.Pending)
            else ReviewTag(!result.blocked)
        }
        SettingDivider()
        SettingRow("Concord") {
            when (result.kernel) {
                "unavailable" -> Caption(tr(R.string.check_unavailable))
                "skipped" -> Caption(tr(R.string.check_skipped))
                else -> ReviewTag(result.kernel == "passed")
            }
        }
        Caption(tr(R.string.check_totals, result.errors, result.warnings, result.changes))
        if (total > count) Caption(tr(R.string.check_clipped, count, total))
        rows.forEachIndexed { i, item ->
            if (i > 0) SettingDivider()
            ReviewLine(item, enabled && result.canReview) { index ->
                scope.launch { review.read(confirm = index) }
            }
        }
        if (count > rows.size) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                LiteTool({ scope.launch { review.read(page.optInt("previous")) } },
                    enabled = enabled && offset > 0, tone = Tone.Plain) { Text(tr(R.string.mobile_prev_page)) }
                Caption("${offset + 1}–${offset + rows.size} / $count")
                LiteTool({ scope.launch { review.read(offset + rows.size) } },
                    enabled = enabled && offset + rows.size < count, tone = Tone.Plain) { Text(tr(R.string.mobile_next_page)) }
            }
        }
    }
    DialogFooter { DialogAction(close, tone = Tone.Secondary) { Text(tr(R.string.done)) } }
}

@Composable
private fun ReviewTag(ok: Boolean) {
    if (ok) ValueTag(tr(R.string.check_ok), TagTone.Positive)
    else Caption(tr(R.string.check_failed), palette.error)
}

@Composable
private fun ReviewLine(row: JSONObject, canReview: Boolean, accept: (Int) -> Unit) {
    val field = row.text("field")
    if (row.text("kind") == "confirm") {
        val detail = when (field.substringAfterLast('.')) {
            "interface-name" -> R.string.check_interface
            "routing-mark" -> R.string.check_route_mark
            else -> R.string.check_agree_note
        }
        SettingRow(field, tr(detail)) {
            LiteTool({ accept(row.getInt("index")) }, enabled = canReview) { Text(tr(R.string.check_agree)) }
        }
    } else {
        val description = when (row.text("reason")) {
            "added" -> R.string.check_added
            "removed" -> R.string.check_removed
            "modified" -> R.string.check_modified
            "duplicate" -> R.string.check_duplicate
            "alias" -> R.string.check_alias
            "indent" -> R.string.check_indent
            "multiple" -> R.string.check_multiple
            "limit" -> R.string.check_limit
            "mapping" -> R.string.check_mapping
            "syntax" -> R.string.check_invalid_yaml
            "port" -> R.string.check_port
            "type" -> R.string.check_type
            "accepted" -> R.string.check_accepted
            "sensitive" -> R.string.check_sensitive
            "unsupported" -> R.string.check_unsupported
            "lan" -> R.string.check_lan
            "required" -> R.string.check_required
            else -> R.string.check_value
        }
        val detail = if (row.optInt("line") > 0) tr(R.string.check_location, row.optInt("line"), row.optInt("column")) else field
        Column(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
            Text(tr(description), style = MaterialTheme.typography.bodyMedium,
                color = if (row.text("kind") == "error") palette.error else palette.onSurface)
            Caption(detail)
        }
    }
}
