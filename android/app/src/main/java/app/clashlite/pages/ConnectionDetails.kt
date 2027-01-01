package app.clashlite.pages

import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.home.bytesLabel
import app.clashlite.ui.*
import org.json.JSONObject

internal data class FlowOrder(val metric: Int = 0, val descending: Boolean = true) {
    fun choose(key: Int) = when {
        key == 0 -> FlowOrder()
        key != metric -> FlowOrder(key)
        else -> copy(descending = !descending)
    }
}

@Composable
internal fun FlowOrdering(sort: FlowOrder, set: (FlowOrder) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val labels = listOf(R.string.connections_default, R.string.connections_rx,
        R.string.connections_tx, R.string.connections_rx_rate, R.string.connections_tx_rate)
    val current = tr(labels[sort.metric]) + if (sort.metric == 0) "" else " " +
        tr(if (sort.descending) R.string.connections_descending else R.string.connections_ascending)
    Box {
        IconTool(R.drawable.ic_sorting_05, tr(R.string.connections_sort) + " · " + current, compact = true) {
            open = true
        }
        LiteActionMenu(open, { open = false }) {
            labels.mapIndexed { index, label ->
                val selected = index == sort.metric
                val icon = if (!glassComponents) null else when (index) {
                    0 -> R.drawable.ic_sorting_05
                    1, 3 -> R.drawable.ic_arrow_down_line
                    else -> R.drawable.ic_arrow_up_line
                }
                ActionItem(icon, if (selected) current else tr(label), checked = selected) { set(sort.choose(index)) }
            }
        }
    }
}

internal fun flowSpeed(rate: Long?) = rate?.let { bytesLabel(it) + "/s" } ?: "—"

// Keep details on the tapped snapshot, never in an Android saved-state Bundle.
// A connection may disappear or its rate may change before the dialog opens.
internal data class ConnectionRow(
    val id: String, val key: String, val fields: Map<String, String>, val clipped: Set<String>,
    val down: Long, val up: Long, val receive: Long?, val send: Long?
) {
    fun text(key: String) = fields[key].orEmpty()
    val title get() = text("host").ifEmpty { text("network") }
    val info get() = listOf("process", "rule", "chain").map(::text)
        .filter(String::isNotEmpty).joinToString("  ·  ")
    val traffic get() = "↓ " + bytesLabel(down) + "   ↑ " + bytesLabel(up)
    val speeds get() = "↓ " + flowSpeed(receive) + "   ↑ " + flowSpeed(send)

    companion object {
        val labels = linkedMapOf(
            "host" to R.string.connection_host, "ip" to R.string.connection_ip,
            "source" to R.string.connection_source, "network" to R.string.connection_network,
            "inbound" to R.string.connection_inbound, "process" to R.string.connection_process,
            "path" to R.string.connection_path, "rule" to R.string.connection_rule,
            "chain" to R.string.connection_chain, "start" to R.string.connection_start
        )
        fun read(row: JSONObject, index: Int): ConnectionRow {
            fun rate(name: String) = if (row.isNull(name)) null else row.optLong(name)
            val id = row.text("id")
            return ConnectionRow(id, if (id.isEmpty()) "empty-$index" else "flow-$id",
                labels.keys.associateWith { row.text(it) }, row.array("clipped").strings().toSet(),
                row.optLong("down"), row.optLong("up"), rate("down_rate"), rate("up_rate"))
        }
    }
}

@Composable
internal fun ConnectionDetails(client: ServiceClient, row: ConnectionRow, close: () -> Unit) {
    val context = LocalContext.current
    LiteDialog(tr(R.string.connection_heading), close, secure = true) {
        if (row.clipped.isNotEmpty()) Caption(tr(R.string.connection_truncated))
        for ((key, title) in ConnectionRow.labels) {
            val value = row.text(key)
            if (value.isBlank()) continue
            val copy: (() -> Unit)? = if (key in row.clipped) null else ({
                copySensitiveText(context, client, value)
            })
            SettingRow(tr(title), value, open = copy) {
                if (copy != null) Glyph(R.drawable.ic_copy, tr(R.string.log_copy), 16.dp)
            }
            SettingDivider()
        }
        Caption(row.traffic)
        Caption(row.speeds)
    }
}
