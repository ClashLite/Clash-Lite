package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import org.json.JSONObject

@Composable
internal fun ExtensionEditor(
    value: ExtensionEdit, enabled: Boolean, worker: Boolean, trial: JSONObject?,
    change: (ExtensionEdit) -> Unit, review: (ExtensionReview) -> Unit, cancel: () -> Unit, save: () -> Unit
) {
    LiteField(value.name, tr(R.string.name)) { if (enabled) change(value.copy(name = it)) }
    SettingSelect(tr(R.string.overlay_kind), ExtensionKind.entries.map { tr(it.label) }, value.kind.ordinal,
        enabled = enabled && value.allowKindChange) { change(value.switch(ExtensionKind.entries[it])) }
    LiteField(value.body, tr(if (value.kind == ExtensionKind.Script) R.string.enhance_code else R.string.enhance_body),
        minLines = 6, maxLines = 12) { if (enabled) change(value.copy(body = it)) }
    if (value.kind == ExtensionKind.Script) {
        val resources = LocalResources.current
        LiteTool({
            review(ExtensionReview(resources.getString(R.string.enhance_test),
                resources.getString(R.string.enhance_test_note), value.revision,
                ExtensionAction("dry_run", "source" to value.body, "reviewed" to true)))
        }, enabled = enabled && worker && value.body.isNotBlank()) { Text(tr(R.string.enhance_test)) }
        if (!worker) Caption(tr(R.string.enhance_worker), palette.error)
        trial?.let {
            Caption(tr(R.string.enhance_test_result, it.optLong("duration"), it.optInt("added"),
                it.optInt("removed"), it.optInt("changed")))
        }
    }
    Caption(tr(R.string.enhance_draft))
    DialogFooter {
        DialogAction(cancel, enabled = enabled, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
        DialogAction(save, enabled = enabled && value.valid) { Text(tr(R.string.save)) }
    }
}

@Composable
internal fun ExtensionRow(
    row: JSONObject, version: Long, index: Int, count: Int, open: Boolean, enabled: Boolean,
    toggle: () -> Unit, edit: () -> Unit, submit: (ExtensionAction) -> Unit, confirm: (ExtensionReview) -> Unit,
    inspect: (ExtensionInspection) -> Unit
) {
    val id = row.text("id")
    val trusted = row.optBoolean("trusted")
    val active = row.optBoolean("enabled") && trusted
    val kind = ExtensionKind.entries.firstOrNull { it.wire == row.text("kind") } ?: return
    val resources = LocalResources.current
    val name = row.text("name")
    SettingRow(name, tr(kind.label), open = toggle) {
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            ValueTag(tr(when {
                active -> R.string.active_profile
                trusted -> R.string.enhance_trusted
                else -> R.string.enhance_pending
            }), if (active) TagTone.Positive else if (trusted) TagTone.Muted else TagTone.Pending)
            IconTool(if (open) R.drawable.ic_arrow_up_01 else R.drawable.ic_arrow_down_01,
                tr(R.string.mobile_menu), compact = true, onClick = toggle)
        }
    }
    if (!open) return
    LiteAction(edit, Modifier.fillMaxWidth(), enabled = enabled, tone = Tone.Secondary) { Text(tr(R.string.enhance_review)) }
    if (trusted) Toggle(tr(R.string.enhance_enable), active, enabled = enabled) {
        submit(ExtensionAction("enable", "id" to id, "enabled" to it))
    }
    val trustLabel = tr(if (trusted) R.string.enhance_untrust else R.string.enhance_trust)
    LiteTool({
        confirm(ExtensionReview(trustLabel, name + "\n" + resources.getString(R.string.enhance_security),
            version, ExtensionAction("trust", "id" to id, "trusted" to !trusted, "confirmed" to true)))
    }, Modifier.fillMaxWidth(), enabled = enabled, tone = if (trusted) Tone.Plain else Tone.Accent) { Text(trustLabel) }
    if (count > 1) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        LiteTool({ submit(ExtensionAction("move", "id" to id, "up" to true)) },
            Modifier.weight(1f), enabled = enabled && index > 0) { Text(tr(R.string.overlay_up)) }
        LiteTool({ submit(ExtensionAction("move", "id" to id, "up" to false)) },
            Modifier.weight(1f), enabled = enabled && index + 1 < count) { Text(tr(R.string.overlay_down)) }
    }
    val history = row.optInt("history_count")
    if (history > 0) {
        var pos by remember(version) { mutableIntStateOf(0) }
        SettingSelect(tr(R.string.history), List(history) { tr(R.string.enhance_previous, it + 1) },
            pos, enabled = enabled) { pos = it }
        LiteTool({ inspect(ExtensionInspection.History(id, pos)) }, enabled = enabled) {
            Text(tr(R.string.enhance_history_show))
        }
    }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        LiteTool({ submit(ExtensionAction("duplicate", "id" to id)) }, enabled = enabled, tone = Tone.Plain) {
            Text(tr(R.string.overlay_copy))
        }
        LiteTool({
            confirm(ExtensionReview(resources.getString(R.string.remove), resources.getString(R.string.overlay_delete, name), version,
                ExtensionAction("delete", "id" to id, "confirmed" to true)))
        }, enabled = enabled, tone = Tone.Danger) { Text(tr(R.string.remove)) }
    }
}

@Composable
internal fun ExtensionPreview(
    data: JSONObject, running: Boolean, enabled: Boolean,
    submit: (ExtensionAction) -> Unit, confirm: (ExtensionReview) -> Unit,
    inspect: (ExtensionInspection) -> Unit
) {
    val resources = LocalResources.current
    val title = data.text("target_name")
    if (title.isBlank()) {
        Caption(tr(R.string.enhance_no_source))
        return
    }
    val version = data.getLong("revision")
    val result = data.optJSONObject("preview")
    val digest = data.text("approved")
    val job = result?.optLong("job_id") ?: 0
    SettingRow(tr(if (running) R.string.enhance_wait else R.string.enhance_preview), title) {
        if (running) LiteTool({ submit(ExtensionAction("cancel", "job" to job)) },
            enabled = enabled && result?.text("status") == "running") { Text(tr(R.string.cancel)) }
        else LiteTool({ submit(ExtensionAction("preview")) }, enabled = enabled) { Text(tr(R.string.enhance_preview)) }
    }
    if (result?.text("status") == "ready") {
        val counts = tr(R.string.enhance_diff, result.optInt("steps"), result.optInt("added"),
            result.optInt("removed"), result.optInt("changed"))
        Caption(counts)
        LiteTool({ inspect(ExtensionInspection.Changes(job)) }, enabled = enabled) {
            Text(tr(R.string.enhance_changes_show))
        }
        LiteAction({
            confirm(ExtensionReview(resources.getString(R.string.enhance_approve),
                title + "\n" + counts + "\n" + resources.getString(R.string.enhance_apply_note), version,
                ExtensionAction("confirm", "job" to job, "digest" to result.text("tree_digest"), "confirmed" to true)))
        }, Modifier.fillMaxWidth(), enabled = enabled) { Text(tr(R.string.enhance_approve)) }
    } else if (result == null && digest.isNotBlank()) {
        LiteAction({
            confirm(ExtensionReview(resources.getString(R.string.enhance_publish),
                title + "\n" + resources.getString(R.string.enhance_publish_note), version,
                ExtensionAction("activate", "digest" to digest, "confirmed" to true)))
        }, Modifier.fillMaxWidth(), enabled = enabled) { Text(tr(R.string.enhance_publish)) }
    }
}
