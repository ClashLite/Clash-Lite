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
import androidx.compose.ui.platform.LocalResources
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
    val resources = LocalResources.current
    var rows by remember(client.generation) { mutableStateOf<List<ProfileRow>>(emptyList()) }
    var requested by remember { mutableIntStateOf(1) }
    val batch = remember(client.generation) { BatchSelection() }
    var global by remember { mutableStateOf(false) }
    // 不交给 SaveableStateProvider，离开订阅页即结束这一轮撤销。
    var requestedAt by remember { mutableStateOf<Long?>(null) }
    var removed by remember { mutableStateOf<RemovedProfile?>(null) }
    DisposableEffect(client) {
        onDispose {
            val item = removed
            if (item != null && item.matches(client.state.removalTicket) && client.ready && !client.state.busy) {
                client.send("dismiss_removal", "ticket" to item.ticket)
            }
        }
    }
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
        if (uri == null) client.say(resources.getString(R.string.mobile_cancel_pick))
        else document = Pick(uri, image)
    }
    val pickLocal = rememberLocalPicker(client) { selected(it, false) }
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
                is IncomingShare.Error -> client.problem(resources.getString(share.message))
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
                if (batch.read(result, state.busy)) client.problem(resources.getString(R.string.profile_stale))
                removed = removalForPage(requestedAt, result.text("removed"), state.removalTicket)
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
        if (busy && !headerTaskVisible()) LiteLoader(Modifier.size(22.dp), strokeWidth = 2.dp)
        if (batch.choosing) IconTool(R.drawable.ic_cancel_01, tr(R.string.cancel)) { batch.reset() }
        else if (!busy) {
            IconTool(R.drawable.ic_code, tr(R.string.enhance_global)) { global = true }
            if (state.count > 1) IconTool(R.drawable.ic_list, tr(R.string.mobile_batch)) { batch.choosing = true }
            ProfileRefresh(client, batch)
        }
    }
    val canUpdate = batch.ids.isNotEmpty() && batch.ids.all { id -> rows.any { it.id == id && it.remote } }
    PageBody {
        Feed(bottom, floatingBar = {
            BatchBar(client, batch, canUpdate, busy)
            if (!batch.choosing && !batch.updating) Row(Modifier.fillMaxWidth().padding(top = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                LiteAction({ draft("") }, Modifier.weight(1f), !busy, icon = R.drawable.ic_link_01) {
                    Text(tr(R.string.remote), maxLines = 1)
                }
                LiteAction(pickLocal, Modifier.weight(1f), !busy, tone = Tone.Secondary, icon = R.drawable.ic_folder_open) {
                    Text(tr(R.string.local_yaml), maxLines = 1)
                }
                IconTool(R.drawable.ic_qr_code, tr(R.string.mobile_qr_scan), enabled = !busy) { scanning = true }
            }
        }) {
            if (rows.isEmpty()) {
                item("empty") {
                    EmptyHint(tr(if (busy || state.count > 0) R.string.mobile_loading else R.string.mobile_no_profile),
                        Modifier.fillParentMaxHeight())
                }
                return@Feed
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
    }
    removed?.takeIf { it.matches(state.removalTicket) }?.let { item ->
        ProfileUndo(client, item, bottom) { requestedAt = null; removed = null }
    }
    if (global) EnhanceSheet(client, null, tr(R.string.enhance_global)) { global = false }
    confirmation?.let { pick ->
        val close = { confirmation = null }
        FormSheet(tr(R.string.import_title), close, secure = true) {
            Text(tr(if (pick.image) R.string.mobile_scan_image else R.string.mobile_import_document))
            ConfirmActions(
                tr(if (pick.image) R.string.mobile_decode else R.string.mobile_import),
                close, enabled = client.ready && !busy
            ) {
                document = pick
                close()
            }
        }
    }
    if (scanning) QrScanner(client, close = { scanning = false }, album = {
        scanning = false
        runCatching { imagePicker.launch(arrayOf("image/*")) }
            .onFailure { client.problem(resources.getString(R.string.mobile_storage)) }
    }) { value ->
        scanning = false
        draft(value)
    }
    if (dialog) {
        val close = { dialog = false; initial = "" }
        ImportDialog(client, initial, close) { pick -> close(); document = pick }
    }
    editing?.let { row ->
        ProfileDetails(client, row, onRemove = { requestedAt = client.state.removalTicket }) { editing = null }
    }
}

// 重试复用标题栏的刷新入口，批量失败时不在订阅列表前插入操作行。
@Composable
private fun ProfileRefresh(client: ServiceClient, batch: BatchSelection) {
    val all = batch.remote > 1
    val retry = batch.failed > 0
    if (!all && !retry) return
    var opened by remember(batch.revision, all, retry) { mutableStateOf(false) }
    fun refresh(failedOnly: Boolean) {
        opened = false
        client.send(if (failedOnly) "retry_failed" else "update_all", "revision" to batch.revision)
    }
    val retryLabel = tr(R.string.mobile_batch_retry, batch.failed)
    Box {
        IconTool(R.drawable.ic_refresh, if (all) tr(R.string.update_all) else retryLabel) {
            if (all && retry) opened = true else refresh(retry)
        }
        LiteActionMenu(opened, { opened = false }) {
            listOf(
                ActionItem(R.drawable.ic_refresh, retryLabel) { refresh(true) },
                ActionItem(R.drawable.ic_refresh, tr(R.string.update_all)) { refresh(false) }
            )
        }
    }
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
                    Glyph(if (row.remote) R.drawable.ic_rss else R.drawable.ic_code, size = 19.dp)
                    Text(row.name, maxLines = 2, overflow = TextOverflow.Ellipsis,
                        fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
                }
                if (resultLabel != null && !busy) Caption(tr(resultLabel),
                    if (row.outcome == "failed") palette.error else palette.onSurfaceVariant)
                row.quota?.let { QuotaReadout(it) }
            }
            if (batch.choosing) BatchCheck(selected, !busy, select)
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
            if (row.active) ValueTag(tr(R.string.active_profile), TagTone.Positive, showDot = true)
            else if (!batch.choosing) LiteTool(select, enabled = !busy, tone = Tone.Plain) { Text(tr(R.string.mobile_select)) }
        }
    }
}

