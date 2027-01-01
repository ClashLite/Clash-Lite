package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.home.bytesLabel
import app.clashlite.ui.*
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.*
import org.json.JSONObject

private enum class CloudConfirm(val label: Int, val action: String) {
    Upload(R.string.cloud_upload, "upload"),
    Clear(R.string.cloud_clear, "clear"),
    Forget(R.string.cloud_forget, "forget"),
}

private suspend fun ServiceClient.cloud(action: String, vararg values: Pair<String, Any?>): JSONObject? {
    val command = JSONObject().put("action", action)
    values.forEach { (name, value) -> command.put(name, value ?: JSONObject.NULL) }
    return request("cloud", "command" to command)
}

@Composable
internal fun CloudPane(client: ServiceClient, preview: (JSONObject) -> Unit) {
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    var settings by remember { mutableStateOf(CloudForm()) }
    var form by remember { mutableStateOf(CloudForm()) }
    var secret by remember { mutableStateOf("") }
    var hasPassword by remember { mutableStateOf(false) }
    var configured by remember { mutableStateOf(false) }
    var saved by remember { mutableLongStateOf(-1L) }
    var revision by remember { mutableLongStateOf(-1L) }
    var versions by remember { mutableStateOf(listOf<JSONObject>()) }
    var total by remember { mutableIntStateOf(0) }
    var listing by remember { mutableStateOf(false) }
    var pending by remember { mutableStateOf<CloudConfirm?>(null) }
    var busy by remember { mutableStateOf(true) }
    var links by remember { mutableStateOf(false) }
    val fallback = tr(R.string.cloud_failed)

    suspend fun load(action: String = "", offset: Int = 0) {
        val previous = revision
        val ok = withTimeoutOrNull(150_000) {
            do {
                val data = client.cloud("status", "offset" to offset) ?: return@withTimeoutOrNull false
                val current = data.getLong("revision")
                if (data.optBoolean("busy") || (action.isNotEmpty() && previous == current)) {
                    delay(450)
                    continue
                }
                if (saved != data.getLong("webdav_saved_rev")) {
                    val cfg = data.optJSONObject("config")
                    configured = cfg != null
                    hasPassword = cfg?.optBoolean("has_password") == true
                    settings = if (cfg == null) CloudForm() else CloudForm(cfg.text("endpoint"),
                        cfg.text("username"), cfg.text("remote"), cfg.getInt("keep").toString())
                    form = settings
                    secret = ""
                    saved = data.getLong("webdav_saved_rev")
                    listing = false
                }
                val rows = data.array("rows")
                if (offset > 0 && revision != current) {
                    versions = emptyList()
                    revision = current
                    client.problem(resources.getString(R.string.archive_expired))
                    return@withTimeoutOrNull false
                }
                versions = (if (offset == 0) emptyList() else versions) + List(rows.length()) { rows.getJSONObject(it) }
                total = data.optInt("count")
                revision = current
                if (action.isNotEmpty()) {
                    val issue = data.text("error")
                    if (issue.isNotEmpty()) client.problem(issue)
                    else {
                        listing = action == "list" || action == "upload"
                        data.text("notice").takeIf { it.isNotBlank() }?.let(client::success)
                    }
                }
                return@withTimeoutOrNull true
            } while (true)
        }
        if (ok == null) client.problem(resources.getString(R.string.mobile_timeout))
    }

    fun runRequest(work: suspend () -> Unit) {
        if (busy || !client.ready) return
        busy = true
        scope.launch {
            try { work() } finally { busy = false }
        }
    }
    fun action(name: String, vararg args: Pair<String, Any?>) = runRequest {
        if (client.cloud(name, "revision" to revision, *args)?.optBoolean("accepted") == true) load(name)
        else load()
    }
    fun download(name: String) = runRequest {
        val first = client.request("backup_download", "revision" to revision, "name" to name) ?: return@runRequest
        if (first.has("issue")) {
            client.problem(first.text("issue"))
            return@runRequest
        }
        val token = first.getLong("token")
        var transferred = false
        try {
            val done = withTimeoutOrNull(60_000) {
                do {
                    delay(300)
                    val page = client.request("backup_progress", "token" to token) ?: return@withTimeoutOrNull false
                    if (page.optBoolean("busy")) continue
                    if (page.has("issue")) client.problem(page.text("issue").ifBlank { fallback })
                    else {
                        transferred = true
                        preview(page)
                    }
                    return@withTimeoutOrNull true
                } while (true)
            }
            if (done == null) client.problem(resources.getString(R.string.mobile_timeout))
        } finally {
            if (!transferred && client.ready) client.send("backup_drop", "token" to token)
        }
    }

    LaunchedEffect(client.ready) {
        busy = true
        if (!client.ready) {
            secret = ""
            pending = null
            revision = -1
            saved = -1
        } else try { load() } finally { busy = false }
    }
    if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    if (revision < 0) {
        if (!busy) LiteTool({ runRequest { load() } }) { Text(tr(R.string.cloud_refresh)) }
        return
    }
    val same = settings.sameAccount(form)
    val reuse = hasPassword && same
    val dirty = form != settings || secret.isNotEmpty()
    val ready = !busy && !dirty && hasPassword
    LiteField(form.endpoint, tr(R.string.cloud_address), keyboard = KeyboardType.Uri) {
        if (!busy) form = form.copy(endpoint = it)
    }
    LiteField(form.username, tr(R.string.cloud_user)) { if (!busy) form = form.copy(username = it) }
    LiteField(secret, tr(if (reuse) R.string.cloud_saved_pass else R.string.cloud_pass), secret = true,
        keyboard = KeyboardType.Password) { if (!busy) secret = it }
    LiteField(form.remote, tr(R.string.cloud_folder)) { if (!busy) form = form.copy(remote = it) }
    LiteField(form.keep, tr(R.string.cloud_keep), keyboard = KeyboardType.Number) {
        if (!busy && it.length <= 2 && it.all(Char::isDigit)) form = form.copy(keep = it)
    }
    if (hasPassword && !same && secret.isEmpty()) Caption(tr(R.string.cloud_password_required))
    else if (dirty) Caption(tr(R.string.cloud_unsaved))
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        LiteAction({ action("save", "endpoint" to form.endpoint.trim(), "username" to form.username.trim(),
            "password" to secret.ifEmpty { null }, "remote" to form.remote.trim(), "keep" to form.keep.toInt()) },
            Modifier.weight(1f), enabled = !busy && dirty && form.valid(reuse || secret.isNotEmpty())) {
            Text(tr(R.string.save))
        }
        LiteAction({ action("test") }, Modifier.weight(1f), enabled = ready, tone = Tone.Secondary) {
            Text(tr(R.string.cloud_test))
        }
    }
    if (configured) {
        SettingDivider()
        Toggle(tr(R.string.archive_links), links, tr(R.string.archive_no_links), enabled = ready) { links = it }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            LiteAction({ pending = CloudConfirm.Upload }, Modifier.weight(1f), enabled = ready && !client.state.busy) {
                Text(tr(R.string.cloud_upload))
            }
            LiteAction({ action("list") }, Modifier.weight(1f), enabled = ready, tone = Tone.Secondary) {
                Text(tr(R.string.cloud_list))
            }
        }
        if (listing || total > 0) {
            if (total == 0) Caption(tr(R.string.cloud_empty))
            else {
                Caption(tr(R.string.cloud_versions, total))
                if (client.state.portLocked) Caption(tr(R.string.archive_running))
                versions.forEach { item ->
                    val date = item.optLong("at")
                    val label = if (date in 1..253402300799L)
                        DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.SHORT).format(Date(date * 1000))
                    else item.text("name")
                    val bytes = item.optLong("bytes")
                    val detail = listOfNotNull(bytes.takeIf { it > 0 }?.let(::bytesLabel), item.text("sha256")).joinToString(" · ")
                    SettingRow(label, detail) {
                        LiteTool({ download(item.getString("name")) },
                            enabled = ready && !client.state.busy && !client.state.portLocked) {
                            Text(tr(R.string.cloud_preview))
                        }
                    }
                }
                if (versions.size < total) LiteTool({ runRequest { load(offset = versions.size) } }, enabled = ready) {
                    Text(tr(R.string.cloud_more))
                }
            }
        }
        SettingDivider()
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            if (hasPassword) LiteTool({ pending = CloudConfirm.Forget }, enabled = !busy, tone = Tone.Plain) {
                Text(tr(R.string.cloud_forget))
            }
            LiteTool({ pending = CloudConfirm.Clear }, enabled = !busy, tone = Tone.Danger) {
                Text(tr(R.string.cloud_clear))
            }
        }
    }
    pending?.let { op ->
        LiteDialog(tr(op.label), { pending = null }, secure = true) {
            when (op) {
                CloudConfirm.Upload -> {
                    Caption(tr(R.string.cloud_confirm_upload, settings.keep.toInt()))
                    Caption(tr(R.string.archive_sensitive), palette.error)
                    if (links) Caption(tr(R.string.archive_links), palette.error)
                }
                CloudConfirm.Forget -> Caption(tr(R.string.cloud_confirm_forget))
                CloudConfirm.Clear -> Caption(tr(R.string.cloud_confirm_remove))
            }
            DialogFooter {
                DialogAction({ pending = null }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                DialogAction({
                    pending = null
                    if (op == CloudConfirm.Upload) action(op.action, "confirmed" to true, "links" to links)
                    else action(op.action, "confirmed" to true)
                }, enabled = !busy, tone = if (op == CloudConfirm.Upload) Tone.Primary else Tone.Danger) {
                    Text(tr(op.label))
                }
            }
        }
    }
}
