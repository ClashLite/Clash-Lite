package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.delay
import org.json.JSONObject

@Composable
internal fun overlayKind(kind: String) = when (kind) {
    "select" -> tr(R.string.manual)
    "url-test" -> tr(R.string.auto)
    "fallback" -> tr(R.string.mobile_fallback)
    "load-balance" -> tr(R.string.balance)
    else -> kind
}

@Composable
internal fun OverlayForm(
    client: ServiceClient, section: OverlaySection, data: OverlayPage, draft: OverlayDraft, locked: Boolean,
    update: (OverlayDraft) -> Unit, delete: () -> Unit, save: () -> Unit, cancel: () -> Unit
) {
    fun change(value: OverlayDraft) { if (!locked) update(value) }
    val group = section == OverlaySection.Group
    if (section.nodes) {
        var choosing by remember { mutableStateOf(false) }
        ProxyMembers(draft, group, data.maxHops, locked, { choosing = true }, ::change) {
            OverlayFields(client, section, data, draft, locked, ::change)
        }
        if (choosing) OverlayCandidates(client, section, draft, tr(memberPickerTitle(group, draft.members.size)),
            { choosing = false }, ::change)
        return
    }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        OverlayFields(client, section, data, draft, locked, ::change)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            LiteAction(cancel, Modifier.weight(1f), enabled = !locked, tone = Tone.Secondary) { Text(tr(R.string.cancel)) }
            LiteAction(save, Modifier.weight(1f), enabled = !locked && draft.canSubmit(section)) { Text(tr(R.string.save)) }
        }
        if (draft.index != null && !locked) {
            SheetAction(R.drawable.ic_delete_02, tr(R.string.remove), danger = true, click = delete)
        }
    }
}

