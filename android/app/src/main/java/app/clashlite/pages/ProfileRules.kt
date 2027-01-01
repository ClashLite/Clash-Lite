package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Leave an invalid editor exactly once, with the notice above the remaining window. */
@Composable
internal fun ExpiredEditor(client: ServiceClient, close: () -> Unit, message: Int = R.string.overlay_changed) {
    val text = tr(message)
    val done by rememberUpdatedState(close)
    LaunchedEffect(Unit) {
        client.problem(text)
        done()
    }
}

internal class RouteSave(val pending: Boolean, val current: Boolean,
                         val send: (String, Array<out Pair<String, Any?>>) -> Unit) {
    fun submit(op: String, vararg fields: Pair<String, Any?>) = send(op, fields)
}

/** Keep both dialogs and typed values alive until the shared service confirms the write. */
@Composable
internal fun rememberRouteSave(client: ServiceClient, opened: Long, close: () -> Unit): RouteSave {
    val state = client.state
    val generation = remember { client.generation }
    var base by remember(opened) { mutableLongStateOf(opened) }
    val current = generation == client.generation && state.acceptsRouteDraft(base)
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    var waiting by remember(state.id) { mutableStateOf<Long?>(null) }
    var submitting by remember(state.id) { mutableStateOf(false) }
    val done by rememberUpdatedState(close)
    LaunchedEffect(state.results, state.busy, waiting, state.lastOk) {
        val previous = waiting ?: return@LaunchedEffect
        when (editResult(previous, state.results, state.busy, state.lastOk)) {
            EditResult.Waiting -> return@LaunchedEffect
            EditResult.Saved -> done()
            EditResult.Failed -> if (!state.saveFailed) base = state.results
            EditResult.Changed -> {
                client.problem(resources.getString(R.string.overlay_changed))
                done()
            }
        }
        waiting = null
    }
    LaunchedEffect(waiting) {
        if (waiting == null) return@LaunchedEffect
        delay(30_000)
        waiting = null
        client.problem(resources.getString(R.string.mobile_timeout))
    }
    return RouteSave(!client.ready || state.busy || submitting || waiting != null, current) { op, fields ->
        if (current && client.ready && !client.state.busy && !submitting && waiting == null) {
            submitting = true
            scope.launch {
                // Send exactly the revision that was validated when rendering the button.
                val previous = state.results
                try {
                    // 覆写与普通分流使用同一份保存回执，覆写的版本号位于 command 内。
                    val result = if (op == "overlay") client.overlay(state.id, "apply", "version" to previous, *fields)
                        else client.request(op, "version" to previous, *fields)
                    if (result?.optBoolean("accepted") == true) waiting = previous
                } finally { submitting = false }
            }
        }
    }
}

internal data class SourceRule(
    val slot: Int, val number: Int, val scope: String, val line: String,
    val original: String, val assigned: String, val process: String, val revision: Long, val version: Long
) {
    val target get() = assigned.ifEmpty { original }
    val editable get() = original.isNotEmpty() || process.isNotEmpty()
    val location get() = if (scope.isBlank()) "#$number" else "$scope · #$number"
}

private data class SourceRules(val items: List<SourceRule>, val count: Int, val total: Int)

private suspend fun ServiceClient.profileRules(
    state: Overview, query: String, category: Int, changed: Boolean, pages: Int
): SourceRules? {
    val items = mutableListOf<SourceRule>()
    var count = 0
    var total = 0
    for (page in 0 until pages) {
        val reply = request("profile_rules", "id" to state.id, "search" to query, "category" to category,
            "changed" to changed, "offset" to items.size) ?: return null
        val revision = reply.getLong("revision")
        val version = reply.getLong("version")
        if (items.isNotEmpty() && (revision != items.first().revision || version != items.first().version)) return null
        val rows = reply.array("rows").objects()
        for (row in rows) items += SourceRule(row.getInt("slot"), row.getInt("index"), row.text("scope"),
            row.text("line"), row.text("original"), row.text("target"), row.text("process"), revision, version)
        count = reply.getInt("count")
        total = reply.getInt("total")
        if (rows.isEmpty() || items.size >= count) break
    }
    return SourceRules(items, count, total)
}

