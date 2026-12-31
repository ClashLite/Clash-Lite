package app.clashlite.pages

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import org.json.JSONArray
import org.json.JSONObject

@Stable
internal class BatchSelection {
    var choosing by mutableStateOf(false)
    var ids by mutableStateOf(listOf<String>())
    var merging by mutableStateOf(false)
    var updating by mutableStateOf(false)
    var cancelling by mutableStateOf(false)
    var failed by mutableIntStateOf(0)
    var remote by mutableIntStateOf(0)

    var revision by mutableLongStateOf(-1L)
        private set

    fun moveTo(next: Long): Boolean {
        val changed = choosing && revision >= 0 && revision != next
        if (changed) reset()
        revision = next
        return changed
    }

    fun read(data: JSONObject, busy: Boolean): Boolean {
        val changed = moveTo(data.optLong("revision", -1L))
        updating = busy && data.optBoolean("batch")
        if (!updating || data.optBoolean("cancelling")) cancelling = data.optBoolean("cancelling")
        failed = data.optInt("failed")
        remote = data.optInt("remote")
        return changed
    }

    fun reset() { choosing = false; ids = emptyList(); merging = false }
    fun toggle(id: String) { ids = if (id in ids) ids - id else ids + id }
}

@Composable
internal fun BatchBar(client: ServiceClient, batch: BatchSelection, canUpdate: Boolean, busy: Boolean) {
    BackHandler(batch.choosing && !batch.merging) { batch.reset() }
    if (batch.choosing) {
        Row(Modifier.fillMaxWidth().padding(vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(quantityText(R.plurals.mobile_selection, batch.ids.size), Modifier.weight(1f),
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            LiteTool({
                client.send("update_many", "revision" to batch.revision, "ids" to JSONArray(batch.ids)) { batch.reset() }
            }, enabled = !busy && canUpdate) { Text(tr(R.string.update)) }
            LiteAction({ batch.merging = true }, enabled = !busy && batch.ids.size >= 2) {
                Text(tr(R.string.mobile_batch_merge))
            }
        }
    } else if (batch.updating) {
        Row(Modifier.fillMaxWidth().padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(tr(if (batch.cancelling) R.string.mobile_batch_cancel else R.string.mobile_batch_refresh), Modifier.weight(1f))
            LiteTool({
                client.send("cancel_updates", "revision" to batch.revision) { batch.cancelling = true }
            }, enabled = !batch.cancelling) { Text(tr(R.string.cancel)) }
        }
    }
    if (batch.merging) {
        val close = { batch.merging = false }
        var name by remember { mutableStateOf("") }
        FormSheet(tr(R.string.merge), close) {
            LiteField(name, tr(R.string.name), icon = R.drawable.ic_pencil) { name = it }
            Caption(tr(R.string.mobile_batch_detail))
            DialogFooter {
                DialogAction(close, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                DialogAction({
                    client.send("merge", "revision" to batch.revision,
                        "ids" to JSONArray(batch.ids), "name" to name.trim()) { batch.reset() }
                }, enabled = !busy && validProfileName(name)) { Text(tr(R.string.mobile_batch_merge)) }
            }
        }
    }
}

@Composable
internal fun EditInterval(
    client: ServiceClient, id: String, initial: Int, revision: Long, cancel: () -> Unit, close: () -> Unit
) {
    var value by remember { mutableStateOf(initial.takeIf { it > 0 }?.toString().orEmpty()) }
    val minutes = value.toIntOrNull()
    val valid = value.isBlank() || (minutes != null && minutes in 1..10080)
    FormSheet(tr(R.string.mobile_interval), close) {
        LiteField(value, tr(R.string.interval), error = !valid, icon = R.drawable.ic_clock, keyboard = KeyboardType.Number) { value = it }
        Caption(tr(if (valid) R.string.mobile_interval_range else R.string.mobile_interval_invalid),
            if (valid) palette.onSurfaceVariant else palette.error)
        DialogFooter {
            DialogAction(cancel, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            DialogAction({ client.send("set_interval", "id" to id, "minutes" to minutes,
                "revision" to revision, onAccepted = close) },
                enabled = valid && !client.state.busy && (minutes ?: 0) != initial) { Text(tr(R.string.save)) }
        }
    }
}
