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
import androidx.compose.foundation.text.selection.SelectionContainer
import java.text.DateFormat
import java.util.Date

private data class ProfileRow(
    val revision: Long, val id: String, val name: String, val active: Boolean, val remote: Boolean,
    val count: Int?, val updated: Long, val quota: ProfileQuota?, val interval: Int, val outcome: String, val enhanced: Boolean, val missing: Int
) {
    companion object {
        fun read(row: JSONObject, revision: Long): ProfileRow {
            return ProfileRow(revision, row.text("id"), row.text("name"), row.optBoolean("active"),
                row.optBoolean("remote"), if (row.isNull("nodes")) null else row.getInt("nodes"),
                row.optLong("updated"), ProfileQuota.read(row), row.optInt("interval"), row.text("outcome"), row.optBoolean("enhanced"), row.optInt("missing"))
        }
    }
}

@Composable
internal fun Profiles(client: ServiceClient, bottom: Dp, share: IncomingShare?, clearShare: () -> Unit) {
    val state = client.state
    val context = LocalContext.current
    var rows by remember(client.generation) { mutableStateOf<List<ProfileRow>>(emptyList()) }
    var requested by remember { mutableIntStateOf(1) }
    val batch = remember(client.generation) { BatchSelection() }
    var global by remember { mutableStateOf(false) }
    var removed by remember(client.generation) { mutableStateOf<RemovedProfile?>(null) }
    var dialog by remember { mutableStateOf(false) }
    var scanning by remember { mutableStateOf(false) }
    var editing by remember(client.generation) { mutableStateOf<ProfileRow?>(null) }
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
            scanning = false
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
    LaunchedEffect(client.ready, client.generation, state.results, state.id, state.count, state.busy,
        state.removalTicket, requested) {
        if (!client.ready) return@LaunchedEffect
        val next = mutableListOf<ProfileRow>()
        for (i in 0 until requested) {
            val result = client.request("profiles", "offset" to next.size) ?: return@LaunchedEffect
            // A refresh or an undo may finish between pages. Never combine rows
            // or removal actions from two different catalog snapshots.
            if (result.optLong("revision", -1) != state.results ||
                result.optLong("removal_ticket") != state.removalTicket) return@LaunchedEffect
            if (i == 0) {
                if (batch.read(result, state.busy)) client.problem(context.getString(R.string.profile_stale))
                removed = RemovedProfile(result.text("removed"), state.removalTicket)
            }
            val chunk = result.array("rows").objects()
            next.addAll(chunk.map { ProfileRow.read(it, state.results) })
            if (chunk.isEmpty() || next.size >= result.optInt("count")) break
        }
        rows = next.distinctBy { it.id }
        batch.ids = batch.ids.filter { id -> rows.any { it.id == id } }
    }

    val busy = state.busy || importing || (rows.isNotEmpty() && rows.first().revision != state.results)
    PageHeader(Page.Profiles) {
        if (busy) CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.dp)
        if (batch.choosing) IconTool(R.drawable.ic_cancel_01, tr(R.string.cancel)) { batch.reset() }
        else if (!busy) {
            IconTool(R.drawable.ic_code, tr(R.string.enhance_global)) { global = true }
            if (state.count > 1) IconTool(R.drawable.ic_list, tr(R.string.mobile_batch)) { batch.choosing = true }
            if (batch.remote > 1) IconTool(R.drawable.ic_refresh, tr(R.string.update_all)) { client.send("update_all", "revision" to batch.revision) }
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
        IconTool(R.drawable.ic_qr_code, tr(R.string.mobile_qr_scan), enabled = !busy) { scanning = true }
    }
    removed?.takeIf { !batch.choosing && client.ready && it.matches(state.removalTicket) }?.let {
        UndoRemoval(client, it, busy)
    }
    if (rows.isEmpty()) {
        EmptyHint(tr(if (busy || state.count > 0) R.string.mobile_loading else R.string.mobile_no_profile),
            Modifier.fillMaxSize().padding(bottom = bottom))
    } else Feed(bottom) {
        if (batch.failed > 0 && !busy && !batch.choosing) item("retry") {
            LiteTool({ client.send("retry_failed", "revision" to batch.revision) }, Modifier.fillMaxWidth(), tone = Tone.Accent) {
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
    if (global) EnhanceSheet(client, null, tr(R.string.enhance_global)) { global = false }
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
    if (scanning) QrScanner(client, close = { scanning = false }, album = {
        scanning = false
        runCatching { imagePicker.launch(arrayOf("image/*")) }
            .onFailure { client.problem(context.getString(R.string.mobile_storage)) }
    }) { value ->
        scanning = false
        draft(value)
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
        highlighted = if (batch.choosing) selected else row.active,
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp), contentSpacing = CardContentGap) {
        val resultLabel = when (row.outcome) {
            "failed" -> R.string.mobile_batch_failed
            "unchanged" -> R.string.mobile_batch_nochange
            "updated" -> R.string.mobile_batch_done
            "cancelled" -> R.string.mobile_batch_cancelled
            else -> null
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(CardContentGap)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(9.dp)) {
                    Glyph(if (row.remote) R.drawable.ic_rss else R.drawable.ic_code, size = 19.dp, tint = palette.primary)
                    Text(row.name, maxLines = 2, overflow = TextOverflow.Ellipsis,
                        fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
                }
                if (resultLabel != null && !busy) Caption(tr(resultLabel),
                    if (row.outcome == "failed") palette.error else palette.onSurfaceVariant)
                row.quota?.let { QuotaReadout(it) }
            }
            if (batch.choosing) LiteSwitch(selected)
            else IconTool(R.drawable.ic_more, tr(R.string.mobile_menu), !busy, onClick = edit)
        }
        if (row.missing > 0) Caption(tr(R.string.profile_missing_count, row.missing), palette.error)
        row.quota?.let { QuotaDetail(it) }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            val source = tr(if (row.remote) R.string.remote else R.string.mobile_local)
            val title = row.count?.let { source + " · " + quantityText(R.plurals.mobile_count, it) } ?: source
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(CardContentGap)) {
                Caption(title)
                if (row.updated in 1..(Long.MAX_VALUE / 1000)) Caption(date.format(Date(row.updated * 1000)))
            }
            if (row.active) ValueTag(tr(R.string.active_profile), TagTone.Positive)
            else if (!batch.choosing) LiteTool(select, enabled = !busy, tone = Tone.Plain) { Text(tr(R.string.mobile_select)) }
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
    var panel by remember(row.id) { mutableStateOf<ProfilePanel?>(null) }
    var interval by remember { mutableStateOf(false) }
    var rename by remember { mutableStateOf(false) }
    var enhance by remember { mutableStateOf(false) }
    var nodeCopy by remember { mutableStateOf(false) }
    var history by remember { mutableStateOf(false) }
    var copy by remember { mutableStateOf(false) }
    var remove by remember { mutableStateOf(false) }
    var name by remember { mutableStateOf(row.name) }
    var reveal by remember { mutableStateOf(false) }
    var link by remember { mutableStateOf("") }
    if (row.revision != client.state.results && panel == null && !enhance && !nodeCopy) {
        val stale = tr(R.string.profile_stale)
        LaunchedEffect(row.revision) {
            client.problem(stale)
            close()
        }
        return
    }
    StartedEffect(row.id) {
        { reveal = false; link = "" }
    }
    LaunchedEffect(reveal, client.ready) {
        link = ""
        if (reveal && client.ready) {
            val result = client.request("reveal_link", "id" to row.id)
            if (reveal && result != null && client.state.results == row.revision) {
                link = result.text("link")
            } else reveal = false
        } else reveal = false
    }
    fun show(target: ProfilePanel) {
        reveal = false
        link = ""
        panel = target
    }
    fun run(op: String, vararg fields: Pair<String, String>) {
        client.send(op, "id" to row.id, "revision" to row.revision, *fields, onAccepted = close)
    }
    when {
        panel != null -> ProfileEditor(client, row.id, row.name, requireNotNull(panel), close)
        enhance -> EnhanceSheet(client, row.id, row.name, close)
        nodeCopy -> NodeEditor(client, DraftSource(row.id, row.name), close)
        history -> ProfileHistory(client, row.id, row.name, row.revision, close)
        copy -> CopyProfile(client, row.id, row.name, null, row.revision, close)
        interval -> EditInterval(client, row.id, row.interval, row.revision, close)
        remove -> LiteDialog(tr(R.string.confirm_delete), close) {
            Text(row.name, fontWeight = FontWeight.SemiBold)
            Caption(tr(when {
                client.state.count <= 1 -> R.string.library_remove_last
                row.active -> R.string.mobile_active_remove
                else -> R.string.library_remove_inactive
            }))
            DialogFooter {
                LiteTool(close, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                LiteAction({ run("remove") }, enabled = client.ready && !client.state.busy, tone = Tone.Danger) { Text(tr(R.string.remove)) }
            }
        }
        rename -> LiteDialog(tr(R.string.rename_profile), close) {
            LiteField(name, tr(R.string.name)) { name = it }
            DialogFooter {
                LiteTool(close, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                LiteAction({ run("rename", "name" to name.trim()) },
                    enabled = client.ready && !client.state.busy && name.isNotBlank() && name.trim() != row.name) { Text(tr(R.string.save)) }
            }
        }
        else -> LiteSheet(row.name, close, secure = reveal) {
            if (row.remote) {
                Row(Modifier.fillMaxWidth().heightIn(min = SettingHeight).padding(horizontal = 4.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Glyph(R.drawable.ic_link_01, size = 19.dp, tint = palette.onSurfaceVariant)
                    Column(Modifier.weight(1f)) {
                        Caption(tr(R.string.remote))
                        if (reveal && link.isNotEmpty()) SelectionContainer { Text(link, fontSize = 14.sp) }
                        else Text("************", color = palette.onSurfaceVariant)
                    }
                    IconTool(R.drawable.ic_qr_code, tr(R.string.profile_qr)) { show(ProfilePanel.Qr) }
                    IconTool(if (reveal) R.drawable.ic_eye_off else R.drawable.ic_eye,
                        tr(if (reveal) R.string.mobile_hide_link else R.string.show_link)) { reveal = !reveal }
                }
                SettingDivider()
                SheetAction(R.drawable.ic_refresh, tr(R.string.update)) { run("update") }
                SheetAction(R.drawable.ic_clock, tr(R.string.mobile_interval),
                    detail = if (row.interval > 0) tr(R.string.mobile_interval_every, row.interval) else tr(R.string.mobile_manual),
                    drillIn = true) { interval = true }
                SettingDivider()
            }
            if (row.missing > 0) SheetAction(R.drawable.ic_list, tr(R.string.profile_missing),
                detail = row.missing.toString(), drillIn = true) { show(ProfilePanel.Missing) }
            SheetAction(R.drawable.ic_sliders_horizontal, tr(R.string.profile_options), drillIn = true) {
                show(ProfilePanel.Options)
            }
            if (!row.remote && !row.enhanced) SheetAction(R.drawable.ic_pencil, tr(R.string.document_title),
                drillIn = true) { show(ProfilePanel.Document) }
            SheetAction(R.drawable.ic_server_stack_01, tr(R.string.editor_from_profile), drillIn = true) { nodeCopy = true }
            SheetAction(R.drawable.ic_shield, tr(R.string.config_check), drillIn = true) {
                show(ProfilePanel.Check)
            }
            SheetAction(R.drawable.ic_code, tr(R.string.profile_patch), drillIn = true) { show(ProfilePanel.Patch) }
            if (client.state.count > 1) SheetAction(R.drawable.ic_list, tr(R.string.profile_order), drillIn = true) {
                show(ProfilePanel.Order)
            }
            if (!row.enhanced) SheetAction(R.drawable.ic_code, tr(R.string.enhance_profile), drillIn = true) { enhance = true }
            SheetAction(R.drawable.ic_backup, tr(R.string.history), drillIn = true) { history = true }
            SheetAction(R.drawable.ic_copy, tr(R.string.mobile_copy_profile), drillIn = true) { copy = true }
            SheetAction(R.drawable.ic_pencil, tr(R.string.rename_profile), drillIn = true) { rename = true }
            SettingDivider()
            SheetAction(R.drawable.ic_delete_02, tr(R.string.remove), danger = true) { remove = true }
        }
    }
}