@Composable
internal fun ProfileRulesSheet(client: ServiceClient, targets: Targets, close: () -> Unit) {
    val state = client.state
    var category by remember { mutableIntStateOf(0) }
    var query by remember { mutableStateOf("") }
    var changed by remember { mutableStateOf(false) }
    var selected by remember { mutableStateOf<SourceRule?>(null) }
    var pages by remember(query, category, changed) { mutableIntStateOf(1) }
    var data by remember(query, category, changed) { mutableStateOf<SourceRules?>(null) }
    var retry by remember { mutableIntStateOf(0) }
    var failed by remember { mutableStateOf(false) }
    LaunchedEffect(client.ready, state.id, state.rulesRevision, state.results, query, category, changed, pages, retry) {
        if (!client.ready) return@LaunchedEffect
        if (query.isNotBlank()) delay(150)
        val next = client.profileRules(state, query.trim(), category, changed, pages)
        failed = next == null
        if (next != null) data = next
    }
    val current = data
    LiteSheet(tr(R.string.rule_original_title), close, secure = true) {
        Spacer(Modifier.height(12.dp))
        LiteField(query, tr(R.string.search), search = true) { query = it }
        Spacer(Modifier.height(8.dp))
        ChoiceMenu("", listOf(tr(R.string.all), tr(R.string.rule_category_process),
            tr(R.string.rule_category_site), tr(R.string.rule_category_net)), category) { category = it }
        Toggle(tr(R.string.rule_modified_only), changed) { changed = it }
        when {
            failed -> LiteTool({ retry++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_retry)) }
            current == null -> LinearProgressIndicator(Modifier.fillMaxWidth())
            current.items.isEmpty() -> Box(Modifier.fillMaxWidth().padding(vertical = 16.dp),
                contentAlignment = Alignment.Center) {
                Caption(tr(if (current.total == 0) R.string.rule_empty_profile else R.string.no_results))
            }
            else -> {
                Caption("${current.items.size}/${current.count}")
                LazyColumn(Modifier.fillMaxWidth().heightIn(max = 360.dp)) {
                    itemsIndexed(current.items, key = { _, row -> row.slot }) { pos, row ->
                        if (pos > 0) SettingDivider()
                        SettingRow(row.line, row.location, open = { selected = row }) {
                            if (row.assigned.isNotEmpty()) ValueTag(targetLabel(row.assigned), arrow = R.drawable.ic_arrow_right_01)
                            else if (row.editable) Glyph(R.drawable.ic_arrow_right_01, size = 16.dp)
                            else Caption(tr(R.string.rule_cannot_change))
                        }
                    }
                    if (current.items.size < current.count) item {
                        LiteTool({ pages++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
                    }
                }
            }
        }
    }
    selected?.let { rule ->
        if (rule.process.isNotEmpty()) RouteEditor(client, rule.process, true, targets,
            rule.assigned.takeIf { it.isNotEmpty() }, state.id, rule.version) { selected = null }
        else SourceRuleEditor(client, targets, rule) { selected = null }
    }
}

@Composable
private fun SourceRuleEditor(client: ServiceClient, targets: Targets, row: SourceRule, close: () -> Unit) {
    var target by remember(row) { mutableStateOf(row.target) }
    val save = rememberRouteSave(client, row.version, close)
    val current = save.current && client.state.rulesRevision == row.revision
    if (!current && !save.pending) return ExpiredEditor(client, close)
    fun set(value: String?) {
        save.submit("retarget", "id" to client.state.id, "slot" to row.slot, "target" to value,
            "revision" to row.revision)
    }
    LiteDialog(tr(R.string.rule_retarget_title), close, secure = true) {
        Caption(row.location)
        Text(row.line)
        when {
            !row.editable -> Caption(tr(R.string.rule_cannot_change))
            else -> {
                if (row.assigned.isNotEmpty()) StatusTag(tr(R.string.rule_status_custom))
                RouteChoice(client, targets, true, target) { target = it }
                if (row.assigned.isNotEmpty()) {
                    LiteTool({ set(null) }, Modifier.fillMaxWidth(), enabled = current && !save.pending,
                        tone = Tone.Secondary) { Text(tr(R.string.rule_restored) + " · " + targetLabel(row.original)) }
                }
                LiteAction({ set(target) }, Modifier.fillMaxWidth(),
                    enabled = !save.pending && current && target.isNotBlank() && target != row.target) {
                    Text(tr(R.string.save))
                }
            }
        }
    }
}
