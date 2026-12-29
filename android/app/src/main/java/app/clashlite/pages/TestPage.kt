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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.*
import org.json.JSONObject
import app.clashlite.home.bytesLabel
import java.text.DateFormat
import java.util.Date

@Composable
internal fun TestPage(client: ServiceClient, bottom: Dp) {
    val state = client.state
    Feed(bottom) {
        item("probe-options") {
            val options by produceState<JSONObject?>(null, client.ready) {
                if (client.ready) value = client.request("probe_options")
            }
            options?.let { data ->
                val targets = data.array("targets")
                val ids = List(targets.length()) { targets.getJSONArray(it).getString(0) }
                val names = List(targets.length()) { targets.getJSONArray(it).getString(1) }
                val timeouts = data.array("timeouts")
                val delays = List(timeouts.length()) { timeouts.getInt(it) }
                Panel(contentPadding = PaddingValues(horizontal = 16.dp, vertical = 7.dp)) {
                    ChoiceMenu(tr(R.string.mobile_probe), names, ids.indexOf(state.probe)) {
                        client.send("probe", "target" to ids[it], "timeout" to state.timeout)
                    }
                    SettingDivider()
                    ChoiceMenu(tr(R.string.mobile_probe_timeout), delays.map { "$it ms" }, delays.indexOf(state.timeout)) {
                        client.send("probe", "target" to state.probe, "timeout" to delays[it])
                    }
                }
            }
        }
        item("check") {
            Panel {
                SectionTitle(R.drawable.ic_activity, tr(R.string.mobile_status))
                SettingRow(tr(R.string.mobile_engine)) {
                    if (state.phase == "idle" && state.id.isNotEmpty()) LiteTool({ client.send("refresh") }) {
                        Text(tr(R.string.mobile_startcore))
                    } else Caption(tr(if (state.phase == "running") R.string.mobile_ready_core else R.string.mobile_idle))
                }
                SettingDivider()
                SettingRow(tr(R.string.vpn)) { Caption(tr(if (state.connected) R.string.connected else R.string.off)) }
                if (state.port != 0) {
                    SettingDivider()
                    SettingRow(tr(R.string.pref_port)) { Caption(state.port.toString()) }
                }
            }
        }
        if (state.phase == "running" && state.group.isNotEmpty()) item("ping") {
            Panel {
                SectionTitle(R.drawable.ic_flash, tr(R.string.mobile_test_group))
                SettingRow(state.group, state.node) { PingButton(client, state.group) }
                val result by produceState<List<JSONObject>>(emptyList(), state.revision, state.group) {
                    value = client.request("nodes", "group" to state.group, "offset" to 0,
                        "sort" to true, "search" to "")?.array("rows")?.objects().orEmpty()
                }
                for (node in result.take(8)) {
                    SettingDivider()
                    SettingRow(node.text("name")) { DelayLabel(node.optInt("delay", -1)) }
                }
            }
        }
    }
}
