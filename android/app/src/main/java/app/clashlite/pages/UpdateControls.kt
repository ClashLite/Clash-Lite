package app.clashlite.pages

import android.content.Intent
import android.provider.Settings as AndroidSettings
import androidx.compose.foundation.layout.*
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
    if (!update.details && update.status != "failed") return
    val secondary: () -> Unit = {
        when {
            permission -> permission = false
            !installing -> client.updateAction("dismiss")
        }
    }
    UpdatePanel(client, update, permission, installing, secondary) {
        when {
            permission -> {
                permission = false
                val intent = Intent(AndroidSettings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                    "package:${context.packageName}".toUri())
                runCatching { context.startActivity(intent) }.onFailure {
                    client.problem(context.getString(R.string.upgrade_settings_failed))
                }
            }
            update.status == "failed" -> client.updateAction("check")
            update.status == "available" -> client.updateAction("download", "version" to update.version)
            update.status == "downloading" -> {
                client.updateAction("cancel")
                client.updateAction("dismiss")
            }
            update.status == "ready" && !installing -> {
                if (!runCatching { context.packageManager.canRequestPackageInstalls() }.getOrDefault(false)) {
                    permission = true
                } else {
                    installing = true
                    scope.launch {
                        try {
                            val intent = client.installIntent(context, update.version)
                            if (intent == null || runCatching { context.startActivity(intent) }.isFailure) {
                                client.problem(context.getString(R.string.upgrade_invalid))
                            }
                            // 打开系统安装器不代表安装成功。取消后保留已校验的版本，
                            // 再次点安装仍需重新校验文件和签名。
                        } finally {
                            installing = false
                        }
                    }
                }
            }
        }
    }
}
