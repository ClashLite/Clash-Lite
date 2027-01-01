package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONObject

internal enum class ProfilePanel(val title: Int, val read: String) : ProfileDestination {
    Options(R.string.profile_options, "read"), Order(R.string.profile_order, "read"),
    Patch(R.string.profile_patch, "read_patch"), Missing(R.string.profile_missing, "missing"),
    Qr(R.string.profile_qr, "qr"), Document(R.string.document_title, "open"),
    Check(R.string.config_check, "start")
}

internal fun validProfileName(name: String): Boolean = name.trim().let {
    it.isNotEmpty() && it.codePointCount(0, it.length) <= 64 && it.none(Char::isISOControl)
}

internal data class ProfileForm(
    val name: String, val via: String?, val agent: String = "", val timeout: String = "",
    val link: String = "", val include: String = "", val exclude: String = "", val rename: String = ""
) {
    val validTimeout get() = timeout.isBlank() || timeout.trim().toIntOrNull()?.let { it in 5..120 } == true
    val validName get() = validProfileName(name)
    val valid get() = validTimeout && validName
    fun fields() = JSONObject().apply {
        put("name", name.trim())
        if (via != null) {
            put("via", via)
            put("agent", agent.trim())
            put("timeout", timeout.trim().toIntOrNull())
            if (link.isNotBlank()) put("link", link.trim())
        }
        put("include", include)
        put("exclude", exclude)
        put("rename", rename)
    }
    companion object {
        fun read(data: JSONObject) = ProfileForm(data.text("name"), data.text("via").ifBlank { null },
            data.text("agent"), data.optInt("timeout").takeIf { it > 0 }?.toString().orEmpty(), include = data.text("include"),
            exclude = data.text("exclude"), rename = data.text("rename"))
    }
}

private suspend fun ServiceClient.profileOption(id: String, command: JSONObject) =
    request("profile_options", "id" to id, "command" to command)

@Composable
internal fun ProfileEditor(
    client: ServiceClient, id: String, name: String, panel: ProfilePanel, cancel: () -> Unit, close: () -> Unit
) {
    if (panel == ProfilePanel.Check) {
        FormSheet(tr(R.string.config_check), close, secure = true) {
            ConfigCheck(client, id, null, close)
        }
        return
    }
    if (panel == ProfilePanel.Document) {
        DocumentSheet(client, id, name, close = close)
        return
    }
    if (panel == ProfilePanel.Qr || panel == ProfilePanel.Missing) {
        ProfileInspection(client, id, name, panel, close)
        return
    }
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    var data by remember { mutableStateOf<JSONObject?>(null) }
    var loading by remember { mutableStateOf(true) }
    var saving by remember { mutableStateOf(false) }
    var revision by remember { mutableLongStateOf(-1) }
    LaunchedEffect(client.ready, client.generation) {
        if (client.ready && data == null) {
            try {
                data = client.profileOption(id, JSONObject().put("action", panel.read))
                revision = data?.optLong("revision", -1) ?: -1
            } finally { loading = false }
        }
    }
    fun submit(command: JSONObject) {
        if (saving || client.state.busy || !client.ready || client.state.results != revision) return
        saving = true
        scope.launch {
            try {
                client.profileOption(id, command.put("revision", revision)) ?: return@launch
                // Acceptance only queues work. Keep the draft until the catalog commits.
                val ok = withTimeoutOrNull(150_000) {
                    while (client.state.results == revision || client.state.busy) delay(220)
                    client.state.lastOk
                }
                if (ok == true) close()
                else if (ok == null) client.problem(resources.getString(R.string.mobile_timeout))
                else revision = client.state.results
            } finally { saving = false }
        }
    }
    val current = data
    if (current != null && !saving && !loading && client.ready && revision != client.state.results) {
        return ExpiredEditor(client, close, R.string.profile_stale)
    }
    val enabled = client.ready && !client.state.busy && !saving
    val initial = remember(current) { current?.takeIf { panel == ProfilePanel.Options }?.let(ProfileForm::read) }
    var draft by remember(initial) { mutableStateOf(initial) }
    val options = draft
    val actions: (@Composable () -> Unit)? = if (options == null) null else {
        {
            ConfirmActions(tr(R.string.save), cancel, enabled && options.valid && options != initial) {
                submit(JSONObject().put("action", "save").put("options", options.fields()))
            }
        }
    }
    FormSheet(tr(panel.title), close, secure = true, footer = actions) {
        if (loading || saving) LinearProgressIndicator(Modifier.fillMaxWidth())
        if (loading) return@FormSheet
        if (current == null) { Caption(tr(R.string.profile_error), palette.error); return@FormSheet }
        when (panel) {
            ProfilePanel.Options -> if (options != null) ProfileFields(options, enabled) { draft = it }
            ProfilePanel.Order -> {
                val index = current.getInt("index")
                val count = current.getInt("count")
                fun move(direction: String) = submit(JSONObject().put("action", "move").put("direction", direction))
                SettingRow(name) { ValueTag("${index + 1} / $count") }
                SettingDivider()
                Column {
                    if (index > 0) {
                        SheetAction(R.drawable.ic_sorting_05, tr(R.string.profile_top), enabled = enabled) { move("top") }
                        SheetAction(R.drawable.ic_arrow_up_01, tr(R.string.overlay_up), enabled = enabled) { move("up") }
                    }
                    if (index + 1 < count) {
                        SheetAction(R.drawable.ic_arrow_down_01, tr(R.string.overlay_down), enabled = enabled) { move("down") }
                    }
                }
            }
            ProfilePanel.Patch -> {
                Caption(name)
                PatchField(current.text("value"), enabled, cancel, ::submit)
            }
            else -> Unit
        }
    }
}

