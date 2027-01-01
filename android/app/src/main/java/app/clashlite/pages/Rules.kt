package app.clashlite.pages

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
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.*
import org.json.JSONObject
import app.clashlite.home.ModeChooser

private data class Policies(
    val targets: Targets, val smart: SmartPreset?, val defaults: SmartPreset, val cached: Boolean,
    val checked: Long, val version: Long
) {
    companion object {
        fun parse(json: JSONObject) = Policies(
            Targets(json.array("rows").strings(), json.getInt("count")),
            json.optJSONObject("smart")?.let(SmartPreset::read),
            SmartPreset.read(json.getJSONObject("smart_defaults")), json.getBoolean("smart_cached"),
            json.optLong("checked"), json.getLong("version")
        )
    }
}

@Composable
internal fun Rules(client: ServiceClient, bottom: Dp, go: (Page) -> Unit) {
    val state = client.state
    var page by rememberSaveable { mutableIntStateOf(0) }
    var data by remember(state.id) { mutableStateOf<Policies?>(null) }
    var retry by remember(state.id) { mutableIntStateOf(0) }
    var failed by remember(state.id) { mutableStateOf(false) }
    var overlays by remember(state.id) { mutableStateOf(false) }
    var originals by remember(state.id) { mutableStateOf(false) }
    if (overlays) OverlaySheet(client, OverlayStart(OverlaySection.Rule)) { overlays = false }
    if (originals) data?.let { ProfileRulesSheet(client, it.targets) { originals = false } }
    var edit by remember(state.id, page) { mutableStateOf<String?>(null) }
    val scope = if (page == 1) rememberAppScope(client) else null
    PageHeader(Page.Rules) {
        if (state.busy) LiteLoader(Modifier.size(20.dp), strokeWidth = 2.dp)
        if (page == 0 && state.id.isNotBlank()) IconTool(R.drawable.ic_list, tr(R.string.rule_original_title),
            enabled = data != null && !state.busy) { originals = true }
        if (page == 0 && state.id.isNotBlank()) IconTool(R.drawable.ic_layers, tr(R.string.overlay_rules),
            enabled = !state.busy) { overlays = true }
        if (scope != null) ScopeSelector(client, scope)
        if (page == 2 && state.id.isNotBlank()) IconTool(R.drawable.ic_plus_sign, tr(R.string.add)) { edit = "" }
    }
    LaunchedEffect(client.ready, state.id, state.rulesRevision, state.results, state.busy, state.phase, retry) {
        if (!client.ready || state.id.isEmpty()) return@LaunchedEffect
        failed = false
        val next = client.request("rules", "id" to state.id)
        failed = next == null
        if (next != null) data = Policies.parse(next)
    }
    val policies = data
    val tabs: @Composable ColumnScope.() -> Unit = {
        Spacer(Modifier.height(6.dp))
        ScrollableSegments(listOf(tr(R.string.mobile_smart), tr(R.string.apps), tr(R.string.sites)), page,
            enabled = scope?.saving != true, onCanvas = true) { page = it }
    }
    PageBody {
        if (page == 0 && state.id.isNotEmpty() && !failed && policies != null) {
            SmartRules(client, policies, bottom, tabs)
            return@PageBody
        }
        SurfaceOverlay(rememberSurfaceLayer(SurfaceArea.Tabs, sample = false)) {
            Column(Modifier.fillMaxWidth(), content = tabs)
        }
        Spacer(Modifier.height(12.dp))
        if (state.id.isEmpty()) {
            if (scope == null) NoProfile(bottom, go)
            else ApplicationRules(client, bottom, scope)
            return@PageBody
        }
        if (failed) {
            LiteTool({ retry++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_retry)) }
            return@PageBody
        }
        if (policies == null) {
            EmptyHint(tr(R.string.mobile_loading), Modifier.fillMaxSize().padding(bottom = bottom))
            return@PageBody
        }
        if (scope != null) {
            val apps = rememberOverrides(client, true, "", 1)
            if (apps == null) EmptyHint(tr(R.string.mobile_loading), Modifier.fillMaxSize().padding(bottom = bottom))
            else ApplicationRules(client, bottom, scope, apps, policies.targets)
            return@PageBody
        }
        var query by remember { mutableStateOf("") }
        var pages by remember(query) { mutableIntStateOf(1) }
        val overrides = rememberOverrides(client, false, query.trim(), pages)
        Feed(bottom, floatingBar = {
            LiteField(query, tr(R.string.search), search = true, onCanvas = true) { query = it }
        }) {
            if (overrides == null || overrides.rows.isEmpty()) {
                item {
                    EmptyHint(tr(when {
                        overrides == null -> R.string.mobile_loading
                        query.isBlank() -> R.string.mobile_no_rules
                        else -> R.string.mobile_none
                    }), Modifier.fillParentMaxHeight())
                }
                return@Feed
            }
            val matches = overrides.rows
            items(matches.keys.toList(), key = { it }) { name ->
                Panel(contentPadding = PaddingValues(horizontal = 14.dp, vertical = 6.dp)) {
                    SettingRow(name, tr(R.string.mobile_address), open = { edit = name }) {
                        ValueTag(targetLabel(matches[name]), arrow = R.drawable.ic_arrow_right_01)
                    }
                }
            }
            if (overrides.count > matches.size) item {
                LiteTool({ pages++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
            }
        }
        if (overrides != null) edit?.let { name ->
            RouteEditor(client, name, false, policies.targets, overrides.rows[name], state.id, overrides.version) { edit = null }
        }
    }
}

@Composable
internal fun targetLabel(target: String?) = when (target) {
    null -> tr(R.string.mobile_not_set)
    "DIRECT" -> tr(R.string.direct)
    "REJECT" -> tr(R.string.mobile_reject)
    else -> target
}

@Composable
internal fun RouteEditor(client: ServiceClient, name: String, app: Boolean, targets: Targets, was: String?,
                        id: String, version: Long, close: () -> Unit) {
    // The editor and its confirmation refer to the original row, even if
    // another operation replaces the list while the dialog is open.
    val opened = remember(id, app, name) { version }
    val save = rememberRouteSave(client, opened, close)
    val current = save.current
    if (!current && !save.pending) return ExpiredEditor(client, close)
    var value by remember { mutableStateOf(name) }
    var target by remember { mutableStateOf(was ?: "DIRECT") }
    var editable by remember(app, name) { mutableStateOf(!app) }
    var warning by remember(app, name) { mutableStateOf("") }
    var suggestion by remember(id, name, was) { mutableStateOf<JSONObject?>(null) }
    var confirm by remember { mutableStateOf(false) }
    LaunchedEffect(client.ready, app, name, was, client.state.results) {
        if (!client.ready || !current) return@LaunchedEffect
        if (!app) {
            if (supportsAppRoutes && name.isNotBlank() && was != null) {
                suggestion = client.request("site_correction", "id" to id, "host" to name)
                    ?.takeIf { it.text("target") == was && it.text("package").isNotEmpty() }
            }
            return@LaunchedEffect
        }
        editable = false
        if (!supportsAppRoutes) return@LaunchedEffect
        val status = client.request("app_status", "package" to name) ?: return@LaunchedEffect
        editable = status.optBoolean("editable")
        warning = status.text("warning")
    }
    fun set(next: String?) {
        save.submit("route", "id" to id, "app" to app, "value" to value.trim(), "target" to next)
    }
    LiteDialog(tr(if (app) R.string.apps else R.string.sites), close, secure = true) {
        if (name.isEmpty()) LiteField(value, tr(R.string.domain), keyboard = KeyboardType.Uri) { value = it }
        else Text(name, fontWeight = FontWeight.Medium)
        if (app && !supportsAppRoutes) Caption(tr(R.string.mobile_owner_unavailable))
        if (warning.isNotBlank()) Caption(
            if (editable) tr(R.string.mobile_route_bypass) else warning + " · " + tr(R.string.mobile_owner_required),
            palette.error
        )
        if (editable) RouteChoice(client, targets, true, target) { target = it }
        suggestion?.let { item ->
            if (current && target == was) {
                SettingDivider()
                SettingAction(item.text("label"), tr(R.string.rule_change_site), enabled = !save.pending) { confirm = true }
            }
        }
        if (editable && targets.count == 0 && client.state.phase == "idle") StartCore(client)
        DialogFooter {
            if (was != null) DialogAction({ set(null) }, tone = Tone.Danger, enabled = current && !save.pending) { Text(tr(R.string.remove)) }
            if (app && !supportsAppRoutes) DialogAction(close, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            else DialogAction({ set(target) }, enabled = current && editable && value.isNotBlank() && !save.pending && target.isNotBlank()) {
                Text(tr(R.string.save))
            }
        }
    }
    if (confirm && current) suggestion?.let { item ->
        LiteDialog(tr(R.string.rule_convert_title), { confirm = false }, secure = true) {
            Text(item.text("package") + " → " + targetLabel(was))
            Caption(tr(R.string.rule_change_note))
            if (item.optBoolean("bypass")) Caption(tr(R.string.mobile_route_bypass), palette.error)
            DialogFooter {
                DialogAction({ confirm = false }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                DialogAction({
                    confirm = false
                    save.submit("convert_site", "id" to id, "host" to name, "package" to item.text("package"),
                        "expected" to item.text("target"), "bypass" to item.optBoolean("bypass"))
                }, enabled = !save.pending) { Text(tr(R.string.rule_change_site)) }
            }
        }
    }
}

@Composable
private fun StartCore(client: ServiceClient) {
    SettingAction(tr(R.string.mobile_action_needed), tr(R.string.mobile_startcore),
        enabled = !client.state.busy) { client.send("refresh") }
}

@Composable
private fun rememberSmartExit(client: ServiceClient, version: Long, target: String, retry: Int): SmartExit {
    if (target.isBlank()) return SmartExit.Empty
    val state = client.state
    val ready = client.ready && version == state.results
    // Resolve even a saved group beyond the visible page. Invalidate old replies on a rebind.
    var exit by remember(client.generation, state.id, version, state.rulesRevision, target, ready, retry) {
        mutableStateOf(SmartExit.Checking)
    }
    LaunchedEffect(client.generation, state.id, version, state.rulesRevision, target, ready, retry) {
        if (!ready) return@LaunchedEffect
        val reply = client.request("smart_target", "id" to state.id, "version" to version, "target" to target)
        exit = when {
            reply == null -> SmartExit.Failed
            reply.isNull("group") -> SmartExit.Missing
            reply.getBoolean("group") -> SmartExit.Group
            else -> SmartExit.Fixed
        }
    }
    return exit
}

@Composable
private fun SmartRules(
    client: ServiceClient, data: Policies, bottom: Dp, tabs: @Composable ColumnScope.() -> Unit
) {
    val state = client.state
    val id = state.id
    val saved = data.smart?.forDevice(supportsAppRoutes)
    var editing by remember(id, saved) { mutableStateOf(saved) }
    var retry by remember(id) { mutableIntStateOf(0) }
    val draft = editing
    val choices = listOf("", "mainland", "overseas")
    val exit = rememberSmartExit(client, data.version, draft?.target.orEmpty(), retry)
    val save = key(client.generation, id) { rememberRouteSave(client, data.version) {} }
    val ready = save.current && !save.pending && state.results == data.version
    Feed(bottom, floatingTabs = true, floatingBar = tabs) {
        item("mode") {
            if (state.phase == "running") SectionPanel(R.drawable.ic_globe_02, tr(R.string.mode)) {
                Box(Modifier.fillMaxWidth().heightIn(min = SettingHeight), contentAlignment = Alignment.Center) {
                    ModeChooser(client)
                }
            } else Panel { StartCore(client) }
        }
        item("preset") {
            SectionPanel(R.drawable.ic_filter, tr(R.string.mobile_ruleset)) {
                ChoiceMenu("", listOf(tr(R.string.source_rules), tr(R.string.mainland), tr(R.string.overseas)),
                    choices.indexOf(draft?.preset.orEmpty())) {
                    editing = draft.selectPreset(choices[it], data.defaults, supportsAppRoutes)
                }
                if (draft != null) {
                    SettingDivider()
                    if (data.targets.count > 0) RouteChoice(client, data.targets, false, draft.target) {
                        editing = draft.copy(target = it)
                    }
                    when (exit) {
                        SmartExit.Empty -> Caption(tr(R.string.mobile_select_exit))
                        SmartExit.Group -> Caption(tr(R.string.smart_group))
                        SmartExit.Fixed -> Caption(tr(R.string.smart_fixed))
                        SmartExit.Missing -> Caption(tr(R.string.smart_target_missing), palette.error)
                        SmartExit.Failed -> LiteTool({ retry++ }) { Text(tr(R.string.mobile_retry)) }
                        SmartExit.Checking -> Caption(tr(R.string.mobile_loading))
                    }
                    SettingDivider()
                    Toggle(tr(R.string.smart_dns), draft.dns) { editing = draft.copy(dns = it) }
                    if (draft.dns && (state.secureDns || state.customDns)) Caption(tr(R.string.smart_dns_override))
                    SettingDivider()
                    if (supportsAppRoutes) {
                        Toggle(tr(R.string.smart_apps), draft.apps) { editing = draft.copy(apps = it) }
                        SettingDivider()
                    } else if (data.smart?.apps == true) {
                        Caption(tr(R.string.mobile_owner_unavailable))
                        SettingDivider()
                    }
                    Toggle(tr(R.string.smart_prefer), draft.prefer) { editing = draft.copy(prefer = it) }
                    SettingDivider()
                    Toggle(tr(R.string.auto_update), draft.auto) { editing = draft.copy(auto = it) }
                    if (draft == saved) {
                        val source = tr(if (data.cached) R.string.smart_cached else R.string.smart_builtin)
                        val stamp = data.checked.takeIf { it > 0 }?.let {
                            tr(R.string.rule_checked, java.text.DateFormat.getDateTimeInstance(
                                java.text.DateFormat.SHORT, java.text.DateFormat.SHORT).format(java.util.Date(it * 1000)))
                        }
                        SettingDivider()
                        SettingRow(tr(R.string.rule_refresh), listOfNotNull(source, stamp).joinToString(" · ")) {
                            IconTool(R.drawable.ic_refresh, tr(R.string.rule_refresh), enabled = ready) {
                                save.submit("refresh_smart", "id" to id)
                            }
                        }
                    }
                }
                if (draft != saved) {
                    Spacer(Modifier.height(8.dp))
                    DialogFooter {
                        DialogAction({ editing = saved }, enabled = !save.pending, tone = Tone.Plain) {
                            Text(tr(R.string.cancel))
                        }
                        DialogAction({ save.submit("smart", "id" to id, "settings" to draft?.fields()) },
                            enabled = ready && draft.canApply(exit)) { Text(tr(R.string.apply_rules)) }
                    }
                }
            }
        }
    }
}
