package app.clashlite.pages

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext
import org.json.JSONObject

// Do not save a node name, report or pending command into Activity state.
internal data class DiagnosisPath(
    val binding: Long, val network: Long, val core: Long, val profile: String,
    val running: Boolean, val connected: Boolean, val port: Int,
    val mode: String, val group: String, val node: String
)

internal fun Overview.diagnosisPath(binding: Long, network: Long): DiagnosisPath? {
    if (authorizing || phase != "idle" && phase != "running") return null
    return DiagnosisPath(binding, network, coreGeneration, id, phase == "running", connected, port, mode, group, node)
}

// Owned by the page. Scrolling the status row off screen must not restart a probe.
@Composable
internal fun rememberDiagnosis(client: ServiceClient, network: Long): (() -> Unit)? {
    val resources = LocalResources.current
    val path = client.state.diagnosisPath(client.generation, network)?.takeIf { client.ready }
    var active by remember { mutableStateOf<DiagnosisPath?>(null) }
    val run = active
    if (run != null && run != path) {
        LaunchedEffect(run) {
            active = null
            if (client.ready) client.say(resources.getString(R.string.diagnosis_changed))
        }
    } else if (run != null) {
        DiagnosisDialog(client, run) { active = null }
    }
    return if (path == null || run != null) null else ({ active = path })
}

@Composable
private fun DiagnosisDialog(client: ServiceClient, path: DiagnosisPath, close: () -> Unit) {
    val context = LocalContext.current
    val resources = LocalResources.current
    var result by remember(path) { mutableStateOf<JSONObject?>(null) }
    LaunchedEffect(path) {
        var ticket = 0L
        try {
            // Capture the ticket even if the dialog is dismissed while Binder returns.
            val started = withContext(NonCancellable) {
                client.request("run_diagnosis", "network" to path.network, "core_generation" to path.core)
            } ?: return@LaunchedEffect
            ticket = started.optLong("ticket")
            if (ticket <= 0L) {
                client.problem(resources.getString(R.string.check_no_reply))
                return@LaunchedEffect
            }
            while (true) {
                delay(300)
                val answer = client.request("diagnosis", "network" to path.network, "ticket" to ticket)
                    ?: return@LaunchedEffect
                if (answer.optLong("ticket") != ticket) break
                if (answer.optBoolean("busy")) continue
                if (answer.text("report").isBlank() || answer.array("rows").length() == 0) break
                result = answer
                return@LaunchedEffect
            }
            client.problem(resources.getString(R.string.check_no_reply))
        } finally {
            if (result == null) {
                if (ticket > 0 && client.ready && client.generation == path.binding) {
                    withContext(NonCancellable) { client.request("cancel_diagnosis", "ticket" to ticket) }
                }
                if (currentCoroutineContext().isActive) close()
            }
        }
    }
    val answer = result
    LiteDialog(tr(R.string.diagnosis_title), close, tr(if (answer == null) R.string.cancel else R.string.done)) {
        if (answer == null) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                LiteLoader(Modifier.size(16.dp), strokeWidth = 2.dp)
                Spacer(Modifier.width(12.dp))
                Text(tr(R.string.diagnosis_running))
            }
        } else {
            answer.array("rows").objects().forEachIndexed { index, row ->
                if (index > 0) SettingDivider()
                SettingRow(row.text("name"), row.text("detail")) {
                    when (row.text("level")) {
                        "pass" -> ValueTag(tr(R.string.check_ok), TagTone.Positive)
                        "warn" -> ValueTag(tr(R.string.mobile_log_warn), TagTone.Pending)
                        "fail" -> StatusTag(tr(R.string.check_failed), palette.onErrorContainer, palette.errorContainer)
                        else -> ValueTag(tr(R.string.diagnosis_skipped), TagTone.Muted)
                    }
                }
            }
            LiteTool({ copySensitiveText(context, client, answer.text("report")) }) {
                Text(tr(R.string.diagnosis_copy))
            }
        }
    }
}
