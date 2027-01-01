package app.clashlite.pages

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.first
import org.json.JSONObject
import java.text.DateFormat
import java.util.Date

@Composable
internal fun rememberMigration(client: ServiceClient): () -> Unit {
    val context = LocalContext.current
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    var show by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var result by remember { mutableStateOf<TransferReview?>(null) }
    var selection by remember { mutableStateOf(TransferSelection()) }
    var confirm by remember { mutableStateOf("") }
    var document by remember { mutableStateOf<Uri?>(null) }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) {
        if (it == null) client.say(resources.getString(R.string.mobile_cancel_pick))
        else document = it
        show = true
    }
    fun run(command: JSONObject? = null, uri: Uri? = null) {
        if (busy) return
        val previous = result
        val action = command?.getString("action")
        confirm = ""
        busy = true
        scope.launch {
            try {
                val ready = withTimeoutOrNull(8_000) { snapshotFlow { client.ready }.first { it } }
                if (ready != true) {
                    result = null
                    client.problem(resources.getString(R.string.mobile_service_failed))
                    return@launch
                }
                val updated = withTimeout(90_000) {
                    when {
                        uri != null -> client.previewMigration(context, uri)?.let { client.transferReview(it) }
                        command != null && previous != null -> client.transfer(previous, command)
                        else -> client.transferReview()
                    }
                }
                result = updated
                if (updated == null) return@launch
                if (action != "preview") selection = TransferSelection(updated.valid)
                when {
                    updated.issue.isNotEmpty() && (uri != null || action != null || updated.status.optBoolean("busy")) ->
                        client.problem(updated.issue)
                    action == "preview" && updated.plan != null -> confirm = "apply"
                    action == "apply" && (updated.undo?.optLong("id") != previous?.plan?.optLong("token") || updated.loaded) ->
                        client.problem(resources.getString(R.string.migration_issue))
                    action in listOf("undo", "discard") && updated.undo != null ->
                        client.problem(resources.getString(R.string.migration_stale))
                    action == "preview" -> client.problem(resources.getString(R.string.migration_stale))
                    action != null && updated.notice.isNotEmpty() -> client.success(updated.notice)
                }
            } catch (e: CancellationException) {
                if (e !is TimeoutCancellationException) throw e
                result = null
                client.problem(resources.getString(R.string.mobile_timeout))
            } catch (_: TransferStale) {
                result = null
                client.problem(resources.getString(R.string.migration_stale))
            } catch (_: Exception) {
                result = null
                client.problem(resources.getString(R.string.migration_issue))
            } finally {
                busy = false
            }
        }
    }
    LaunchedEffect(document) {
        document?.let { run(uri = it) }
        document = null
    }
    fun close() {
        show = false
        confirm = ""
        val shown = result
        if (!busy && shown?.loaded == true && client.ready) {
            client.send("migration", "command" to JSONObject().put("action","clear").put("revision",shown.revision))
        }
        if (!busy) result = null
    }
    val state = client.state
    val review = result
    val enabled = client.ready && !state.busy && !state.portLocked && !busy && review?.status?.optBoolean("busy") != true
    if (show && confirm.isEmpty()) LiteSheet(tr(R.string.migration_title), ::close, secure = true) {
        Column(Modifier.fillMaxWidth().padding(top = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            if (busy) {
                Caption(tr(R.string.migration_pending))
                LinearProgressIndicator(Modifier.fillMaxWidth())
                return@Column
            }
            if (review == null || review.status.optBoolean("busy")) {
                LiteAction({ run() }, Modifier.fillMaxWidth(), enabled = client.ready) { Text(tr(R.string.migration_reload)) }
                return@Column
            }
            if (state.portLocked) Caption(tr(R.string.archive_running), palette.error)
            if (review.loaded) {
                MigrationChoices(review, selection, enabled, state.id.isEmpty()) { selection = it }
                LiteAction({ run(selection.command()) }, Modifier.fillMaxWidth(), enabled = enabled && selection.selected.isNotEmpty()) {
                    Text(tr(R.string.migration_preview))
                }
                LiteTool({ run(JSONObject().put("action", "clear")) }, Modifier.fillMaxWidth(), enabled = client.ready) {
                    Text(tr(R.string.migration_clear))
                }
            } else {
                Caption(tr(R.string.migration_hint))
                LiteAction({
                    show = false
                    runCatching { pick.launch(arrayOf("*/*")) }.onFailure {
                        show = true
                        client.problem(resources.getString(R.string.mobile_bad_document))
                    }
                }, Modifier.fillMaxWidth(), enabled = enabled) { Text(tr(R.string.migration_choose)) }
            }
            review.undo?.let { undo ->
                SettingDivider()
                val created = undo.optLong("created")
                if (created in 1..253402300799L) Caption(DateFormat.getDateTimeInstance(
                    DateFormat.SHORT, DateFormat.SHORT).format(Date(created * 1000)))
                if (undo.optBoolean("interrupted")) Caption(tr(R.string.migration_recovery), palette.error)
                LiteTool({ confirm = "undo" }, Modifier.fillMaxWidth(), enabled = enabled) { Text(tr(R.string.migration_undo)) }
                LiteTool({ confirm = "discard" }, Modifier.fillMaxWidth(), enabled = enabled, tone = Tone.Plain) {
                    Text(tr(R.string.migration_forget))
                }
            }
        }
    }
    if (show && confirm.isNotEmpty() && review != null) {
        MigrationConfirm(review, confirm, enabled, { confirm = "" }) { run(review.confirm(confirm)) }
    }
    return {
        show = true
        if (!busy) run()
    }
}

