package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.launch
import java.text.DateFormat
import java.util.Date

private data class Version(val id: String, val time: Long, val count: Int?, val kind: String)

internal data class RemovedProfile(val name: String, val ticket: Long) {
    fun matches(current: Long) = name.isNotBlank() && ticket > 0L && current == ticket
}

@Composable
internal fun UndoRemoval(client: ServiceClient, item: RemovedProfile, busy: Boolean) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(tr(R.string.mobile_removed, item.name), Modifier.weight(1f), maxLines = 1,
            overflow = TextOverflow.Ellipsis, color = palette.onSurfaceVariant, fontSize = 14.sp)
        LiteTool({ client.send("undo_remove", "ticket" to item.ticket) }, enabled = !busy, tone = Tone.Accent) {
            Text(tr(R.string.undo))
        }
        IconTool(R.drawable.ic_cancel_01, tr(R.string.mobile_undo_dismiss), !busy) {
            // Keep the action available until the service confirms persistence.
            client.send("dismiss_removal", "ticket" to item.ticket)
        }
    }
}

@Composable
internal fun CopyProfile(client: ServiceClient, id: String, title: String,
    version: String?, revision: Long, cancel: () -> Unit, close: () -> Unit) {
    val initial = tr(R.string.mobile_copy_title, title)
    var name by remember { mutableStateOf(initial) }
    var pending by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    FormSheet(tr(R.string.mobile_copy_profile), close) {
        LiteField(name, tr(R.string.name), icon = R.drawable.ic_pencil) { name = it }
        Caption(tr(R.string.mobile_copy_note))
        DialogFooter {
            DialogAction(cancel, enabled = !pending, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            DialogAction({
                pending = true
                scope.launch {
                    if (client.request("copy_profile", "id" to id, "name" to name.trim(),
                            "version" to version, "revision" to revision) != null)
                        close()
                    else pending = false
                }
            }, enabled = client.ready && !client.state.busy && !pending && validProfileName(name)) {
                Text(tr(R.string.save))
            }
        }
    }
}

@Composable
internal fun ProfileHistory(client: ServiceClient, id: String, title: String, revision: Long, close: () -> Unit) {
    val locale = LocalConfiguration.current.locales[0]
    val formatter = remember(locale) {
        DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT, locale)
    }
    var versions by remember(id) { mutableStateOf(emptyList<Version>()) }
    var loading by remember(id) { mutableStateOf(true) }
    var error by remember(id) { mutableStateOf(false) }
    var selected by remember(id) { mutableStateOf<Version?>(null) }
    var preview by remember(id) { mutableStateOf(false) }
    var copy by remember(id) { mutableStateOf(false) }
    LaunchedEffect(client.ready, id) {
        if (!client.ready) return@LaunchedEffect
        loading = true
        val response = client.request("profile_history", "id" to id)
            ?.takeIf { it.optLong("revision", -1) == revision }
        error = response == null
        versions = response?.array("rows")?.objects()?.map {
            Version(it.text("id"), it.optLong("at").takeIf { time -> time > 0 } ?: it.optLong("saved"),
                if (it.isNull("nodes")) null else it.optInt("nodes"), it.text("kind"))
        }.orEmpty()
        loading = false
    }

    val scroll = rememberScrollState()
    val version = selected
    when {
        preview && version != null -> DocumentSheet(client, id, formatter.format(Date(version.time * 1000)),
            DocumentKind.History(version.id)) { preview = false }
        copy && version != null -> CopyProfile(client, id, title, version.id, revision, { copy = false }, close)
        version != null -> FormSheet(tr(R.string.restore), { selected = null }) {
            Text(formatter.format(Date(version.time * 1000)), fontWeight = FontWeight.SemiBold)
            LiteTool({ preview = true }, Modifier.fillMaxWidth(), enabled = client.ready && !client.state.busy,
                icon = R.drawable.ic_code) { Text(tr(R.string.document_view)) }
            Caption(tr(R.string.restore_hint))
            DialogFooter {
                DialogAction({ copy = true }, tone = Tone.Secondary) { Text(tr(R.string.mobile_copy_profile)) }
                DialogAction({
                    client.send("restore_version", "id" to id, "version" to version.id,
                        "revision" to revision, onAccepted = close)
                }, enabled = client.ready && !client.state.busy) { Text(tr(R.string.restore)) }
            }
        }
        else -> LiteSheet(tr(R.string.history), close, scrollState = scroll) {
            when {
                loading -> CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                error -> Caption(tr(R.string.mobile_history_loading_failed))
                versions.isEmpty() -> Caption(tr(R.string.mobile_no_history))
                else -> versions.forEachIndexed { i, row ->
                    if (i > 0) SettingDivider()
                    val detail = when (row.kind) {
                        "update" -> tr(R.string.update)
                        "restore" -> tr(R.string.restore)
                        "edit" -> tr(R.string.edit)
                        else -> null
                    }
                    SettingRow(formatter.format(Date(row.time * 1000)), detail, open = { selected = row }) {
                        row.count?.let { Caption(quantityText(R.plurals.mobile_count, it)) }
                            ?: Caption(tr(R.string.mobile_history_open))
                    }
                }
            }
        }
    }
}
