package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject

@Composable
internal fun OverlaySheet(client: ServiceClient, start: OverlayStart, close: () -> Unit) {
    val state = client.state
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var section by remember { mutableStateOf(start.section) }
    var search by remember(section) { mutableStateOf(start.editGroup.orEmpty()) }
    var pages by remember(section, search) { mutableIntStateOf(1) }
    var page by remember(section, search) { mutableStateOf<OverlayPage?>(null) }
    var initial by remember { mutableStateOf(true) }
    var baseline by remember { mutableStateOf<OverlayDraft?>(null) }
    var draft by remember { mutableStateOf<OverlayDraft?>(null) }
    var match by remember { mutableStateOf(false) }
    var discard by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf(false) }
    var loading by remember { mutableStateOf(false) }
    var waiting by remember { mutableStateOf<Long?>(null) }
    var failed by remember(section, search) { mutableStateOf(false) }
    var retry by remember { mutableIntStateOf(0) }
    val editing = draft
    val locked = loading || waiting != null || state.busy || !client.ready
    val generation = remember { client.generation }

    fun begin(value: OverlayDraft?) {
        baseline = value
        draft = value
        deleting = false
        discard = false
    }
    if (!locked && generation != client.generation) return ExpiredEditor(client, close)
    if (!locked && editing != null && (!state.acceptsRouteDraft(editing.version) ||
            (deleting && section.nodes && editing.impact?.valid != true))) {
        return ExpiredEditor(client, { begin(null) })
    }
    fun dismiss() {
        when {
            loading || waiting != null -> client.say(context.getString(R.string.mobile_busy))
            match -> match = false
            draft == null -> close()
            draft != baseline -> discard = true
            else -> begin(null)
        }
    }
    suspend fun load(data: OverlayPage, current: OverlaySection, row: OverlayRow) {
        val response = client.overlay(state.id, "read", "version" to data.version, "section" to current.code,
            "index" to row.index) ?: return
        val item = response.optJSONObject("value") ?: return
        val impact = response.optJSONObject("impact")?.let {
            RemovalImpact(it.optInt("rules", -1), it.optInt("groups", -1), it.optInt("chains", -1),
                it.optBoolean("blocked", true))
        }
        if (section == current && client.state.id == state.id) {
            begin(OverlayDraft.open(data, current, row, item).copy(impact = impact))
        }
    }
    fun apply(version: Long, change: JSONObject) {
        if (loading || waiting != null || state.busy) return
        loading = true
        scope.launch {
            try {
                val result = client.overlay(state.id, "apply", "version" to version, "change" to change) ?: return@launch
                when {
                    result.has("line") -> client.problem(context.getString(R.string.overlay_line_error, result.getInt("line")))
                    result.has("issue") -> client.problem(result.text("issue"))
                    result.optBoolean("accepted") -> waiting = result.getLong("version")
                }
            } finally { loading = false }
        }
    }
    // The service may fail to rebuild a profile after accepting a command. Keep the draft until final success.
    LaunchedEffect(waiting, state.results, state.busy, state.lastOk) {
        val previous = waiting ?: return@LaunchedEffect
        when (editResult(previous, state.results, state.busy, state.lastOk)) {
            EditResult.Waiting -> return@LaunchedEffect
            EditResult.Saved -> { begin(null); search = "" }
            EditResult.Failed -> {
                baseline = baseline?.copy(version = state.results)
                draft = draft?.copy(version = state.results)
            }
            EditResult.Changed -> {
                begin(null)
                client.problem(context.getString(R.string.overlay_changed))
            }
        }
        waiting = null
    }
    LaunchedEffect(waiting) {
        if (waiting == null) return@LaunchedEffect
        delay(30_000)
        waiting = null
        client.problem(context.getString(R.string.mobile_timeout))
    }
    LaunchedEffect(client.ready, state.id, section, search, pages, state.results, state.busy, retry) {
        if (!client.ready || state.busy) return@LaunchedEffect
        if (search.isNotEmpty()) delay(150)
        val data = client.overlays(state.id, section, search.trim(), pages)
        failed = data == null
        if (data == null) return@LaunchedEffect
        page = data
        if (initial) {
            initial = false
            if (start.seed != null) begin(OverlayDraft.open(data, section, seed = start.seed))
            if (start.editGroup != null) {
                val exact = data.rows.firstOrNull { it.name == start.editGroup }
                if (exact != null) load(data, section, exact)
            }
        }
    }
    val title = when {
        match -> R.string.overlay_match
        editing?.batch == true -> R.string.overlay_batch
        editing != null && section.nodes -> section.editorTitle(editing.index != null)
        editing != null -> section.label
        section.nodes -> R.string.overlay_nodes
        else -> R.string.overlay_rules
    }
    val data = page
    val proxy = editing?.takeIf { section.nodes && data != null }
    fun add() {
        if (!locked && data != null) begin(OverlayDraft.open(data, section))
    }
    fun open(row: OverlayRow) {
        if (locked || data == null) return
        loading = true
        val current = section
        scope.launch { try { load(data, current, row) } finally { loading = false } }
    }
    fun move(index: Int, to: Int) {
        if (data != null) apply(data.version, JSONObject().put("edit", "move").put("section", section.code)
            .put("index", index).put("to", to))
    }
    LiteSheet(tr(title), ::dismiss, secure = true, scrollBody = proxy == null, leading = {
        if (proxy != null) {
            ProxyEditActions(proxy, locked, { draft = proxy.duplicate() }, { deleting = true })
        } else if (section.nodes && data != null && data.total > 0) {
            IconTool(R.drawable.ic_plus_sign, tr(section.newTitle()), enabled = !locked, onClick = ::add)
        }
    }, footer = {
        if (proxy != null) ProxyEditFooter(locked, proxy.canSubmit(section), ::dismiss) {
            apply(proxy.version, proxy.payload(section))
        }
    }) {
        if (locked) LinearProgressIndicator(Modifier.fillMaxWidth())
        if (waiting != null) Caption(tr(R.string.overlay_wait))
        if (match) {
            OverlayMatch(client)
        } else if (editing != null && data != null) {
            key(editing.index, section) {
                OverlayForm(client, section, data, editing, locked, { draft = it }, { deleting = true },
                    { apply(editing.version, editing.payload(section)) }, ::dismiss)
            }
        } else {
            if (section.nodes) {
                ProxyCatalog(section, data, search, locked, { section = it }, { search = it },
                    ::add, { pages++ }, ::open, ::move)
            } else {
                Spacer(Modifier.height(12.dp))
                val tabs = listOf(OverlaySection.Rule, OverlaySection.Set)
                ScrollableSegments(tabs.map { tr(it.label) }, tabs.indexOf(section), enabled = !locked) { section = tabs[it] }
                Spacer(Modifier.height(10.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.weight(1f)) {
                        LiteField(search, tr(R.string.search), search = true) { search = it }
                    }
                    Spacer(Modifier.width(4.dp))
                    IconTool(R.drawable.ic_plus_sign, tr(R.string.add), enabled = data != null && !locked, onClick = ::add)
                }
            }
            if (data != null && !section.nodes) {
                OverlayRows(section, data, locked, search.isBlank(), { pages++ }, ::open, ::move)
                if (section == OverlaySection.Rule && !locked) {
                    SettingDivider()
                    SheetAction(R.drawable.ic_list, tr(R.string.overlay_batch)) {
                        begin(OverlayDraft(data.version, batch = true))
                    }
                    if (data.total > 0) SheetAction(R.drawable.ic_copy, tr(R.string.overlay_export)) {
                        loading = true
                        scope.launch {
                            try {
                                val rows = mutableListOf<String>()
                                var bytes = 0
                                while (rows.size < data.total) {
                                    val result = client.overlay(state.id, "export", "version" to data.version,
                                        "offset" to rows.size) ?: return@launch
                                    val lines = result.array("rows").strings()
                                    bytes += lines.sumOf { it.toByteArray().size + 1 }
                                    if (lines.isEmpty() || bytes > 256 * 1024) {
                                        client.problem(context.getString(R.string.mobile_large))
                                        return@launch
                                    }
                                    rows.addAll(lines)
                                }
                                copySensitiveText(context, client, rows.joinToString("\n"))
                            } finally { loading = false }
                        }
                    }
                    SheetAction(R.drawable.ic_search_01, tr(R.string.overlay_match), drillIn = true) { match = true }
                }
            }
            if (failed) LiteTool({ retry++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_retry)) }
            else if (data == null && !locked) LinearProgressIndicator(Modifier.fillMaxWidth())
        }
    }
    if (discard) LiteDialog(tr(R.string.overlay_discard), { discard = false }, secure = true) {
        ConfirmActions(tr(R.string.overlay_keep), tr(R.string.overlay_discard_yes), { discard = false }) { begin(null) }
    }
    if (deleting && editing?.index != null) {
        LiteDialog(tr(R.string.remove), { deleting = false }, secure = true) {
            Text(tr(R.string.overlay_delete, editing.original))
            if (section.nodes) editing.impact?.let { ProxyImpact(it) }
            ConfirmActions(tr(R.string.cancel), tr(R.string.remove), { deleting = false },
                enabled = !locked && editing.canDelete(section)) {
                deleting = false
                apply(editing.version, JSONObject().put("edit", "delete")
                    .put("section", section.code).put("index", editing.index))
            }
        }
    }
}

