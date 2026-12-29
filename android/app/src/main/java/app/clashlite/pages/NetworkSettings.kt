package app.clashlite.pages

import android.content.Intent
import android.provider.Settings
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.ServiceClient
import app.clashlite.ui.*

@Composable
internal fun SystemControls(client: ServiceClient) {
    val context = LocalContext.current
    fun open(intent: Intent) {
        runCatching { context.startActivity(intent) }.onFailure {
            client.problem(context.getString(R.string.vpn_settings_missing))
        }
    }
    Panel {
        SectionTitle(R.drawable.ic_power, "Android · VPN")
        SettingRow(tr(R.string.vpn_settings), open = { open(Intent(Settings.ACTION_VPN_SETTINGS)) }) {
            Glyph(R.drawable.ic_arrow_up_right, size = 17.dp, tint = palette.onSurfaceVariant)
        }
        SettingDivider()
        SettingRow(tr(R.string.vpn_notifications), open = {
            open(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName))
        }) {
            Glyph(R.drawable.ic_arrow_up_right, size = 17.dp, tint = palette.onSurfaceVariant)
        }
    }
}

@Composable
internal fun Reports(client: ServiceClient, report: () -> Unit) {
    val state = client.state
    var confirm by remember { mutableStateOf(false) }
    val saved = tr(R.string.mobile_saved)
    var previous by remember { mutableStateOf(state.vault) }
    LaunchedEffect(state.vault) {
        if (previous != state.vault && !state.saveFailed) client.success(saved)
        previous = state.vault
    }
    Panel {
        SectionTitle(R.drawable.ic_shield, tr(R.string.mobile_secure_storage))
        Toggle(tr(R.string.mobile_secret_title), state.vault, tr(R.string.mobile_secret_note),
            enabled = !state.busy && client.ready) {
            if (it) client.send("vault", "enabled" to true) else confirm = true
        }
        SettingDivider()
        SettingAction(tr(R.string.log_diagnostic_export), tr(R.string.mobile_output), click = report)
    }
    if (confirm) LiteDialog(tr(R.string.mobile_unseal), { confirm = false }) {
        Caption(tr(R.string.mobile_unseal_detail))
        DialogFooter {
            LiteTool({ confirm = false }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            LiteAction({
                client.send("vault", "enabled" to false) { confirm = false }
            }, tone = Tone.Danger, enabled = !state.busy) { Text(tr(R.string.mobile_disable)) }
        }
    }
}

@Composable
internal fun PortControl(client: ServiceClient) {
    val state = client.state
    val configured = state.savedPort.takeIf { it > 0 }?.toString().orEmpty()
    val locked = state.portLocked || state.busy || !client.ready
    var editing by remember(locked) { mutableStateOf(false) }
    val inherited = tr(R.string.mobile_inherit)
    val title = tr(R.string.pref_port)
    val saved = tr(R.string.mobile_saved)
    var previous by remember { mutableIntStateOf(state.savedPort) }
    LaunchedEffect(state.savedPort) {
        if (previous != state.savedPort && !state.saveFailed) client.success(saved)
        previous = state.savedPort
    }
    SettingRow(title, if (locked) tr(R.string.mobile_port_lock) else null) {
        if (locked) {
            Caption(if (state.phase == "running") state.port.takeIf { it > 0 }?.toString()
                ?: tr(R.string.mobile_missing_port) else configured.ifEmpty { inherited })
        } else LiteTool({ editing = true }) {
            Text(configured.ifEmpty { inherited })
            Glyph(R.drawable.ic_arrow_right_01, size = 15.dp)
        }
    }
    if (editing && !locked) {
        var draft by remember { mutableStateOf(configured) }
        val port = draft.toIntOrNull()
        val valid = draft.isEmpty() || (port != null && port in 1..65535)
        LiteDialog(title, { editing = false }) {
            LiteField(draft, inherited, error = !valid, keyboard = KeyboardType.Number) { input ->
                if (input.length <= 5 && input.all { it in '0'..'9' }) draft = input
            }
            Caption(tr(if (valid) R.string.mobile_port_rule else R.string.mobile_port_range),
                if (valid) palette.onSurfaceVariant else palette.error)
            DialogFooter {
                LiteTool({ editing = false }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                LiteAction({
                    client.send("port", "value" to port) { editing = false }
                }, enabled = valid && (port ?: 0) != state.savedPort) { Text(tr(R.string.save)) }
            }
        }
    }
}

@Composable
internal fun EngineControls(client: ServiceClient) {
    val state = client.state
    val running = state.phase == "running"
    Panel {
        SectionTitle(R.drawable.ic_server_stack_01, tr(R.string.mobile_engine))
        SettingRow(tr(R.string.mobile_core_state), tr(when {
            running -> R.string.mobile_ready_core
            state.phase == "idle" -> R.string.mobile_idle
            else -> R.string.mobile_core_transition
        })) {
            if (state.canStartCore || state.canStopCore) {
                LiteTool({ client.send(if (running) "stop_core" else "refresh") }, enabled = client.ready) {
                    Text(tr(if (running) R.string.mobile_core_stop else R.string.mobile_startcore))
                }
            } else if (state.connected) Caption(tr(R.string.mobile_ready), palette.primary)
        }
        SettingDivider()
        val intervals = listOf(0, 1, 7, 30)
        ChoiceMenu(tr(R.string.mobile_geo), intervals.map {
            if (it == 0) tr(R.string.mobile_manual) else tr(R.string.mobile_days, it)
        }, intervals.indexOf(state.geoDays)) {
            client.send("geo_interval", "days" to intervals[it])
        }
    }
}
