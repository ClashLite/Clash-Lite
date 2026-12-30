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
import app.clashlite.android.Overview
import app.clashlite.android.ServiceClient
import app.clashlite.ui.*
import kotlinx.coroutines.launch
import org.json.JSONObject

@Composable
internal fun SystemControls(client: ServiceClient) {
    val context = LocalContext.current
    fun open(intent: Intent) {
        runCatching { context.startActivity(intent) }.onFailure {
            client.problem(context.getString(R.string.vpn_settings_missing))
        }
    }
    SectionPanel(R.drawable.ic_power, "Android · VPN", action = { VpnStateTag(client.state) }) {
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
        SettingDivider()
        TileControl(client)
    }
}

@Composable
internal fun MtuControl(client: ServiceClient, policy: MutableState<JSONObject?>) {
    val state = client.state
    val title = tr(R.string.mobile_mtu)
    val value = policy.value?.optInt("mtu")?.takeIf { it in 1280..9000 }
    val saved = tr(R.string.mobile_saved)
    if (value == null || state.scopeLocked) {
        SettingRow(title, if (value != null) tr(R.string.mobile_mtu_lock) else null) {
            ValueTag(value?.toString() ?: "—", if (value == null) TagTone.Muted else TagTone.Accent)
        }
    } else NumericSetting(title, value, 1280..9000, enabled = client.ready && !state.busy) {
        client.send("mtu", "mtu" to it) {
            policy.value = policy.value?.let { previous -> JSONObject(previous.toString()).put("mtu", it) }
            client.success(saved)
        }
    }
}