@Composable
private fun ImportDialog(client: ServiceClient, initial: String, close: () -> Unit, open: (Pick) -> Unit) {
    val context = LocalContext.current
    val resources = LocalResources.current
    // Do not save the URL in Bundle or include it in diagnostic events.
    var input by remember(initial) { mutableStateOf(initial) }
    var submitted by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    fun paste() {
        when (val item = IncomingShare.paste(context)) {
            is IncomingShare.Text -> input = item.value
            is IncomingShare.Document -> open(item.pick)
            is IncomingShare.Error -> client.problem(resources.getString(item.message))
        }
    }
    FormSheet(tr(R.string.import_title), close, secure = true, footer = {
        ConfirmActions(
            tr(R.string.mobile_import), close, fullWidth = true,
            enabled = client.ready && input.isNotBlank() && !submitted && !client.state.busy
        ) {
            submitted = true
            scope.launch {
                if (IncomingShare.text(input) is IncomingShare.Error) {
                    client.problem(resources.getString(R.string.mobile_share_large))
                    submitted = false
                } else if (client.request("import", "text" to input.trim()) != null) close()
                else submitted = false
            }
        }
    }) {
        LiteField(input, tr(R.string.mobile_input), maxLines = 5, inlineHint = true,
            icon = R.drawable.ic_link_01, keyboard = KeyboardType.Uri, trailing = {
                if (input.isEmpty()) {
                    IconTool(R.drawable.ic_clipboard, tr(R.string.mobile_paste), enabled = !submitted, onClick = ::paste)
                } else {
                    IconTool(R.drawable.ic_cancel_01, tr(R.string.clear_filter), enabled = !submitted) { input = "" }
                }
            }) { input = it }
    }
}

internal sealed interface ProfileDestination

private enum class ProfileTask : ProfileDestination {
    Actions, Interval, Rename, Enhance, NodeCopy, History, Copy, Remove
}