@Composable
private fun ConfirmActions(cancel: String, confirm: String, dismiss: () -> Unit,
                           enabled: Boolean = true, submit: () -> Unit) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        LiteAction(dismiss, Modifier.weight(1f), tone = Tone.Secondary) { Text(cancel) }
        LiteAction(submit, Modifier.weight(1f), enabled = enabled, tone = Tone.Danger) { Text(confirm) }
    }
}

@Composable
private fun OverlayRows(
    section: OverlaySection, data: OverlayPage, locked: Boolean, reorder: Boolean, more: () -> Unit,
    open: (OverlayRow) -> Unit, move: (Int, Int) -> Unit
) {
    if (data.rows.isEmpty()) {
        Box(Modifier.fillMaxWidth().padding(vertical = 22.dp), contentAlignment = Alignment.Center) {
            Caption(tr(if (data.total == 0) R.string.overlay_empty else R.string.no_results))
        }
        return
    }
    LazyColumn(Modifier.fillMaxWidth().heightIn(max = 328.dp)) {
        itemsIndexed(data.rows, key = { _, row -> row.index }) { pos, row ->
            if (pos > 0) SettingDivider()
            val detail = when (section) {
                OverlaySection.Rule -> row.kind + " → " + targetLabel(row.target)
                OverlaySection.Set -> row.kind + " · " + row.format.uppercase()
                else -> return@itemsIndexed
            }
            SettingRow(row.name, detail, open = if (locked) null else ({ open(row) })) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    if (data.total > 1 && reorder) {
                        IconTool(R.drawable.ic_arrow_up_01, tr(R.string.overlay_up), compact = true,
                            enabled = row.index > 0 && !locked) { move(row.index, row.index - 1) }
                        IconTool(R.drawable.ic_arrow_down_01, tr(R.string.overlay_down), compact = true,
                            enabled = row.index + 1 < data.total && !locked) { move(row.index, row.index + 1) }
                    } else Glyph(R.drawable.ic_arrow_right_01, tint = palette.onSurfaceVariant, size = 15.dp)
                }
            }
        }
        if (data.rows.size < data.count) item {
            LiteTool(more, Modifier.fillMaxWidth(), enabled = !locked) { Text(tr(R.string.mobile_load_more)) }
        }
    }
}
