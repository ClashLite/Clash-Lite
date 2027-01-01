package app.clashlite.pages

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.first
import org.json.JSONObject

private data class ArchivePick(val uri: Uri, val write: Boolean, val links: Boolean)

/** Registered above the settings LazyColumn so scrolling cannot lose a document result. */
@Composable
internal fun rememberArchive(client: ServiceClient): () -> Unit {
    val context = LocalContext.current
    val resources = LocalResources.current
    var show by remember { mutableStateOf(false) }
    var links by remember { mutableStateOf(false) }
    var remote by remember { mutableStateOf(false) }
    var requestedLinks by rememberSaveable { mutableStateOf(false) }
    var file by remember { mutableStateOf<ArchivePick?>(null) }
    var preview by remember { mutableStateOf<JSONObject?>(null) }
    var restoring by remember { mutableStateOf<Long?>(null) }
    val export = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/json")) {
        if (it != null) file = ArchivePick(it, true, requestedLinks)
        requestedLinks = false
    }
    val restore = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) {
        if (it != null) file = ArchivePick(it, false, false)
    }
    val state = client.state
    val scope = rememberCoroutineScope()
    val busy = file != null || restoring != null
    var progress by remember(busy) { mutableStateOf(busy) }
    fun error() = client.problem(resources.getString(R.string.archive_problem))
    fun cancelPreview() { preview = null }
    LaunchedEffect(file) {
        val pick = file ?: return@LaunchedEffect
        try {
            val bound = withTimeoutOrNull(8000) { snapshotFlow { client.ready }.first { it } }
            if (bound != true) client.problem(resources.getString(R.string.mobile_service_failed))
            else if (pick.write) client.exportBackup(context, pick.uri, pick.links)
            else {
                val result = client.previewBackup(context, pick.uri) ?: return@LaunchedEffect
                if (result.has("issue")) client.problem(result.text("issue"))
                else preview = result
            }
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) { error() }
        finally { file = null }
    }
    LaunchedEffect(client.ready, state.busy, state.results, restoring) {
        if (!client.ready) { preview = null; restoring = null }
        else if (restoring != null && state.results != restoring && !state.busy) restoring = null
    }
    LaunchedEffect(restoring) {
        if (restoring != null) {
            delay(60_000)
            restoring = null
            client.problem(resources.getString(R.string.mobile_timeout))
        }
    }
    DisposableEffect(preview) {
        val token = preview?.optLong("token")
        onDispose {
            if (token != null && client.ready) client.send("backup_drop", "token" to token)
        }
    }
    if (show) LiteSheet(tr(R.string.archive_title), { show = false }, secure = true) {
        Column(Modifier.fillMaxWidth().padding(top = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Options(listOf(tr(R.string.archive_local), tr(R.string.cloud_name)), if (remote) 1 else 0) { remote = it == 1 }
            if (remote) {
                CloudPane(client) { info ->
                    preview = info
                    show = false
                }
                return@Column
            }
            Caption(tr(R.string.archive_note))
            Caption(tr(R.string.archive_limit))
            SettingDivider()
            Toggle(tr(R.string.archive_links), links, tr(R.string.archive_no_links),
                enabled = !busy) { links = it }
            Caption(tr(R.string.archive_sensitive), palette.error)
            LiteAction({
                requestedLinks = links
                show = false
                runCatching { export.launch("ClashLite-backup.json") }.onFailure { requestedLinks = false; error() }
            }, Modifier.fillMaxWidth(), enabled = !busy && !state.busy) { Text(tr(R.string.archive_save)) }
            LiteAction({
                show = false
                runCatching { restore.launch(arrayOf("application/json", "text/plain", "application/octet-stream")) }
                    .onFailure { error() }
            }, Modifier.fillMaxWidth(), enabled = !busy && !state.busy && !state.portLocked, tone = Tone.Secondary) {
                Text(tr(R.string.archive_restore))
            }
            if (state.portLocked) Caption(tr(R.string.archive_running))
        }
    }
    if (busy && progress) LiteDialog(tr(R.string.archive_busy), { progress = false }, secure = true) {
        LinearProgressIndicator(Modifier.fillMaxWidth())
    }
    preview?.takeIf { !busy }?.let { info ->
        LiteDialog(tr(R.string.archive_checked), ::cancelPreview, secure = true) {
            val date = info.optLong("created")
            if (date in 1..253402300799L) SettingRow(tr(R.string.archive_created)) {
                Caption(DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.SHORT).format(Date(date * 1000)))
            }
            SettingRow(tr(R.string.archive_profiles)) { StatusTag(info.getInt("profiles").toString()) }
            SettingRow(tr(R.string.archive_urls)) { StatusTag(info.getInt("links").toString()) }
            Caption(tr(R.string.archive_merge))
            if (state.portLocked) Caption(tr(R.string.archive_running), palette.error)
            DialogFooter {
                DialogAction(::cancelPreview, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                DialogAction({
                    restoring = state.results
                    scope.launch {
                        val response = client.request("backup_restore", "confirmed" to true, "token" to info.getLong("token"))
                        preview = null
                        if (response?.optBoolean("accepted") != true) restoring = null
                    }
                }, enabled = !state.busy && !state.portLocked && client.ready) { Text(tr(R.string.archive_checked)) }
            }
        }
    }
    return {
        when {
            busy -> progress = true
            client.ready -> { links = false; remote = false; show = true }
            else -> client.say(resources.getString(R.string.mobile_service_start))
        }
    }
}
