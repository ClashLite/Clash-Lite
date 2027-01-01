package app.clashlite.pages

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.delay

private enum class Sample(val label: Int, val text: Int, val kind: NoticeKind) {
    Info(R.string.debug_info, R.string.debug_sample_info, NoticeKind.Normal),
    Success(R.string.debug_success, R.string.debug_sample_success, NoticeKind.Success),
    Warning(R.string.debug_warning, R.string.debug_sample_warning, NoticeKind.Warning),
    Error(R.string.debug_error, R.string.debug_sample_error, NoticeKind.Failure),
    Danger(R.string.debug_danger, R.string.debug_sample_danger, NoticeKind.Danger),
    Confirm(R.string.debug_confirm, R.string.debug_sample_confirm, NoticeKind.Confirm)
}

// 演示只接受 UI 参数，不能拿到 ServiceClient、文件、安装器或 VPN 控制器。
@Composable
internal fun DebugGallery(bottom: Dp, close: () -> Unit) {
    BackHandler(onBack = close)
    StartedEffect(Unit) { close }
    val resources = LocalResources.current
    val notices = remember { mutableStateOf<Notice?>(null) }
    val toasts = remember { mutableStateOf<Notice?>(null) }
    val progress = remember { TaskIndicator() }
    var undo by remember { mutableStateOf<Notice?>(null) }
    var ticket by remember { mutableLongStateOf(0) }
    var run by remember { mutableIntStateOf(0) }
    var unknown by remember { mutableStateOf(false) }
    fun done() { notices.value = Notice(resources.getString(R.string.debug_simulate), NoticeKind.Normal) }
    LaunchedEffect(run) {
        if (run == 0) return@LaunchedEffect
        progress.value = null
        val total = if (unknown) 0L else 100L * 65536L
        for (percent in 0..100) {
            progress.value = TaskProgress(R.string.task_subscription, percent * 65536L, total, download = true)
            delay(55)
        }
        progress.value = progress.value?.finish("catalog")
        delay(1550)
        progress.value = null
    }
    CompositionLocalProvider(LocalNotice provides notices, LocalProgress provides progress) {
        NoticeTimeout(notices)
        NoticeTimeout(toasts)
        NoticeOverlay(inHeader = true)
        PageHeader(R.string.debug_title) {
            IconTool(R.drawable.ic_cancel_01, tr(R.string.close_panel), onClick = close)
        }
        PageBody {
            Feed(bottom, spacing = 12.dp) {
                item("scope") { Caption(tr(R.string.debug_local)) }
                item("messages") {
                    MessageExamples(
                        show = { notice, lower ->
                            if (lower) { undo = null; toasts.value = notice } else notices.value = notice
                        },
                        remove = { notice -> toasts.value = null; ticket++; undo = notice },
                        progress = { indeterminate -> unknown = indeterminate; run++ })
                }
                item("glass") { GlassExamples(::done) }
                item("updates") { UpdateExamples(::done) }
                item("dialogs") { OverlayExamples(::done) }
                item("controls") { ControlExamples() }
            }
        }
        toasts.value?.let { item ->
            BottomMessage(item, item, bottom, { toasts.dismissNotice(item) })
        }
        undo?.let { item ->
            UndoOverlay(ticket, item.message, true, bottom, onDismiss = {
                if (undo === item) undo = null
            }) {
                if (undo === item) {
                    undo = null
                    notices.value = Notice(resources.getString(R.string.debug_undone), NoticeKind.Success)
                }
            }
        }
    }
}