@Composable
private fun OverlayFields(
    client: ServiceClient, section: OverlaySection, data: OverlayPage, draft: OverlayDraft,
    locked: Boolean, change: (OverlayDraft) -> Unit
) {
    val group = section == OverlaySection.Group
    var reveal by remember { mutableStateOf(draft.index == null) }
    Column(Modifier.fillMaxWidth().padding(top = 14.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        if (draft.batch) {
            Caption(tr(R.string.overlay_lines))
            LiteField(draft.name, tr(R.string.overlay_batch), minLines = 5, maxLines = 10) { change(draft.copy(name = it)) }
        } else {
            val label = when (section) {
                OverlaySection.Group -> R.string.overlay_group_name
                OverlaySection.Chain -> R.string.overlay_chain_name
                OverlaySection.Rule -> R.string.overlay_pattern
                OverlaySection.Set -> R.string.name
            }
            val icon = when (section) {
                OverlaySection.Group -> R.drawable.ic_layers
                OverlaySection.Chain -> R.drawable.ic_link_01
                else -> null
            }
            LiteField(draft.name, tr(label), icon = icon) { change(draft.copy(name = it)) }
            if (data.kinds.isNotEmpty()) {
                val kind = when (section) {
                    OverlaySection.Group -> R.string.overlay_strategy
                    OverlaySection.Set -> R.string.overlay_behavior
                    else -> R.string.overlay_kind
                }
                SettingSelect(tr(kind), data.kinds.map { overlayKind(it) },
                    data.kinds.indexOf(draft.kind), enabled = !locked) {
                    change(draft.copy(kind = data.kinds[it]))
                }
            }
            if ((group && draft.kind != "select") || section == OverlaySection.Set) {
                LiteField(draft.url, tr(if (group) R.string.overlay_url else R.string.overlay_source),
                    secret = !reveal && draft.url.isNotBlank(), keyboard = KeyboardType.Uri, trailing = {
                        IconTool(if (reveal) R.drawable.ic_eye_off else R.drawable.ic_eye,
                            tr(if (reveal) R.string.mobile_hide_link else R.string.show_link),
                            compact = true) { reveal = !reveal }
                    }) { change(draft.copy(url = it)) }
                if (group) {
                    if (draft.url.isBlank() && data.testUrl.isNotEmpty()) Caption(tr(R.string.overlay_default_url, data.testUrl))
                    LiteField(draft.interval, tr(R.string.overlay_interval), icon = R.drawable.ic_clock,
                        keyboard = KeyboardType.Number) {
                        if (it.all(Char::isDigit) && it.length <= 6) change(draft.copy(interval = it))
                    }
                } else SettingSelect(tr(R.string.overlay_format), data.formats.map { it.uppercase() },
                    data.formats.indexOf(draft.format), enabled = !locked) { change(draft.copy(format = data.formats[it])) }
            }
            if (section == OverlaySection.Rule) {
                var targets by remember { mutableStateOf<Targets?>(null) }
                LaunchedEffect(client.ready, client.state.id, client.state.rulesRevision) {
                    if (!client.ready) return@LaunchedEffect
                    client.request("targets", "id" to client.state.id, "search" to "", "offset" to 0)?.let {
                        targets = Targets(it.array("rows").strings(), it.getInt("count"))
                    }
                }
                targets?.let { RouteChoice(client, it, true, draft.target) { target -> change(draft.copy(target = target)) } }
            }
        }
    }
}

@Composable
private fun OverlayCandidates(
    client: ServiceClient, section: OverlaySection, draft: OverlayDraft, label: String,
    close: () -> Unit, update: (OverlayDraft) -> Unit
) {
    LiteDialog(label, close, secure = true) {
        var query by remember { mutableStateOf("") }
        val group = section == OverlaySection.Group
        val kind = overlayScope(section, draft.members.size)
        LiteField(query, tr(R.string.search), search = true) { query = it }
        key(kind, query.trim(), draft.version) {
            var options by remember { mutableStateOf(emptyList<String>()) }
            var load by remember { mutableStateOf(true) }
            var count by remember { mutableIntStateOf(0) }
            LaunchedEffect(load, client.ready) {
                if (!load || !client.ready) return@LaunchedEffect
                if (query.isNotBlank() && options.isEmpty()) delay(150)
                val reply = client.overlay(client.state.id, "candidates", "version" to draft.version,
                    "scope" to kind, "exclude" to draft.original, "search" to query.trim(), "offset" to options.size)
                if (reply == null) { close(); return@LaunchedEffect }
                options = options + reply.array("rows").strings()
                count = reply.getInt("count")
                load = false
            }
            val visible = if (group) options else options.filterNot { it in draft.members }
            if (visible.isEmpty() && !load && options.size == count) Caption(tr(R.string.no_results))
            val selected = remember(draft.members) { draft.members.toHashSet() }
            val list = rememberLazyListState()
            LazyColumn(Modifier.fillMaxWidth().heightIn(max = 324.dp).scrollBar(list), state = list,
                verticalArrangement = Arrangement.spacedBy(4.dp)) {
                itemsIndexed(visible, key = { _, name -> name }) { _, name ->
                    ProxyCandidate(targetLabel(name), group, name in selected) {
                        update(draft.toggle(name))
                        if (!group) close()
                    }
                }
                if (load) item { LinearProgressIndicator(Modifier.fillMaxWidth()) }
                else if (options.size < count) item {
                    LiteTool({ load = true }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
                }
            }
        }
        if (group) LiteAction(close, Modifier.fillMaxWidth()) { Text(tr(R.string.done) + " · " + draft.members.size) }
    }
}

@Composable
internal fun OverlayMatch(client: ServiceClient) {
    val state = client.state
    var input by remember(state.id) { mutableStateOf("") }
    var query by remember(input, state.id) { mutableIntStateOf(0) }
    var result by remember(input, state.id) { mutableStateOf<JSONObject?>(null) }
    var loading by remember(input, state.id) { mutableStateOf(false) }
    LaunchedEffect(query, client.ready, state.results, state.rulesRevision, state.busy) {
        result = null
        if (query == 0 || !client.ready || state.busy) return@LaunchedEffect
        loading = true
        try {
            result = client.overlay(state.id, "match", "input" to input.trim())
        } finally {
            loading = false
        }
    }
    Column(Modifier.fillMaxWidth().padding(top = 14.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        LiteField(input, tr(R.string.overlay_match_input), keyboard = KeyboardType.Uri) { input = it }
        Caption(tr(R.string.rule_static_note))
        LiteAction({ query++ }, Modifier.fillMaxWidth(),
            enabled = input.isNotBlank() && client.ready && !state.busy && !loading) {
            Text(tr(if (loading) R.string.mobile_loading else R.string.overlay_match_action))
        }
        result?.let { data ->
            if (!data.optBoolean("hit")) Caption(tr(R.string.overlay_no_hit))
            else {
                SettingDivider()
                val source = when (data.text("source")) {
                    "site" -> R.string.overlay_site
                    "custom" -> R.string.overlay_rules
                    else -> R.string.overlay_profile
                }
                SettingRow(tr(source), data.text("line")) { StatusTag(targetLabel(data.text("target"))) }
                if (data.optBoolean("dynamic")) Caption(tr(R.string.overlay_dynamic))
            }
        }
    }
}