@Composable
private fun MigrationChoices(review: TransferReview, value: TransferSelection, enabled: Boolean,
                             mayActivate: Boolean, change: (TransferSelection) -> Unit) {
    var page by remember(review.profiles) { mutableStateOf(ResultWindow()) }
    val selected = review.profiles.filter { it.index in value.selected }
    val visible = review.profiles.drop(page.offset).take(12)
    Caption(tr(R.string.migration_count, selected.size, review.profiles.size))
    if (selected.any { it.remote }) Caption(tr(R.string.migration_warning), palette.error)
    Toggle(tr(R.string.migration_all), review.valid.isNotEmpty() && value.selected == review.valid,
        enabled = enabled && review.valid.isNotEmpty()) {
        change(value.select(if (it) review.valid else emptySet()))
    }
    SettingDivider()
    visible.forEach { row ->
        val detail = listOfNotNull(
            if (!row.valid) tr(R.string.migration_invalid) else null,
            if (row.valid && row.remote) tr(R.string.migration_link) else null,
            if (row.valid && row.active) tr(R.string.migration_active) else null
        )
        Toggle(row.name, row.index in value.selected, detail.joinToString(" · "),
            enabled = enabled && row.valid) { change(value.toggle(row, it)) }
    }
    if (review.profiles.size > visible.size) Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        LiteTool({ page = page.previous() }, enabled = page.offset > 0) { Text(tr(R.string.mobile_prev_page)) }
        LiteTool({ page = page.next(visible.size, review.profiles.size) },
            enabled = page.offset + visible.size < review.profiles.size) { Text(tr(R.string.mobile_next_page)) }
    }
    if (review.profiles.isNotEmpty()) SettingDivider()
    if (mayActivate && selected.size > 1) {
        ChoiceMenu(tr(R.string.migration_initial), listOf(tr(R.string.migration_first)) + selected.map { it.name },
            selected.indexOfFirst { it.index == value.active } + 1, true) {
            change(value.copy(active = selected.getOrNull(it - 1)?.index))
        }
    }
    if (review.status.optBoolean("has_prefs")) Toggle(tr(R.string.migration_settings), value.prefs, enabled = enabled) {
        change(value.copy(prefs = it))
    }
    if (review.status.optBoolean("has_dns")) Toggle(tr(R.string.migration_dns), value.dns, enabled = enabled) {
        change(value.copy(dns = it))
    }
}

@Composable
private fun MigrationConfirm(review: TransferReview, action: String, enabled: Boolean,
                             cancel: () -> Unit, submit: () -> Unit) {
    val title = tr(when (action) {
        "undo" -> R.string.migration_undo
        "discard" -> R.string.migration_forget
        else -> R.string.migration_changes
    })
    val plan = review.plan
    val blocked = action == "apply" && (plan == null || plan.optInt("duplicate_names") > 0)
    LiteDialog(title, cancel, secure = true) {
        when (action) {
            "undo" -> if (review.undo?.optBoolean("interrupted") == true) {
                Caption(tr(R.string.migration_recovery), palette.error)
            } else Caption(tr(R.string.migration_undo_detail))
            "discard" -> Caption(tr(R.string.migration_forget_detail))
            else -> if (plan != null) {
                Caption(tr(R.string.migration_status, plan.getInt("profiles"), plan.getInt("links"), plan.getInt("skipped_invalid")))
                if (plan.getInt("links") > 0) Caption(tr(R.string.migration_warning), palette.error)
                if (plan.optInt("preferences") > 0) SettingRow(tr(R.string.migration_preference_count)) {
                    StatusTag(plan.getInt("preferences").toString())
                }
                if (plan.optBoolean("dns_changed")) Caption(tr(R.string.migration_dns_changed))
                if (plan.optBoolean("active_conflict")) Caption(tr(R.string.migration_active_conflict))
                if (plan.optInt("same_name") > 0) Caption(tr(R.string.migration_existing, plan.getInt("same_name")))
                if (blocked) Caption(tr(R.string.migration_duplicate), palette.error)
                else {
                    Caption(tr(R.string.migration_safety))
                    if (review.undo != null) Caption(tr(R.string.migration_prior), palette.error)
                }
            }
        }
        DialogFooter {
            DialogAction(cancel, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            DialogAction(submit, enabled = enabled && !blocked) { Text(title) }
        }
    }
}