@Composable
private fun MessageExamples(show: (Notice, Boolean) -> Unit, remove: (Notice) -> Unit, progress: (Boolean) -> Unit) {
    var lower by remember { mutableStateOf(false) }
    val removed = tr(R.string.debug_sample_delete)
    SectionPanel(R.drawable.ic_layers, tr(R.string.debug_alerts)) {
        Spacer(Modifier.height(10.dp))
        AdaptiveTabs(listOf(tr(R.string.debug_top), tr(R.string.debug_bottom)), if (lower) 1 else 0) {
            lower = it == 1
        }
        Column(Modifier.padding(vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Sample.entries.chunked(3).forEach { row ->
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    row.forEach { item ->
                        val text = tr(item.text)
                        LiteTool({ show(Notice(text, item.kind), lower) }, Modifier.weight(1f)) { Text(tr(item.label)) }
                    }
                }
            }
        }
        SettingDivider()
        SettingAction(tr(R.string.debug_show_undo), tr(R.string.debug_show)) {
            remove(Notice(removed, NoticeKind.Normal))
        }
        SettingDivider()
        Row(Modifier.fillMaxWidth().padding(vertical = 5.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            LiteTool({ progress(false) }, Modifier.weight(1f), tone = Tone.Accent) { Text(tr(R.string.debug_task)) }
            LiteTool({ progress(true) }, Modifier.weight(1f)) { Text(tr(R.string.debug_unknown)) }
        }
    }
}

@Composable
private fun GlassExamples(done: () -> Unit) {
    var sample by remember { mutableStateOf<GlassWarning?>(null) }
    SectionPanel(R.drawable.ic_shield, tr(R.string.debug_glass)) {
        val labels = listOf(R.string.debug_legacy, R.string.debug_blur, R.string.debug_ram, R.string.debug_pressure)
        GlassWarning.entries.forEachIndexed { index, warning ->
            if (index > 0) SettingDivider()
            SettingAction(tr(labels[index]), tr(R.string.debug_show)) { sample = warning }
        }
    }
    sample?.let { warning ->
        GlassWarningDialog(warning, { sample = null }) { sample = null; done() }
    }
}

private enum class DemoUpdate(val title: Int, val status: String) {
    Notes(R.string.upgrade_notes, "available"),
    Download(R.string.upgrade_fetching, "downloading"),
    Check(R.string.upgrade_busy, "verifying"),
    Install(R.string.upgrade_install, "ready"),
    Permission(R.string.upgrade_allow, "ready"),
    Failed(R.string.upgrade_error, "failed")
}

@Composable
private fun UpdateExamples(done: () -> Unit) {
    var sample by remember { mutableStateOf<DemoUpdate?>(null) }
    SectionPanel(R.drawable.ic_refresh, tr(R.string.debug_upgrade)) {
        DemoUpdate.entries.forEachIndexed { index, update ->
            if (index > 0) SettingDivider()
            SettingAction(tr(update.title), tr(R.string.debug_show)) { sample = update }
        }
    }
    val current = sample ?: return
    var percent by remember(current) { mutableIntStateOf(0) }
    LaunchedEffect(current) {
        if (current == DemoUpdate.Download) {
            for (i in 1..100) {
                percent = i
                delay(75)
            }
            sample = DemoUpdate.Check
        } else if (current == DemoUpdate.Check) {
            delay(2200)
            sample = DemoUpdate.Install
        }
    }
    val total = 25L * 1024 * 1024
    val update = ClientUpdate(current.status, "1.0.0-demo", total, total * percent / 100,
        speed = total * 1000 / 7500)
    UpdatePanel(update, current == DemoUpdate.Permission, false, secondary = { sample = null }, primary = {
        when (current) {
            DemoUpdate.Notes, DemoUpdate.Failed -> sample = DemoUpdate.Download
            DemoUpdate.Download -> sample = null
            else -> { sample = null; done() }
        }
    }) { tone, _ ->
        UpdateNoteList(listOf(tr(R.string.debug_local), tr(R.string.debug_note1), tr(R.string.debug_note2)), tone)
    }
}

@Composable
private fun OverlayExamples(done: () -> Unit) {
    var modal by remember { mutableIntStateOf(0) }
    val dismiss = { modal = 0 }
    val preview = tr(R.string.debug_show)
    val title = tr(R.string.debug_dialog)
    SectionPanel(R.drawable.ic_grid, tr(R.string.debug_overlays)) {
        SettingAction(title, preview) { modal = 1 }
        SettingDivider()
        SettingAction(tr(R.string.debug_sheet), preview) { modal = 2 }
        SettingDivider()
        SettingAction(tr(R.string.mobile_tile), preview) { modal = 3 }
        SettingDivider()
        SettingRow(tr(R.string.debug_menu)) {
            Box {
                IconTool(R.drawable.ic_more, tr(R.string.mobile_menu)) { modal = 4 }
                LiteActionMenu(modal == 4, dismiss) {
                    listOf(
                        ActionItem(R.drawable.ic_refresh, tr(R.string.debug_info)) { done() },
                        ActionItem(R.drawable.ic_delete_02, tr(R.string.remove), danger = true) { modal = 1 }
                    )
                }
            }
        }
    }
    when (modal) {
        1 -> LiteDialog(title, dismiss) {
            Text(tr(R.string.debug_sample_danger))
            ConfirmActions(tr(R.string.remove), dismiss, enabled = true, tone = Tone.Danger) { dismiss(); done() }
        }
        2 -> LiteSheet(tr(R.string.debug_sheet), dismiss) { ControlExamples() }
        3 -> TileGuide("ClashLite", dismiss)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ControlExamples() {
    var checked by remember { mutableStateOf(false) }
    var enabled by remember { mutableStateOf(true) }
    var value by remember { mutableStateOf("") }
    var query by remember { mutableStateOf("") }
    var choice by remember { mutableIntStateOf(0) }
    SectionPanel(R.drawable.ic_flash, tr(R.string.debug_components)) {
        Toggle(tr(R.string.debug_switch), enabled) { enabled = it }
        SettingDivider()
        SettingRow(tr(R.string.debug_checkbox), open = { checked = !checked }) {
            BatchCheck(checked, true) { checked = !checked }
        }
        SettingDivider()
        SettingSelect(tr(R.string.debug_type), Sample.entries.map { tr(it.label) }, choice, enabled) { choice = it }
        SettingDivider()
        Spacer(Modifier.height(10.dp))
        LiteField(query, tr(R.string.search), search = true) { query = it.take(128) }
        Spacer(Modifier.height(12.dp))
        LiteField(value, tr(R.string.debug_text)) { value = it.take(128) }
        FlowRow(Modifier.padding(vertical = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp)) {
            ValueTag(tr(R.string.debug_active), TagTone.Positive, showDot = true)
            ValueTag(tr(R.string.debug_pending), TagTone.Pending)
            ValueTag(tr(R.string.debug_idle), TagTone.Muted)
        }
        SettingDivider()
        Caption(tr(R.string.debug_latency))
        FlowRow(Modifier.padding(vertical = 10.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            listOf(36, 160, 350, 750, 0).forEach { DelayLabel(it) }
        }
    }
    Spacer(Modifier.height(12.dp))
    ClickablePanel({ checked = !checked }, highlighted = checked) {
        Text(tr(R.string.debug_card))
    }
}
