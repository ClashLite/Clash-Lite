package app.clashlite.pages

import android.content.Intent
import android.provider.Settings as AndroidSettings
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.home.bytesLabel
import app.clashlite.ui.*
import kotlinx.coroutines.launch

@Composable
internal fun UpdateButton(client: ServiceClient) {
    val update = client.upgrade ?: return
    val action = when {
        update.details -> R.string.upgrade_open
        update.busy -> R.string.upgrade_checking
        else -> R.string.upgrade_check
    }
    LiteTool({ client.updateAction(if (update.details) "details" else "check") },
        modifier = Modifier.widthIn(max = 144.dp), enabled = client.ready && update.status != "checking",
        tone = Tone.Accent) { Text(tr(action)) }
}

@Composable
internal fun UpdateSettings(client: ServiceClient) {
    val update = client.upgrade ?: return
    val mirrors by produceState(emptyList<Pair<String, String>>(), client.generation, client.ready) {
        if (client.ready) value = client.updateRequest("mirrors")?.array("rows")?.objects()
            ?.map { it.text("id") to it.text("host") }.orEmpty()
    }
    SettingDivider()
    Toggle(tr(R.string.upgrade_auto), update.automatic, enabled = client.ready) {
        client.updateAction("auto", "enabled" to it)
    }
    SettingDivider()
    SettingSelect(tr(R.string.upgrade_channel), listOf(tr(R.string.upgrade_stable), tr(R.string.upgrade_preview)),
        if (update.preview) 1 else 0, enabled = client.ready && !update.busy) {
        client.updateAction("channel", "preview" to (it == 1))
    }
    SettingDivider()
    val direct = tr(R.string.direct)
    SettingSelect(tr(R.string.upgrade_mirror), mirrors.map { it.second.ifBlank { direct } },
        mirrors.indexOfFirst { it.first == update.mirror }, enabled = client.ready && !update.busy) {
        client.updateAction("mirror", "id" to mirrors[it].first)
    }
}

@Composable
internal fun AppUpdateDialog(client: ServiceClient) {
    if (!officialBuild) return
    // A new Activity launch can reuse a long-running VPN service. Do not recheck
    // on every rotation, dialog close or return from Android settings.
    var started by rememberSaveable { mutableStateOf(false) }
    val update = client.upgrade ?: return
    LaunchedEffect(client.ready, started) {
        if (client.ready && !started) {
            if (update.automatic) client.updateAction("foreground")
            started = true
        }
    }
    if (!update.prompt || !client.ready) return
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var permission by remember(update.version) { mutableStateOf(false) }
    var installing by remember(update.version) { mutableStateOf(false) }
    val dismiss = { if (!installing) client.updateAction("dismiss") }
    if (permission) {
        LiteDialog(tr(R.string.upgrade_allow), { permission = false }) {
            Text(tr(R.string.upgrade_why))
            DialogFooter {
                DialogAction({ permission = false }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                DialogAction({
                    permission = false
                    val intent = Intent(AndroidSettings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                        "package:${context.packageName}".toUri())
                    runCatching { context.startActivity(intent) }.onFailure {
                        client.problem(context.getString(R.string.upgrade_settings_failed))
                    }
                }) { Text(tr(R.string.upgrade_settings)) }
            }
        }
        return
    }
    val failed = update.status == "failed"
    val title = if (failed) R.string.upgrade_error else R.string.upgrade_title
    LiteDialog(tr(title), dismiss, dismiss = tr(R.string.upgrade_later)) {
        if (update.version.isNotBlank()) {
            val size = if (update.size > 0) " · " + bytesLabel(update.size) else ""
            Text("ClashLite ${update.version}$size")
        }
        when {
            failed -> Caption(update.message, palette.error)
            update.status == "downloading" -> TransferDetails(update)
            update.status == "verifying" || installing -> {
                Caption(tr(R.string.upgrade_verify))
                LinearProgressIndicator(Modifier.fillMaxWidth())
            }
            update.status == "ready" -> Caption(tr(R.string.upgrade_ready))
        }
        if (update.status == "available" || update.status == "ready") ReleaseNotes(client, update.version)
        DialogFooter {
            val working = update.status == "downloading"
            DialogAction(dismiss, enabled = !installing, tone = Tone.Plain) {
                Text(tr(if (working) R.string.upgrade_hide else R.string.upgrade_later))
            }
            when (update.status) {
                "failed" -> DialogAction({ client.updateAction("check") }) { Text(tr(R.string.retry_ip)) }
                "available" -> DialogAction({ client.updateAction("download", "version" to update.version) }) {
                    Text(tr(R.string.upgrade_fetch))
                }
                "downloading" -> DialogAction({
                    client.updateAction("cancel")
                    client.updateAction("dismiss")
                }, tone = Tone.Secondary) { Text(tr(R.string.upgrade_cancel)) }
                "ready" -> DialogAction({
                    if (!runCatching { context.packageManager.canRequestPackageInstalls() }.getOrDefault(false)) {
                        permission = true
                    } else if (!installing) {
                        installing = true
                        scope.launch {
                            try {
                                val intent = client.installIntent(context, update.version)
                                if (intent == null || runCatching { context.startActivity(intent) }.isFailure) {
                                    client.problem(context.getString(R.string.upgrade_invalid))
                                } else client.updateAction("dismiss")
                            } finally {
                                installing = false
                            }
                        }
                    }
                }, enabled = !installing) { Text(tr(R.string.upgrade_install)) }
            }
        }
    }
}

@Composable
private fun TransferDetails(update: ClientUpdate) {
    val progress = update.progress
    if (progress != null) LinearProgressIndicator(progress = { progress }, modifier = Modifier.fillMaxWidth())
    else LinearProgressIndicator(Modifier.fillMaxWidth())
    val total = if (update.size > 0) " / " + bytesLabel(update.size) else ""
    val rate = if (update.speed >= 0) " · " + bytesLabel(update.speed) + "/s" else ""
    val prefix = progress?.let { "${(it * 100).toInt()}%" } ?: tr(R.string.upgrade_fetching)
    Caption("$prefix · ${bytesLabel(update.received)}$total$rate", palette.onSurface)
    if (update.retries > 0) Caption(tr(R.string.upgrade_retries, update.retries))
}

@Composable
private fun ReleaseNotes(client: ServiceClient, version: String) {
    val notes by produceState("" to false, client.generation, version) {
        client.updateRequest("notes", "version" to version)?.let {
            value = it.text("notes") to it.optBoolean("truncated")
        }
    }
    if (notes.first.isNotBlank()) Column(Modifier.fillMaxWidth().heightIn(max = 222.dp)
        .verticalScroll(rememberScrollState())) {
        Text(notes.first)
        if (notes.second) Caption(tr(R.string.upgrade_more))
    }
}
