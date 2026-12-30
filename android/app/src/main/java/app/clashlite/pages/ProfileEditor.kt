package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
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

internal enum class ProfilePanel(val title: Int, val read: String) {
    Options(R.string.profile_options, "read"), Order(R.string.profile_order, "read"),
    Patch(R.string.profile_patch, "read_patch"), Missing(R.string.profile_missing, "missing"),
    Qr(R.string.profile_qr, "qr"), Document(R.string.document_title, "open"),
    Check(R.string.config_check, "start")
}

internal data class ProfileForm(
    val name: String, val via: String?, val agent: String = "", val timeout: String = "",
    val link: String = "", val include: String = "", val exclude: String = "", val rename: String = ""
) {
    val validTimeout get() = timeout.isBlank() || timeout.trim().toIntOrNull()?.let { it in 5..120 } == true
    val valid get() = validTimeout && name.isNotBlank() && name.trim().let { it.codePointCount(0, it.length) <= 64 }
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
internal fun ProfileEditor(client: ServiceClient, id: String, name: String, panel: ProfilePanel, close: () -> Unit) {
    if (panel == ProfilePanel.Check) {
        LiteDialog(tr(R.string.config_check), close, secure = true) {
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
    val context = LocalContext.current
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
                else if (ok == null) client.problem(context.getString(R.string.mobile_timeout))
                else revision = client.state.results
            } finally { saving = false }
        }
    }
    val current = data
    if (current != null && !saving && !loading && client.ready && revision != client.state.results) {
        return ExpiredEditor(client, close, R.string.profile_stale)
    }
    LiteDialog(tr(panel.title), close, secure = true) {
        if (loading || saving) LinearProgressIndicator(Modifier.fillMaxWidth())
        if (loading) return@LiteDialog
        if (current == null) { Caption(tr(R.string.profile_error), palette.error); return@LiteDialog }
        val enabled = client.ready && !client.state.busy && !saving
        if (panel != ProfilePanel.Options) Caption(name)
        when (panel) {
            ProfilePanel.Options -> ProfileFields(current, enabled, close, ::submit)
            ProfilePanel.Order -> {
                val index = current.getInt("index")
                val count = current.getInt("count")
                fun move(direction: String) = submit(JSONObject().put("action", "move").put("direction", direction))
                Caption("${index + 1} / $count")
                if (index > 0) LiteTool({ move("top") }, Modifier.fillMaxWidth(), enabled = enabled) {
                    Text(tr(R.string.profile_top))
                }
                if (index > 0) LiteTool({ move("up") }, Modifier.fillMaxWidth(), enabled = enabled,
                    icon = R.drawable.ic_arrow_up_01) { Text(tr(R.string.overlay_up)) }
                if (index + 1 < count) LiteTool({ move("down") }, Modifier.fillMaxWidth(), enabled = enabled,
                    icon = R.drawable.ic_arrow_down_01) { Text(tr(R.string.overlay_down)) }
            }
            ProfilePanel.Patch -> PatchField(current.text("value"), enabled, close, ::submit)
            else -> Unit
        }
    }
}

@Composable
private fun ProfileFields(data: JSONObject, enabled: Boolean, close: () -> Unit, submit: (JSONObject) -> Unit) {
    val initial = remember(data) { ProfileForm.read(data) }
    var draft by remember(initial) { mutableStateOf(initial) }
    LiteField(draft.name, tr(R.string.name)) { draft = draft.copy(name = it) }
    if (initial.via != null) {
        LiteField(draft.link, tr(R.string.profile_link_hint), maxLines = 3, keyboard = KeyboardType.Uri) {
            draft = draft.copy(link = it)
        }
        val methods = listOf("auto", "direct", "proxy")
        SettingSelect(tr(R.string.profile_fetch_via), listOf(tr(R.string.mobile_dns_auto),
            tr(R.string.direct), tr(R.string.mobile_via_proxy)), methods.indexOf(draft.via), enabled = enabled) {
            draft = draft.copy(via = methods[it])
        }
        LiteField(draft.agent, tr(R.string.profile_request_agent)) { draft = draft.copy(agent = it) }
        LiteField(draft.timeout, tr(R.string.profile_timeout), error = !draft.validTimeout, keyboard = KeyboardType.Number) {
            draft = draft.copy(timeout = it)
        }
        if (!draft.validTimeout) Caption(tr(R.string.profile_timeout_error), palette.error)
        SettingDivider()
    }
    LiteField(draft.include, tr(R.string.profile_keep), maxLines = 4) { draft = draft.copy(include = it) }
    LiteField(draft.exclude, tr(R.string.profile_exclude), maxLines = 4) { draft = draft.copy(exclude = it) }
    LiteField(draft.rename, tr(R.string.profile_rename_rules), maxLines = 5) { draft = draft.copy(rename = it) }
    Caption(tr(R.string.profile_filter_note))
    if (!draft.valid && draft.validTimeout) Caption(tr(R.string.profile_bad_name), palette.error)
    DialogFooter {
        LiteTool(close, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
        LiteAction({ submit(JSONObject().put("action", "save").put("options", draft.fields())) },
            enabled = enabled && draft.valid && initial != draft) { Text(tr(R.string.save)) }
    }
}

@Composable
private fun PatchField(original: String, enabled: Boolean, close: () -> Unit, submit: (JSONObject) -> Unit) {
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
        LiteTool({ if (reset) reset = false else close() }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
        LiteAction({
            if (clearing && !reset) reset = true
            else submit(JSONObject().put("action", "patch").put("value", if (reset) "" else value).put("confirmed", true))
        }, enabled = enabled && (reset || value != original && (value.isNotBlank() || clearing))) {
            Text(tr(if (reset) R.string.profile_patch_clear else R.string.save))
        }
    }
}
