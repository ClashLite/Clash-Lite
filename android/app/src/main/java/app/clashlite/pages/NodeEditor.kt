package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import androidx.compose.ui.platform.LocalContext
import org.json.JSONObject

@Composable
internal fun NodeEditor(client: ServiceClient, source: DraftSource? = null, close: () -> Unit) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val currentClose by rememberUpdatedState(close)
    val editor = remember(client, client.generation, client.ready, source?.id) {
        DraftWorkspace(client, scope, context, source) { currentClose() }
    }
    LaunchedEffect(editor) { editor.start() }
    DisposableEffect(editor) { onDispose { editor.release() } }
    key(editor) {
        editor.LoadPage()
        EditorSurface(editor, close)
    }
}

@Composable
private fun EditorSurface(editor: DraftWorkspace, close: () -> Unit) {
    LiteSheet(tr(R.string.editor_title), close, leading = {
        IconTool(R.drawable.ic_refresh, tr(R.string.refresh), enabled = !editor.locked,
            compact = true, loading = editor.busy || editor.loading, onClick = editor::retry)
    }, secure = true) {
        val ticket = editor.undoRevision
        if (ticket > 0 && editor.meta?.optLong("revision") == ticket) {
            UndoOverlay(ticket, tr(R.string.mobile_removed, editor.meta?.text("undo").orEmpty()),
                !editor.locked, bottom = 12.dp, onDismiss = editor::closeUndo) {
                if (ticket == editor.undoRevision && editor.meta?.optLong("revision") == ticket && !editor.locked) {
                    editor.submit("undo")
                }
            }
        }
        Column(Modifier.fillMaxWidth().padding(top = 10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            val meta = editor.meta
            if (meta != null) {
                if (editor.active.isNotEmpty()) {
                    SettingAction(meta.text("name"), tr(R.string.editor_apply),
                        tr(R.string.editor_counts, meta.optInt("node_count"), meta.optInt("group_count"),
                            meta.optInt("rule_count")), enabled = !editor.locked && meta.optBoolean("publishable")) {
                        editor.show(DraftForm.Activate)
                    }
                    ScrollableSegments(DraftPage.entries.map { tr(it.title) }, editor.page.ordinal,
                        enabled = !editor.locked, fitLabels = true) { editor.navigate(DraftPage.entries[it]) }
                }
                EditorToolbar(editor)
                if (editor.page != DraftPage.Copies || meta.optInt("count") > 1 || editor.query.isNotEmpty()) {
                    Entry(editor.query, R.string.search, update = editor::search)
                }
                val page = editor.rows
                if (page != null) {
                    val rows = page.array("rows").objects()
                    val total = page.optInt("count")
                    if (rows.isEmpty()) Caption(tr(if (editor.active.isEmpty()) R.string.editor_start else R.string.editor_empty))
                    rows.forEach { row ->
                        key(editor.page, row.text("id"), row.text("name"), row.optInt("index", -1)) {
                            DraftRow(editor, row)
                        }
                    }
                    ResultPaging(editor.window, rows.size, total, editor::move)
                }
            }
            if (!editor.busy && !editor.loading && editor.rows == null) Caption(tr(R.string.editor_reload))
        }
    }
    editor.dialog?.let { dialog ->
        key(dialog) {
            when (dialog.form) {
                DraftForm.Create -> DraftCopy(editor, dialog.row)
                DraftForm.NodeActions -> DraftNodeActions(editor, dialog.row)
                DraftForm.Node -> EditDraftNode(editor, dialog.row)
                DraftForm.GroupActions -> DraftGroupActions(editor, dialog.row)
                DraftForm.Group -> EditDraftGroup(editor, dialog.row)
                DraftForm.Rule -> EditDraftRule(editor, dialog.row)
                DraftForm.Bulk -> DraftBulk(editor)
                DraftForm.Delete -> DraftDelete(editor, dialog.row)
                DraftForm.Probe -> DraftProbe(editor, dialog.row)
                DraftForm.Members -> DraftMembers(editor, dialog.row)
                DraftForm.Activate -> DraftActivate(editor)
            }
        }
    }
    editor.preview?.let { DraftReview(editor, it) }
}

@Composable
private fun EditorToolbar(editor: DraftWorkspace) {
    val batch = editor.rows?.optJSONObject("batch")
    val enabled = !editor.locked
    val form = when (editor.page) {
        DraftPage.Copies -> DraftForm.Create
        DraftPage.Nodes -> DraftForm.Node
        DraftPage.Groups -> DraftForm.Group
        DraftPage.Rules -> DraftForm.Rule
    }
    val label = if (editor.page == DraftPage.Copies) R.string.editor_blank else R.string.add
    val actions = mutableListOf(ButtonAction(tr(label), R.drawable.ic_plus_sign, enabled, Tone.Accent) {
        editor.show(form)
    })
    if (editor.page == DraftPage.Nodes) {
        val bulk = if (editor.selected.isEmpty()) tr(R.string.editor_bulk) else
            tr(R.string.editor_checked, editor.selected.size)
        actions += ButtonAction(bulk, R.drawable.ic_filter, enabled) { editor.show(DraftForm.Bulk) }
        actions += ButtonAction(tr(if (editor.running) R.string.editor_cancel_probe else R.string.editor_probe),
            R.drawable.ic_flash, enabled) {
            if (editor.running && batch != null) editor.submit("stop_probe", "batch" to batch.text("id"))
            else editor.show(DraftForm.Probe)
        }
    }
    ActionGrid(actions)
    if (editor.running && batch != null) {
        Caption(tr(R.string.editor_progress, batch.optInt("done"), batch.optInt("total")))
    }
}

@Composable
private fun DraftRow(editor: DraftWorkspace, row: JSONObject) {
    val name = row.text("name")
    val id = row.text("id")
    val enabled = !editor.locked
    when (editor.page) {
        DraftPage.Copies -> SettingAction(name, tr(if (id == editor.active) R.string.edit else R.string.editor_select),
            tr(R.string.editor_copy_counts, row.optInt("nodes"), row.optInt("groups")), enabled = enabled) {
            if (id == editor.active) editor.navigate(DraftPage.Nodes)
            else editor.submit("select", "target" to id)
        }
        DraftPage.Groups -> {
            val editable = row.optBoolean("editable")
            val detail = if (editable) listOf(row.text("kind"), row.text("selected")).filter(String::isNotEmpty)
                .joinToString(" · ") else tr(R.string.editor_original)
            SettingAction(name, tr(if (editable) R.string.edit else R.string.editor_readonly),
                detail, enabled = enabled && editable) { editor.show(DraftForm.GroupActions, row) }
        }
        DraftPage.Nodes -> {
            val selected = id in editor.selected
            val state = when {
                row.optBoolean("deleted") -> tr(R.string.editor_deleted)
                !row.optBoolean("present") -> tr(R.string.editor_absent)
                row.optBoolean("disabled") -> tr(R.string.editor_disabled)
                row.optBoolean("modified") -> tr(R.string.editor_modified)
                else -> ""
            }
            val delay = when {
                !row.isNull("delay") -> row.optInt("delay", -1)
                row.text("probe").isNotBlank() -> 0
                else -> -1
            }
            val detail = listOf(row.text("kind"), row.text("region"), state)
                .filter(String::isNotBlank).joinToString(" · ")
            SettingRow(name, detail, open = if (enabled) ({ editor.show(DraftForm.NodeActions, row) }) else null,
                detailLines = 2, detailEnd = if (delay >= 0) ({ DelayLabel(delay) }) else null) {
                Row {
                    LiteTool({
                        if (selected) editor.selected.remove(id) else editor.selected.add(id)
                    }, enabled = enabled, tone = if (selected) Tone.Primary else Tone.Secondary) {
                        Text(tr(if (selected) R.string.editor_marked else R.string.editor_mark))
                    }
                    IconTool(R.drawable.ic_pencil, tr(R.string.node_actions), enabled = enabled, compact = true) {
                        editor.show(DraftForm.NodeActions, row)
                    }
                }
            }
        }
        DraftPage.Rules -> {
            val index = row.optInt("index")
            val end = (editor.meta?.optInt("rule_count") ?: 0) - 1
            SettingRow((index + 1).toString() + " · " + row.text("kind"),
                listOf(row.text("value"), row.text("target")).filter(String::isNotEmpty).joinToString(" → "), icon = R.drawable.ic_pencil,
                open = if (enabled) ({ editor.show(DraftForm.Rule, row) }) else null) {
                Row {
                    IconTool(R.drawable.ic_arrow_up_01, tr(R.string.editor_up), enabled && index > 0, compact = true) {
                        editor.plan("rule_move", "index" to index, "up" to true)
                    }
                    IconTool(R.drawable.ic_arrow_down_01, tr(R.string.editor_down), enabled && index < end, compact = true) {
                        editor.plan("rule_move", "index" to index, "up" to false)
                    }
                }
            }
        }
    }
}

@Composable
private fun DraftCopy(editor: DraftWorkspace, source: JSONObject) {
    val origin = source.text("source").ifEmpty { null }
    val fallback = tr(R.string.editor_new_name)
    var name by remember { mutableStateOf(source.text("name").ifBlank { fallback }.take(64)) }
    LiteDialog(tr(if (origin == null) R.string.editor_blank else R.string.editor_from_profile),
        editor::dismiss, secure = true) {
        LiteField(name, tr(R.string.name)) { if (it.length <= 64) name = it }
        Caption(tr(R.string.editor_isolated))
        DraftFooter(editor, name.isNotBlank(), R.string.add) {
            editor.submit("import", "source" to origin, "name" to name.trim())
        }
    }
}

@Composable
internal fun DraftFooter(editor: DraftWorkspace, valid: Boolean, label: Int = R.string.editor_preview,
                         submit: () -> Unit) {
    DialogFooter {
        DialogAction(editor::dismiss, tone = Tone.Plain, enabled = !editor.busy) { Text(tr(R.string.cancel)) }
        DialogAction(submit, enabled = valid && !editor.locked) { Text(tr(label)) }
    }
}

@Composable
private fun DraftReview(editor: DraftWorkspace, change: JSONObject) {
    val dismiss = { editor.review(false) }
    LiteDialog(tr(R.string.editor_preview), dismiss, secure = true) {
        val operation = when (change.text("intent")) {
            "local_add" -> R.string.editor_add_node
            "local_edit" -> R.string.editor_edit_node
            "local_duplicate", "group_duplicate" -> R.string.editor_duplicate
            "group_delete", "node_delete" -> R.string.remove
            "group_save" -> R.string.editor_group_title
            "rules_save" -> R.string.editor_rule_title
            "bulk_apply" -> R.string.editor_bulk
            else -> R.string.editor_edit_node
        }
        Text(tr(R.string.editor_commit, editor.meta?.text("name").orEmpty()))
        SettingRow(tr(R.string.editor_operation)) { ValueTag(tr(operation)) }
        for ((key, label) in listOf("matched" to R.string.editor_matched, "changed" to R.string.editor_changed,
            "affected_groups" to R.string.editor_ref_groups, "affected_rules" to R.string.editor_ref_rules,
            "references_rewritten" to R.string.editor_rewritten, "warnings" to R.string.editor_warnings)) {
            if (change.optInt(key) > 0) SettingRow(tr(label)) { ValueTag(change.optInt(key).toString()) }
        }
        Caption(tr(R.string.editor_isolated))
        DialogFooter {
            DialogAction(dismiss, enabled = !editor.busy, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            DialogAction({ editor.review(true) }, enabled = !editor.locked) { Text(tr(R.string.save)) }
        }
    }
}

@Composable
private fun DraftActivate(editor: DraftWorkspace) {
    LiteDialog(tr(R.string.editor_apply), editor::dismiss, secure = true) {
        Text(tr(R.string.editor_apply_detail, editor.meta?.text("name").orEmpty()))
        DraftFooter(editor, true, R.string.editor_apply) {
            editor.submit("activate", "confirmed" to true)
        }
    }
}