@Composable
internal fun Reports(client: ServiceClient, report: () -> Unit, archive: () -> Unit, migration: () -> Unit) {
    val state = client.state
    var confirm by remember { mutableStateOf(false) }
    val saved = tr(R.string.mobile_saved)
    var previous by remember { mutableStateOf(state.vault) }
    LaunchedEffect(state.vault) {
        if (previous != state.vault && !state.saveFailed) client.success(saved)
        previous = state.vault
    }
    SectionPanel(R.drawable.ic_shield, tr(R.string.mobile_secure_storage)) {
        Toggle(tr(R.string.mobile_secret_title), state.vault, tr(R.string.mobile_secret_note),
            enabled = !state.busy && client.ready) {
            if (it) client.send("vault", "enabled" to true) else confirm = true
        }
        SettingDivider()
        SettingRow(tr(R.string.archive_title), icon = R.drawable.ic_backup, open = archive) {
            Glyph(R.drawable.ic_arrow_right_01, size = 16.dp, tint = palette.onSurfaceVariant)
        }
        SettingDivider()
        SettingRow(tr(R.string.migration_title), icon = R.drawable.ic_profile_card, open = migration) {
            Glyph(R.drawable.ic_arrow_right_01, size = 16.dp, tint = palette.onSurfaceVariant)
        }
        SettingDivider()
        SettingAction(tr(R.string.log_diagnostic_export), tr(R.string.mobile_output), click = report)
    }
    if (confirm) LiteDialog(tr(R.string.mobile_unseal), { confirm = false }) {
        Caption(tr(R.string.mobile_unseal_detail))
        DialogFooter {
            DialogAction({ confirm = false }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            DialogAction({
                client.send("vault", "enabled" to false) { confirm = false }
            }, tone = Tone.Danger, enabled = !state.busy) { Text(tr(R.string.mobile_disable)) }
        }
    }
}

internal data class LocalListener(val protocol: String, val port: Int) {
    val address get() = "127.0.0.1:$port"
}

// Core reports the actual mixed, HTTP and SOCKS listeners, including any port
// assigned after a collision. Never copy a configured port as an active one.
internal fun Overview.activeListeners(): List<LocalListener> {
    if (phase != "running") return emptyList()
    if (listeners.isEmpty()) return listOfNotNull(port.takeIf { it in 1..65535 }?.let { LocalListener("", it) })
    return listeners.split(" · ").mapNotNull { entry ->
        val address = entry.substringAfterLast(' ')
        val actual = address.substringAfter("127.0.0.1:", "").toIntOrNull() ?: return@mapNotNull null
        if (actual !in 1..65535 || address != "127.0.0.1:$actual") return@mapNotNull null
        LocalListener(entry.substringBeforeLast(' ', ""), actual)
    }
}

@Composable
internal fun PortControl(client: ServiceClient) {
    val context = LocalContext.current
    val state = client.state
    val configured = state.savedPort.takeIf { it > 0 }?.toString().orEmpty()
    val active = remember(client.ready, state.phase, state.port, state.listeners) {
        if (client.ready) state.activeListeners() else emptyList()
    }
    val listener = active.firstOrNull()
    var menu by remember(active, state.coreGeneration) { mutableStateOf(false) }
    val locked = state.portLocked || state.phase == "running" || state.busy || !client.ready
    var editing by remember(locked) { mutableStateOf(false) }
    val inherited = tr(R.string.mobile_inherit)
    val title = tr(R.string.pref_port)
    val saved = tr(R.string.mobile_saved)
    var previous by remember { mutableIntStateOf(state.savedPort) }
    LaunchedEffect(state.savedPort) {
        if (previous != state.savedPort && !state.saveFailed) client.success(saved)
        previous = state.savedPort
    }
    val detail = when {
        listener != null && state.savedPort > 0 && state.savedPort != listener.port ->
            tr(R.string.dns_configured_port, configured)
        listener != null -> listener.address
        locked -> tr(R.string.mobile_port_lock)
        else -> null
    }
    fun copy(target: LocalListener) {
        if (client.ready && state.coreGeneration == client.state.coreGeneration &&
            target in client.state.activeListeners()) {
            copySensitiveText(context, client, target.address)
        } else client.problem(context.getString(R.string.mobile_missing_port))
    }
    val open: (() -> Unit)? = if (listener == null) null else ({
        if (active.size > 1) menu = true else copy(listener)
    })
    SettingRow(title, detail, open = open) {
        if (listener != null) {
            ValueTag(listener.port.toString(), TagTone.Accent, R.drawable.ic_copy)
            LitePopupMenu(menu, { menu = false }) {
                active.forEach { item ->
                    LiteMenuOption("${item.protocol} ${item.address}", false) {
                        menu = false
                        copy(item)
                    }
                }
            }
        } else if (locked) {
            ValueTag(if (state.phase == "running") tr(R.string.mobile_missing_port)
                else configured.ifEmpty { inherited }, TagTone.Muted)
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
                DialogAction({ editing = false }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                DialogAction({
                    client.send("port", "value" to port) { editing = false }
                }, enabled = valid && (port ?: 0) != state.savedPort) { Text(tr(R.string.save)) }
            }
        }
    }
}

@Composable
internal fun CoreStateTag(state: Overview) {
    when (state.phase) {
        "running" -> ValueTag(tr(R.string.mobile_ready_core), TagTone.Positive)
        "idle" -> ValueTag(tr(R.string.mobile_idle), TagTone.Muted)
        else -> ValueTag(tr(R.string.mobile_core_transition), TagTone.Pending)
    }
}

@Composable
internal fun VpnStateTag(state: Overview) {
    when {
        state.authorizing -> ValueTag(tr(R.string.mobile_connecting), TagTone.Pending)
        state.connected -> ValueTag(tr(R.string.connected), TagTone.Positive)
        else -> ValueTag(tr(R.string.off), TagTone.Muted)
    }
}

@Composable
internal fun EngineControls(client: ServiceClient) {
    val state = client.state
    val running = state.phase == "running"
    var preview by remember(state.id) { mutableStateOf(false) }
    if (preview) DocumentSheet(client, state.id, state.profile, DocumentKind.Effective) { preview = false }
    SectionPanel(R.drawable.ic_server_stack_01, tr(R.string.mobile_engine), action = { CoreStateTag(state) }) {
        if (state.canStartCore || state.canStopCore) {
            SettingRow(tr(R.string.mobile_core_control)) {
                LiteTool({ client.send(if (running) "stop_core" else "refresh") }, enabled = client.ready) {
                    Text(tr(if (running) R.string.mobile_core_stop else R.string.mobile_startcore))
                }
            }
            SettingDivider()
        } else if (state.connected) {
            SettingRow(tr(R.string.vpn)) { VpnStateTag(state) }
            SettingDivider()
        }
        if (state.id.isNotEmpty()) {
            SettingRow(tr(R.string.document_effective), open = { preview = true }) {
                Glyph(R.drawable.ic_arrow_right_01, size = 16.dp, tint = palette.onSurfaceVariant)
            }
            SettingDivider()
        }
        Toggle(tr(R.string.core_retry), state.autoRestart, tr(R.string.core_retry_detail),
            enabled = client.ready && state.networkEditable) {
            client.send("auto_restart", "enabled" to it)
        }
        SettingDivider()
        GeoControls(client)
        SettingDivider()
        MaintenanceControls(client)
    }
}

private enum class Maintenance(val key: String, val title: Int, val verb: Int) {
    Repair("repair", R.string.network_repair, R.string.network_repair_action),
    Reset("reset", R.string.network_reset, R.string.network_reset_action)
}

private data class MaintenancePlan(val task: Maintenance, val revision: Long, val restart: Boolean, val dns: Boolean)

@Composable
private fun MaintenanceControls(client: ServiceClient) {
    val state = client.state
    val scope = rememberCoroutineScope()
    var loading by remember { mutableStateOf(false) }
    var review by remember(state.id, state.phase, state.connected, client.ready) { mutableStateOf<MaintenancePlan?>(null) }
    fun enabled(task: Maintenance) = client.ready && !loading &&
        (if (task == Maintenance.Repair) state.canRepair else state.canReset)
    fun preview(task: Maintenance) {
        if (!enabled(task)) return
        loading = true
        scope.launch {
            try {
                val reply = client.request("maintenance", "action" to task.key) ?: return@launch
                val revision = reply.optLong("revision", -1)
                if (revision >= 0) review = MaintenancePlan(task, revision, reply.optBoolean("restart"), reply.optBoolean("reset_dns"))
            } finally {
                loading = false
            }
        }
    }
    Maintenance.entries.forEachIndexed { i, task ->
        if (i > 0) SettingDivider()
        val extra = when {
            state.connected -> R.string.network_stop_vpn
            task == Maintenance.Reset && state.portLocked -> R.string.network_stop_core
            task == Maintenance.Repair && state.id.isEmpty() -> R.string.network_need_profile
            else -> null
        }
        SettingRow(tr(task.title), extra?.let { tr(it) }) {
            LiteTool({ preview(task) }, enabled = enabled(task)) { Text(tr(task.verb)) }
        }
    }
    review?.let { plan ->
        val task = plan.task
        LiteDialog(tr(task.title), { review = null }) {
            if (task == Maintenance.Reset) {
                Text(tr(R.string.network_reset_confirm))
            } else {
                Text(tr(if (plan.restart) R.string.repair_restart else R.string.repair_start))
                if (plan.dns) Caption(tr(R.string.repair_clear_dns), palette.error)
            }
            DialogFooter {
                DialogAction({ review = null }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                DialogAction({
                    review = null
                    client.send("maintenance", "action" to task.key, "confirm" to plan.revision)
                }, enabled = enabled(task)) { Text(tr(task.verb)) }
            }
        }
    }
}
