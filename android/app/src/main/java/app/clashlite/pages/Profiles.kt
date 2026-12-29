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
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.*
import org.json.JSONObject
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import app.clashlite.home.bytesLabel
import java.text.DateFormat
import java.util.Date

private data class ProfileRow(
    val id: String, val name: String, val active: Boolean, val remote: Boolean,
    val count: Int?, val updated: Long, val used: Long, val total: Long, val expires: Long, val interval: Int, val outcome: String
) {
    companion object {
        fun read(row: JSONObject): ProfileRow {
            val usage = row.optJSONObject("usage")
            return ProfileRow(row.text("id"), row.text("name"), row.optBoolean("active"),
                row.optBoolean("remote"), if (row.isNull("nodes")) null else row.getInt("nodes"),
                row.optLong("updated"), (usage?.optLong("upload") ?: 0) + (usage?.optLong("download") ?: 0),
                usage?.optLong("total") ?: 0, usage?.optLong("expire") ?: 0, row.optInt("interval"), row.text("outcome"))
        }
    }
}

@Composable
internal fun Profiles(client: ServiceClient, bottom: Dp, share: IncomingShare?, clearShare: () -> Unit) {
    val state = client.state
    val context = LocalContext.current
    var rows by remember { mutableStateOf<List<ProfileRow>>(emptyList()) }
    var requested by remember { mutableIntStateOf(1) }
    val batch = remember { BatchSelection() }
    var removed by remember { mutableStateOf("") }
    var dialog by remember { mutableStateOf(false) }
    var editing by remember { mutableStateOf<ProfileRow?>(null) }
    var document by remember { mutableStateOf<Pick?>(null) }
    var confirmation by remember { mutableStateOf<Pick?>(null) }
    var initial by remember { mutableStateOf("") }
    var importing by remember { mutableStateOf(false) }
    fun draft(value: String) {
        initial = value
        dialog = true
    }
    fun selected(uri: android.net.Uri?, image: Boolean) {
        if (uri == null) client.say(context.getString(R.string.mobile_cancel_pick))
        else document = Pick(uri, image)
    }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { selected(it, false) }
    val imagePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { selected(it, true) }
    LaunchedEffect(share) {
        if (share != null) {
            batch.reset()
            editing = null
            dialog = false
            initial = ""
            confirmation = null
            when (share) {
                is IncomingShare.Text -> draft(share.value)
                is IncomingShare.Document -> confirmation = share.pick
                is IncomingShare.Error -> client.problem(context.getString(share.message))
            }
            clearShare()
        }
    }
    LaunchedEffect(document, client.ready) {
        val target = document ?: return@LaunchedEffect
        if (!client.ready) return@LaunchedEffect
        importing = true
        try { client.importDocument(context, target)?.let { draft(it) } }
        finally { document = null; importing = false }
    }
    LaunchedEffect(client.ready, state.results, state.id, state.count, state.busy, requested) {
        if (!client.ready) return@LaunchedEffect
        val next = mutableListOf<ProfileRow>()
        for (i in 0 until requested) {
            val result = client.request("profiles", "offset" to next.size) ?: return@LaunchedEffect
            if (i == 0) {
                batch.read(result, state.busy)
                removed = result.text("removed")
            }
            val chunk = result.array("rows").objects()
            next.addAll(chunk.map(ProfileRow::read))
            if (chunk.isEmpty() || next.size >= result.optInt("count")) break
        }
        rows = next.distinctBy { it.id }
        batch.ids = batch.ids.filter { id -> rows.any { it.id == id } }
    }

    val busy = state.busy || importing
    PageHeader(Page.Profiles) {
        if (busy) CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.dp)
        if (batch.choosing) IconTool(R.drawable.ic_cancel_01, tr(R.string.cancel)) { batch.reset() }
        else if (!busy) {
            if (state.count > 1) IconTool(R.drawable.ic_list, tr(R.string.mobile_batch)) { batch.choosing = true }
            if (batch.remote > 0) IconTool(R.drawable.ic_refresh, tr(R.string.update_all)) { client.send("update_all") }
        }
    }
    val canUpdate = batch.ids.isNotEmpty() && batch.ids.all { id -> rows.any { it.id == id && it.remote } }
    BatchBar(client, batch, canUpdate, busy)
    if (!batch.choosing && !batch.updating) Row(Modifier.fillMaxWidth().padding(top = 6.dp, bottom = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        LiteAction({ draft("") }, Modifier.weight(1f), !busy, icon = R.drawable.ic_link_01) {
            Text(tr(R.string.remote), maxLines = 1)
        }
        LiteAction({
            runCatching { picker.launch(arrayOf("*/*")) }
                .onFailure { client.problem(context.getString(R.string.mobile_storage)) }
        }, Modifier.weight(1f), !busy, tone = Tone.Secondary, icon = R.drawable.ic_code) {
            Text(tr(R.string.local_yaml), maxLines = 1)
        }
        IconTool(R.drawable.ic_qr_code, tr(R.string.mobile_qr_pick), enabled = !busy) {
            runCatching { imagePicker.launch(arrayOf("image/*")) }
                .onFailure { client.problem(context.getString(R.string.mobile_storage)) }
        }
    }
    if (removed.isNotBlank() && !batch.choosing) UndoRemoval(client, removed, busy) { removed = "" }
    if (rows.isEmpty()) {
        EmptyHint(tr(if (busy || state.count > 0) R.string.mobile_loading else R.string.mobile_no_profile),
            Modifier.fillMaxSize().padding(bottom = bottom))
    } else Feed(bottom) {
        if (batch.failed > 0 && !busy && !batch.choosing) item("retry") {
            LiteTool({ client.send("retry_failed") }, Modifier.fillMaxWidth(), tone = Tone.Accent) {
                Text(tr(R.string.mobile_batch_retry, batch.failed))
            }
        }
        items(rows, key = ProfileRow::id) { row ->
            ProfileCard(row, busy, batch, {
                if (batch.choosing) batch.toggle(row.id)
                else if (!busy && !row.active) client.send("select_profile", "id" to row.id)
            }, { editing = row })
        }
        if (state.count > rows.size) item("more") {
            LiteTool({ requested++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
        }
    }
    confirmation?.let { pick ->
        val close = { confirmation = null }
        LiteDialog(tr(R.string.import_title), close, secure = true) {
            Text(tr(if (pick.image) R.string.mobile_scan_image else R.string.mobile_import_document))
            DialogFooter {
                LiteTool(close, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                LiteAction({ document = pick; close() }, enabled = client.ready && !busy) {
                    Text(tr(if (pick.image) R.string.mobile_decode else R.string.mobile_import))
                }
            }
        }
    }
    if (dialog) {
        val close = { dialog = false; initial = "" }
        ImportDialog(client, initial, close) { pick -> close(); document = pick }
    }
    editing?.let { row -> ProfileDetails(client, row) { editing = null } }
}

@Composable
private fun ProfileCard(row: ProfileRow, busy: Boolean, batch: BatchSelection, select: () -> Unit, edit: () -> Unit) {
    val locale = androidx.compose.ui.platform.LocalConfiguration.current.locales[0]
    val date = remember(locale) { DateFormat.getDateInstance(DateFormat.MEDIUM, locale) }
    val selected = row.id in batch.ids
    Panel(Modifier.clickable(enabled = !busy && (batch.choosing || !row.active), onClick = select),
        highlighted = if (batch.choosing) selected else row.active, contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Glyph(if (row.remote) R.drawable.ic_rss else R.drawable.ic_code, size = 19.dp, tint = palette.primary)
            Spacer(Modifier.width(9.dp))
            Text(row.name, Modifier.weight(1f), maxLines = 2, overflow = TextOverflow.Ellipsis,
                fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
            if (batch.choosing) LiteSwitch(selected)
            else IconTool(R.drawable.ic_more, tr(R.string.mobile_menu), !busy, onClick = edit)
        }
        val resultLabel = when (row.outcome) {
            "failed" -> R.string.mobile_batch_failed
            "unchanged" -> R.string.mobile_batch_nochange
            "updated" -> R.string.mobile_batch_done
            "cancelled" -> R.string.mobile_batch_cancelled
            else -> null
        }
        if (resultLabel != null && !busy) Caption(tr(resultLabel),
            if (row.outcome == "failed") palette.error else palette.onSurfaceVariant)
        if (row.total > 0) {
            Meter(row.used.toFloat() / row.total, Modifier.fillMaxWidth())
            Spacer(Modifier.height(5.dp))
            Caption(bytesLabel(row.used) + " / " + bytesLabel(row.total))
        }
        if (row.expires > 0) Caption(tr(R.string.mobile_expires, date.format(Date(row.expires * 1000))))
        Row(Modifier.fillMaxWidth().padding(top = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            val title = row.count?.let { tr(R.string.mobile_count, it) } ?: tr(if (row.remote) R.string.remote else R.string.mobile_local)
            Column(Modifier.weight(1f)) {
                Caption(title + if (row.updated > 0) "  ·  " + date.format(Date(row.updated * 1000)) else "")
            }
            if (row.active) Surface(shape = CircleShape, color = palette.primaryContainer) {
                Text(tr(R.string.active_profile), Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                    color = palette.onPrimaryContainer, fontWeight = FontWeight.Medium, fontSize = 12.sp)
            } else if (!batch.choosing) LiteTool(select, enabled = !busy, tone = Tone.Accent) { Text(tr(R.string.mobile_select)) }
        }
    }
}

@Composable
private fun ImportDialog(client: ServiceClient, initial: String, close: () -> Unit, open: (Pick) -> Unit) {
    val context = LocalContext.current
    // Do not save the URL in Bundle or include it in diagnostic events.
    var input by remember(initial) { mutableStateOf(initial) }
    var submitted by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    LiteDialog(tr(R.string.import_title), close, secure = true) {
        LiteField(input, tr(R.string.mobile_input), minLines = 2, maxLines = 5,
            icon = R.drawable.ic_link_01, keyboard = KeyboardType.Uri) { input = it }
        LiteTool({
            when (val item = IncomingShare.paste(context)) {
                is IncomingShare.Text -> input = item.value
                is IncomingShare.Document -> open(item.pick)
                is IncomingShare.Error -> client.problem(context.getString(item.message))
            }
        }, enabled = !submitted) { Text(tr(R.string.mobile_paste)) }
        DialogFooter {
            LiteTool(close, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            LiteAction({
                submitted = true
                scope.launch {
                    if (IncomingShare.text(input) is IncomingShare.Error) {
                        client.problem(context.getString(R.string.mobile_share_large))
                        submitted = false
                    } else if (client.request("import", "text" to input.trim()) != null) close()
                    else submitted = false
                }
            }, enabled = client.ready && input.isNotBlank() && !submitted && !client.state.busy) {
                Text(tr(R.string.mobile_import))
            }
        }
    }
}

@Composable
private fun ProfileDetails(client: ServiceClient, row: ProfileRow, close: () -> Unit) {
    var interval by remember { mutableStateOf(false) }
    var rename by remember { mutableStateOf(false) }
    var history by remember { mutableStateOf(false) }
    var copy by remember { mutableStateOf(false) }
    var remove by remember { mutableStateOf(false) }
    var name by remember { mutableStateOf(row.name) }
    var reveal by remember { mutableStateOf(false) }
    var link by remember { mutableStateOf("") }
    LaunchedEffect(reveal, client.ready) {
        link = ""
        if (reveal && client.ready) {
            val result = client.request("reveal_link", "id" to row.id)
            if (result != null) link = result.text("link") else reveal = false
        } else reveal = false
    }
    fun run(op: String, vararg fields: Pair<String, String>) {
        client.send(op, "id" to row.id, *fields, onAccepted = close)
    }
    when {
        history -> ProfileHistory(client, row.id, row.name, close)
        copy -> CopyProfile(client, row.id, row.name, null, close)
        interval -> EditInterval(client, row.id, row.interval, close)
        remove -> LiteDialog(tr(R.string.confirm_delete), close) {
            Text(row.name, fontWeight = FontWeight.SemiBold)
            Caption(tr(when {
                client.state.count <= 1 -> R.string.library_remove_last
                row.active -> R.string.mobile_active_remove
                else -> R.string.library_remove_inactive
            }))
            DialogFooter {
                LiteTool(close, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                LiteAction({ run("remove") }, tone = Tone.Danger) { Text(tr(R.string.remove)) }
            }
        }
        rename -> LiteDialog(tr(R.string.rename_profile), close) {
            LiteField(name, tr(R.string.name)) { name = it }
            DialogFooter {
                LiteTool(close, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                LiteAction({ run("rename", "name" to name.trim()) },
                    enabled = name.isNotBlank() && name.trim() != row.name) { Text(tr(R.string.save)) }
            }
        }
        else -> LiteSheet(row.name, close, secure = reveal) {
            if (row.remote) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Caption(tr(R.string.remote))
                        if (reveal && link.isNotEmpty()) SelectionContainer { Text(link, fontSize = 14.sp) }
                        else Text("************", color = palette.onSurfaceVariant)
                    }
                    IconTool(if (reveal) R.drawable.ic_eye_off else R.drawable.ic_eye,
                        tr(if (reveal) R.string.mobile_hide_link else R.string.show_link)) { reveal = !reveal }
                }
                SettingDivider()
                SettingRow(tr(R.string.update), icon = R.drawable.ic_refresh, open = { run("update") }) {}
                SettingDivider()
                SettingRow(tr(R.string.mobile_interval), open = { interval = true }) {
                    Caption(if (row.interval > 0) tr(R.string.mobile_interval_every, row.interval) else tr(R.string.mobile_manual))
                }
                SettingDivider()
            }
            SettingRow(tr(R.string.history), icon = R.drawable.ic_backup, open = { history = true }) {}
            SettingDivider()
            SettingRow(tr(R.string.mobile_copy_profile), open = { copy = true }) {}
            SettingDivider()
            SettingRow(tr(R.string.rename_profile), icon = R.drawable.ic_sliders_horizontal, open = { rename = true }) {}
            SettingDivider()
            SettingRow(tr(R.string.remove), icon = R.drawable.ic_delete_02, open = { remove = true }) {}
        }
    }
}
