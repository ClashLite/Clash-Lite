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
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.*
import org.json.JSONObject
import app.clashlite.home.ModeChooser

private data class SmartPreset(
    val preset: String, val target: String, val dns: Boolean, val auto: Boolean, val apps: Boolean, val prefer: Boolean
) {
    fun fields(): JSONObject = JSONObject().put("preset", preset).put("target", target)
        .put("dns", dns).put("auto", auto).put("apps", apps).put("prefer", prefer)
}

private data class Policies(val targets: Targets, val smart: SmartPreset?) {
    companion object {
        fun parse(json: JSONObject): Policies {
            val smart = json.optJSONObject("smart")?.run {
                SmartPreset(text("preset"), text("target"), optBoolean("dns"),
                    optBoolean("auto"), optBoolean("apps"), optBoolean("prefer"))
            }
            return Policies(Targets(json.array("rows").strings(), json.getInt("count")), smart)
        }
    }
}

@Composable
internal fun Rules(client: ServiceClient, bottom: Dp, go: (Page) -> Unit) {
    val state = client.state
    var page by rememberSaveable { mutableIntStateOf(0) }
    var data by remember(state.id) { mutableStateOf<Policies?>(null) }
    var edit by remember(state.id, page) { mutableStateOf<String?>(null) }
    var scope by remember { mutableStateOf(false) }
    PageHeader(Page.Rules) {
        if (state.busy) CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
        if (page == 1 && !scope) IconTool(R.drawable.ic_shield, tr(R.string.mobile_policy)) { scope = true }
        if (page == 2 && state.id.isNotBlank()) IconTool(R.drawable.ic_plus_sign, tr(R.string.add)) { edit = "" }
    }
    if (scope) {
        ScopeEditor(client, bottom) { scope = false }
        return
    }
    if (state.id.isEmpty()) {
        NoProfile(bottom, go)
        return
    }
    LaunchedEffect(client.ready, state.id, state.rulesRevision, state.results, state.busy, state.phase) {
        if (!client.ready) return@LaunchedEffect
        client.request("rules", "id" to state.id)?.let { data = Policies.parse(it) }
    }
    val policies = data
    Spacer(Modifier.height(6.dp))
    ScrollableSegments(listOf(tr(R.string.mobile_smart), tr(R.string.apps), tr(R.string.sites)), page,
        onCanvas = true) { page = it }
    Spacer(Modifier.height(12.dp))
    if (policies == null) {
        EmptyHint(tr(R.string.mobile_loading), Modifier.fillMaxSize().padding(bottom = bottom))
        return
    }
    if (page == 0) {
        SmartRules(client, policies, bottom)
        return
    }
    val app = page == 1
    var query by remember(page) { mutableStateOf("") }
    var pages by remember(page, query) { mutableIntStateOf(1) }
    if (!app) LiteField(query, tr(R.string.search), search = true, onCanvas = true) { query = it }
    val overrides = rememberOverrides(client, app, query.trim(), pages)
    if (overrides == null) {
        EmptyHint(tr(R.string.mobile_loading), Modifier.fillMaxSize().padding(bottom = bottom))
        return
    }
    val matches = overrides.rows
    if (app) {
        AppPicker(client, bottom, matches.keys, true) { app ->
            val target = matches[app.id]
            AppRow(app, target != null, { edit = app.id }) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(targetLabel(target), fontSize = 13.sp, maxLines = 2, overflow = TextOverflow.Ellipsis,
                        color = if (target == null) palette.onSurfaceVariant else palette.primary,
                        modifier = Modifier.weight(1f, fill = false))
                    Glyph(R.drawable.ic_arrow_down_01, size = 16.dp, tint = palette.onSurfaceVariant)
                }
            }
        }
    } else {
        if (matches.isEmpty()) EmptyHint(tr(if (query.isEmpty()) R.string.mobile_no_rules else R.string.mobile_none),
            Modifier.fillMaxSize().padding(bottom = bottom))
        else Feed(bottom) {
            items(matches.keys.toList(), key = { it }) { name ->
                Panel(contentPadding = PaddingValues(horizontal = 14.dp, vertical = 6.dp)) {
                    SettingRow(name, tr(R.string.mobile_address), open = { edit = name }) {
                        Text(targetLabel(matches[name]), color = palette.primary,
                            maxLines = 2, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
            if (overrides.count > matches.size) item {
                LiteTool({ pages++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
            }
        }
    }
    edit?.let { name ->
        RouteEditor(client, name, app, policies.targets, matches[name], state.id) { edit = null }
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
                        id: String, close: () -> Unit) {
    var value by remember { mutableStateOf(name) }
    var target by remember { mutableStateOf(was ?: "DIRECT") }
    var editable by remember(app, name) { mutableStateOf(!app) }
    var warning by remember(app, name) { mutableStateOf("") }
    LaunchedEffect(client.ready, app, name) {
        if (!client.ready || !app) return@LaunchedEffect
        editable = false
        val status = client.request("app_status", "package" to name) ?: return@LaunchedEffect
        editable = status.optBoolean("editable")
        warning = status.text("warning")
    }
    fun set(next: String?) {
        client.send("route", "id" to id, "app" to app, "value" to value.trim(), "target" to next, onAccepted = close)
    }
    LiteDialog(tr(if (app) R.string.apps else R.string.sites), close) {
        if (name.isEmpty()) LiteField(value, tr(R.string.domain), keyboard = KeyboardType.Uri) { value = it }
        else Text(name, fontWeight = FontWeight.Medium)
        if (warning.isNotBlank()) Caption(
            if (editable) tr(R.string.mobile_route_bypass) else warning + " · " + tr(R.string.mobile_owner_required),
            palette.error
        )
        if (editable) RouteChoice(client, targets, true, target) { target = it }
        if (targets.count == 0 && client.state.phase == "idle") StartCore(client)
        DialogFooter(leading = if (was == null) null else ({
            LiteTool({ set(null) }, tone = Tone.Danger) { Text(tr(R.string.remove)) }
        })) {
            LiteAction({ set(target) }, enabled = editable && value.isNotBlank() && !client.state.busy && target.isNotBlank()) {
                Text(tr(R.string.save))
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
private fun SmartRules(client: ServiceClient, data: Policies, bottom: Dp) {
    val smart = data.smart
    val id = client.state.id
    var preset by remember(id, smart) { mutableStateOf(smart?.preset.orEmpty()) }
    var target by remember(id, smart, data.targets) { mutableStateOf(smart?.target ?: data.targets.rows.firstOrNull().orEmpty()) }
    var dns by remember(id, smart) { mutableStateOf(smart?.dns ?: false) }
    var auto by remember(id, smart) { mutableStateOf(smart?.auto ?: false) }
    var apps by remember(id, smart) { mutableStateOf(smart?.apps ?: false) }
    var prefer by remember(id, smart) { mutableStateOf(smart?.prefer ?: false) }
    val choices = listOf("", "mainland", "overseas")
    val draft = if (preset.isEmpty()) null else SmartPreset(preset, target, dns, auto, apps, prefer)
    val valid = draft == null || (target.isNotBlank() && data.targets.count > 0)
    Feed(bottom) {
        item("mode") {
            if (client.state.phase == "running") Panel {
                SectionTitle(R.drawable.ic_globe_02, tr(R.string.mode))
                Spacer(Modifier.height(12.dp))
                ModeChooser(client)
            } else Panel { StartCore(client) }
        }
        item("preset") {
            Panel {
                SectionTitle(R.drawable.ic_filter, tr(R.string.mobile_ruleset))
                ChoiceMenu("", listOf(tr(R.string.source_rules), tr(R.string.mainland), tr(R.string.overseas)),
                    choices.indexOf(preset)) { preset = choices[it] }
                if (draft != null) {
                    SettingDivider()
                    if (data.targets.count > 0) RouteChoice(client, data.targets, false, target) { target = it }
                    else Caption(tr(R.string.mobile_select_exit))
                    SettingDivider()
                    Toggle(tr(R.string.smart_dns), dns) { dns = it }
                    SettingDivider()
                    Toggle(tr(R.string.smart_apps), apps) { apps = it }
                    SettingDivider()
                    Toggle(tr(R.string.smart_prefer), prefer) { prefer = it }
                    SettingDivider()
                    Toggle(tr(R.string.auto_update), auto) { auto = it }
                }
                if (draft != smart) {
                    Spacer(Modifier.height(8.dp))
                    LiteAction({ client.send("smart", "id" to id, "settings" to draft?.fields()) },
                        Modifier.fillMaxWidth(), valid && !client.state.busy) {
                        Text(tr(R.string.apply_rules))
                    }
                }
            }
        }
    }
}