@Composable
private fun ProfileDetails(client: ServiceClient, row: ProfileRow, onRemove: () -> Unit, close: () -> Unit) {
    var page by remember(row.id) { mutableStateOf<ProfileDestination>(ProfileTask.Actions) }
    val scroll = rememberScrollState()
    var reveal by remember { mutableStateOf(false) }
    var link by remember { mutableStateOf("") }
    if (row.revision != client.state.results && page !is ProfilePanel &&
        page != ProfileTask.Enhance && page != ProfileTask.NodeCopy) {
        return ExpiredEditor(client, close, R.string.profile_stale)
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
    fun show(target: ProfileDestination) {
        reveal = false
        link = ""
        page = target
    }
    fun run(op: String, vararg fields: Pair<String, String>) {
        client.send(op, "id" to row.id, "revision" to row.revision, *fields, onAccepted = close)
    }
    // 取消仅丢弃当前草稿。提交成功或关闭整个抽屉才退出订阅操作。
    val cancel = { show(ProfileTask.Actions) }
    when (val destination = page) {
        is ProfilePanel -> ProfileEditor(client, row.id, row.name, destination, cancel, close)
        ProfileTask.Enhance -> EnhanceSheet(client, row.id, row.name, close)
        ProfileTask.NodeCopy -> NodeEditor(client, DraftSource(row.id, row.name), close)
        ProfileTask.History -> ProfileHistory(client, row.id, row.name, row.revision, close)
        ProfileTask.Copy -> CopyProfile(client, row.id, row.name, null, row.revision, cancel, close)
        ProfileTask.Interval -> EditInterval(client, row.id, row.interval, row.revision, cancel, close)
        ProfileTask.Remove -> FormSheet(tr(R.string.confirm_delete), close) {
            Text(row.name, fontWeight = FontWeight.SemiBold)
            Caption(tr(when {
                client.state.count <= 1 -> R.string.library_remove_last
                row.active -> R.string.mobile_active_remove
                else -> R.string.library_remove_inactive
            }))
            ConfirmActions(tr(R.string.remove), cancel, enabled = client.ready && !client.state.busy,
                tone = Tone.Danger) {
                onRemove()
                run("remove")
            }
        }
        ProfileTask.Rename -> FormSheet(tr(R.string.rename_profile), close) {
            var name by remember(row.id) { mutableStateOf(row.name) }
            LiteField(name, tr(R.string.name), icon = R.drawable.ic_pencil) { name = it }
            ConfirmActions(
                tr(R.string.save), cancel,
                enabled = client.ready && !client.state.busy && validProfileName(name) && name.trim() != row.name
            ) { run("rename", "name" to name.trim()) }
        }
        ProfileTask.Actions -> LiteSheet(row.name, close, secure = reveal, scrollState = scroll) {
            if (row.remote) {
                Row(Modifier.fillMaxWidth().heightIn(min = SettingHeight).padding(horizontal = 4.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Glyph(R.drawable.ic_link_01, size = 19.dp)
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
                    drillIn = true) { show(ProfileTask.Interval) }
                SettingDivider()
            }
            if (row.missing > 0) SheetAction(R.drawable.ic_list, tr(R.string.profile_missing),
                detail = row.missing.toString(), drillIn = true) { show(ProfilePanel.Missing) }
            SheetAction(R.drawable.ic_sliders_horizontal, tr(R.string.profile_options), drillIn = true) {
                show(ProfilePanel.Options)
            }
            if (!row.remote && !row.enhanced) SheetAction(R.drawable.ic_pencil, tr(R.string.document_title),
                drillIn = true) { show(ProfilePanel.Document) }
            SheetAction(R.drawable.ic_server_stack_01, tr(R.string.editor_from_profile), drillIn = true) { show(ProfileTask.NodeCopy) }
            SheetAction(R.drawable.ic_shield, tr(R.string.config_check), drillIn = true) {
                show(ProfilePanel.Check)
            }
            SheetAction(R.drawable.ic_code, tr(R.string.profile_patch), drillIn = true) { show(ProfilePanel.Patch) }
            if (client.state.count > 1) SheetAction(R.drawable.ic_list, tr(R.string.profile_order), drillIn = true) {
                show(ProfilePanel.Order)
            }
            if (!row.enhanced) SheetAction(R.drawable.ic_code, tr(R.string.enhance_profile), drillIn = true) { show(ProfileTask.Enhance) }
            SheetAction(R.drawable.ic_backup, tr(R.string.history), drillIn = true) { show(ProfileTask.History) }
            SheetAction(R.drawable.ic_copy, tr(R.string.mobile_copy_profile), drillIn = true) { show(ProfileTask.Copy) }
            SheetAction(R.drawable.ic_pencil, tr(R.string.rename_profile), drillIn = true) { show(ProfileTask.Rename) }
            SettingDivider()
            SheetAction(R.drawable.ic_delete_02, tr(R.string.remove), danger = true) { show(ProfileTask.Remove) }
        }
    }
}
