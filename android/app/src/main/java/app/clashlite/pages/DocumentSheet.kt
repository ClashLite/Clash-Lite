package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.ServiceClient
import app.clashlite.ui.*
import kotlinx.coroutines.launch

@Composable
internal fun DocumentSheet(client: ServiceClient, id: String, title: String,
                           kind: DocumentKind = DocumentKind.Local, close: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val copyName = tr(R.string.mobile_copy_title, title)
    val preview = kind != DocumentKind.Local
    val editor = remember(id, client, kind) { DocumentEditor(client, id, context::getString, copyName, kind) }
    DisposableEffect(editor) { onDispose(editor::release) }
    LaunchedEffect(editor, client.generation, client.ready, if (preview) client.state.results else null) {
        if (client.ready) editor.open()
    }
    fun launch(job: suspend DocumentEditor.() -> Unit) {
        if (!editor.available) return
        editor.pending = true
        scope.launch {
            try { job(editor) } finally { editor.pending = false }
        }
    }
    fun back() {
        if (editor.pending) return
        when {
            editor.pane != DocumentPane.Edit -> editor.pane = DocumentPane.Edit
            editor.dirty -> editor.pane = DocumentPane.Discard
            else -> close()
        }
    }
    val enabled = editor.available && editor.valid
    val save = enabled && !client.state.busy
    val label = when (editor.pane) {
        DocumentPane.Check -> R.string.config_check
        DocumentPane.Changes -> R.string.document_compare
        DocumentPane.Copy -> R.string.mobile_copy_profile
        else -> when (kind) {
            DocumentKind.Local -> R.string.document_title
            DocumentKind.Effective -> R.string.document_effective
            is DocumentKind.History -> R.string.document_history
        }
    }
    LiteDialog(tr(label), ::back, secure = true) {
        if (editor.pending || editor.opening) LinearProgressIndicator(Modifier.fillMaxWidth())
        if (editor.opening) return@LiteDialog
        when (editor.pane) {
            DocumentPane.Reload, DocumentPane.Discard -> {
                val reload = editor.pane == DocumentPane.Reload
                Text(tr(if (reload) R.string.document_confirm_reload else R.string.document_confirm_close))
                DialogFooter {
                    LiteTool(::back, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                    LiteAction({
                        if (reload) launch { open(reset = true) } else close()
                    }, enabled = !editor.pending, tone = Tone.Danger) {
                        Text(tr(if (reload) R.string.document_reload else R.string.document_discard))
                    }
                }
            }
            DocumentPane.Copy -> {
                LiteField(editor.copyName, tr(R.string.name)) { editor.copyName = it }
                Caption(tr(R.string.mobile_copy_note))
                DialogFooter {
                    LiteTool(::back, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                    LiteAction({ launch { save(true, close) } }, enabled = save && editor.copyName.isNotBlank()) {
                        Text(tr(R.string.save))
                    }
                }
            }
            DocumentPane.Check -> ConfigCheck(client, id, editor.checkToken, ::back)
            DocumentPane.Changes -> {
                if (editor.lines.isEmpty()) Caption(tr(R.string.document_no_change))
                editor.lines.forEach { Text(it, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace) }
                if (editor.count > editor.lines.size) LiteTool({ launch { compare(true) } },
                    Modifier.fillMaxWidth(), enabled) { Text(tr(R.string.mobile_load_more)) }
                DialogFooter { LiteAction(::back) { Text(tr(R.string.done)) } }
            }
            DocumentPane.Edit -> {
                if (editor.pages == 0) {
                    Caption(tr(when {
                        preview -> R.string.document_preview_error
                        editor.detached -> R.string.document_session
                        else -> R.string.document_no_reply
                    }), palette.error)
                    LiteTool({
                        if (editor.dirty) editor.pane = DocumentPane.Reload else launch { open(reset = true) }
                    }, Modifier.fillMaxWidth(), editor.available && !client.state.busy) { Text(tr(R.string.document_reload)) }
                    return@LiteDialog
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(title, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, maxLines = 1,
                        overflow = TextOverflow.Ellipsis)
                    if (!preview) IconTool(R.drawable.ic_shield, tr(R.string.config_check), enabled = save, compact = true) {
                        launch { checkDraft() }
                    }
                    IconTool(R.drawable.ic_refresh, tr(R.string.document_reload),
                        enabled = editor.available && !client.state.busy, compact = true) {
                        if (editor.dirty) editor.pane = DocumentPane.Reload else launch { open(reset = true) }
                    }
                    IconTool(R.drawable.ic_search_01, tr(R.string.search), enabled = editor.available, compact = true) {
                        editor.searching = !editor.searching
                    }
                }
                if (editor.searching) LiteField(editor.query, tr(R.string.search), search = true, trailing = {
                    IconTool(R.drawable.ic_arrow_right_01, tr(R.string.document_next),
                        enabled = enabled && editor.query.isNotEmpty() && documentFits(editor.query, 512), compact = true) {
                        launch { find() }
                    }
                }) { editor.query = it }
                LiteCodeField(editor.input, tr(if (preview) R.string.document_redacted else R.string.document_code),
                    preview || !editor.available) { editor.input = it }
                if (!editor.valid) Caption(tr(R.string.document_too_large, editor.limit), palette.error)
                if (editor.pages > 1) Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween) {
                    LiteTool({ launch { move(index - 1) } }, enabled = enabled && editor.index > 0, tone = Tone.Plain) {
                        Text(tr(R.string.mobile_prev_page))
                    }
                    Caption("${editor.index + 1} / ${editor.pages}")
                    LiteTool({ launch { move(index + 1) } }, enabled = enabled && editor.index + 1 < editor.pages,
                        tone = Tone.Plain) { Text(tr(R.string.mobile_next_page)) }
                }
                if (preview) {
                    DialogFooter { LiteAction(::back, enabled = editor.available) { Text(tr(R.string.done)) } }
                    return@LiteDialog
                }
                if (editor.conflict) Caption(tr(R.string.document_changed), palette.error)
                if (editor.dirty || editor.conflict) LiteTool({ launch { compare() } }, Modifier.fillMaxWidth(),
                    enabled) { Text(tr(R.string.document_compare)) }
                DialogFooter {
                    LiteTool({ editor.pane = DocumentPane.Copy }, enabled = save, tone = Tone.Secondary) {
                        Text(tr(R.string.document_save_copy))
                    }
                    LiteAction({ launch { save(false, close) } },
                        enabled = save && editor.dirty && !editor.conflict) { Text(tr(R.string.save)) }
                }
            }
        }
    }
}