@Composable
internal fun ProfileFields(draft: ProfileForm, enabled: Boolean, change: (ProfileForm) -> Unit) {
    var filtering by remember { mutableStateOf(false) }
    val focus = LocalFocusManager.current
    LiteSegments(listOf(tr(R.string.pref_general), tr(R.string.profile_filters)),
        if (filtering) 1 else 0, enabled = enabled, compact = true) {
        focus.clearFocus()
        filtering = it == 1
    }
    if (filtering) {
        LiteField(draft.include, tr(R.string.profile_keep), icon = R.drawable.ic_tick_02, maxLines = 4) {
            change(draft.copy(include = it))
        }
        LiteField(draft.exclude, tr(R.string.profile_exclude), icon = R.drawable.ic_filter, maxLines = 4) {
            change(draft.copy(exclude = it))
        }
        LiteField(draft.rename, tr(R.string.profile_rename_rules), icon = R.drawable.ic_pencil, maxLines = 5) {
            change(draft.copy(rename = it))
        }
        Caption(tr(R.string.profile_filter_note))
        if (!draft.valid) Caption(tr(R.string.profile_fix_general), palette.error)
        return
    }
    LiteField(draft.name, tr(R.string.name), icon = R.drawable.ic_pencil, error = !draft.validName) {
        change(draft.copy(name = it))
    }
    if (!draft.validName) Caption(tr(R.string.profile_bad_name), palette.error)
    if (draft.via == null) return
    LiteField(draft.link, tr(R.string.profile_link_hint), icon = R.drawable.ic_link_01,
        maxLines = 3, keyboard = KeyboardType.Uri) {
        change(draft.copy(link = it))
    }
    val methods = listOf("auto", "direct", "proxy")
    SettingSelect(tr(R.string.profile_fetch_via), listOf(tr(R.string.mobile_dns_auto),
        tr(R.string.direct), tr(R.string.mobile_via_proxy)), methods.indexOf(draft.via), enabled = enabled,
        icon = R.drawable.ic_globe_02) { change(draft.copy(via = methods[it])) }
    LiteField(draft.agent, tr(R.string.profile_request_agent), icon = R.drawable.ic_code) {
        change(draft.copy(agent = it))
    }
    LiteField(draft.timeout, tr(R.string.profile_timeout), icon = R.drawable.ic_clock,
        error = !draft.validTimeout, keyboard = KeyboardType.Number) {
        change(draft.copy(timeout = it))
    }
    if (!draft.validTimeout) Caption(tr(R.string.profile_timeout_error), palette.error)
}

@Composable
private fun PatchField(original: String, enabled: Boolean, cancel: () -> Unit, submit: (JSONObject) -> Unit) {
    var value by remember(original) { mutableStateOf(original) }
    var reset by remember { mutableStateOf(false) }
    val clearing = original.isNotBlank() && value.isBlank()
    if (reset) Text(tr(R.string.profile_patch_reset))
    else {
        LiteField(value, tr(R.string.profile_patch_label), minLines = 4, maxLines = 10) { value = it }
        Caption(tr(R.string.profile_patch_note))
        if (original.isNotBlank()) LiteTool({ reset = true }, enabled = enabled, tone = Tone.Plain) {
            Text(tr(R.string.profile_patch_clear))
        }
    }
    DialogFooter {
        DialogAction({ if (reset) reset = false else cancel() }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
        DialogAction({
            if (clearing && !reset) reset = true
            else submit(JSONObject().put("action", "patch").put("value", if (reset) "" else value).put("confirmed", true))
        }, enabled = enabled && (reset || value != original && (value.isNotBlank() || clearing))) {
            Text(tr(if (reset) R.string.profile_patch_clear else R.string.save))
        }
    }
}
