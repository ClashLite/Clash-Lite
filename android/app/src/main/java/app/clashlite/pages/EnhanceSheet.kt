package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.*
import org.json.JSONObject

@Composable
internal fun EnhanceSheet(client: ServiceClient, profile: String?, title: String, close: () -> Unit) {
    val scope = rememberCoroutineScope()
    val resources = LocalResources.current
    val state = client.state
    var data by remember { mutableStateOf<JSONObject?>(null) }
    var busy by remember { mutableStateOf(false) }
    var selection by remember { mutableStateOf<String?>(null) }
    var original by remember { mutableStateOf<ExtensionEdit?>(null) }
    var editor by remember { mutableStateOf<ExtensionEdit?>(null) }
    var trial by remember { mutableStateOf<JSONObject?>(null) }
    var inspection by remember { mutableStateOf<ExtensionInspection?>(null) }
    var review by remember { mutableStateOf<ExtensionReview?>(null) }
    var discard by remember { mutableStateOf(false) }
    var refresh by remember { mutableIntStateOf(0) }
    val version = data?.optLong("revision") ?: -1L
    val preview = data?.optJSONObject("preview")
    val running = preview?.text("status") in setOf("running", "cancelling")
    val locked = busy || state.busy || !client.ready || running
    val error = tr(R.string.enhance_error)
    fun begin(value: ExtensionEdit?) { original = value; editor = value; discard = false; trial = null }
    fun dismiss() {
        when {
            busy -> client.say(resources.getString(R.string.enhance_pending_job))
            editor != original -> discard = true
            editor != null -> begin(null)
            else -> close()
        }
    }
    LaunchedEffect(client.ready, state.id, state.results, busy, refresh) {
        if (!client.ready || busy) return@LaunchedEffect
        do {
            val view = client.extensions(profile) ?: break
            data = view
            val job = view.optJSONObject("preview")
            if (job?.text("status") !in setOf("running", "cancelling")) {
                if (job?.text("status") == "failed") client.problem(job.text("message").ifBlank { error })
                break
            }
            delay(400)
        } while (true)
    }

    fun read(row: JSONObject) {
        if (locked) return
        busy = true
        val expected = version
        scope.launch {
            try {
                val result = client.extension(profile, expected, ExtensionAction("read", "id" to row.text("id"))) ?: return@launch
                val kind = ExtensionKind.entries.firstOrNull { it.wire == row.text("kind") } ?: return@launch
                begin(ExtensionEdit(row.text("id"), row.text("name"), kind, result.text("body"), expected))
            } finally { busy = false }
        }
    }
    fun submit(task: ExtensionAction, expected: Long = version) {
        if (busy || !client.ready) return
        busy = true
        if (task.action == "dry_run") trial = null
        val previous = client.state.results
        scope.launch {
            try {
                val answer = client.extension(profile, expected, task) ?: return@launch
                // Publication finishes on the catalog actor. Its result is already reported by ServiceClient.
                if (answer.optBoolean("publishing")) {
                    val done = withTimeoutOrNull(60_000) {
                        while (previous == client.state.results || client.state.busy) delay(250)
                        client.state.lastOk
                    }
                    if (done == true) close()
                    if (done == null) client.problem(resources.getString(R.string.mobile_timeout))
                    return@launch
                }
                val request = answer.text("request")
                val response = withTimeoutOrNull(20_000) {
                    while (true) {
                        val view = client.extensions(profile) ?: return@withTimeoutOrNull false
                        val event = view.optJSONObject("event")
                        if (event?.text("request") == request) {
                            data = view
                            if (!event.optBoolean("ok")) client.problem(event.text("message").ifBlank { error })
                            else {
                                if (task.action == "dry_run") trial = event.optJSONObject("trial")
                                if (task.action == "save") begin(null)
                                if (task.action == "delete") selection = null
                                if (task.action != "preview" && task.action != "cancel") {
                                    client.success(resources.getString(when (task.action) {
                                        "dry_run" -> R.string.enhance_test_ok
                                        "recover" -> R.string.enhance_recovered
                                        "save" -> R.string.enhance_saved
                                        "confirm" -> R.string.enhance_ready
                                        else -> R.string.enhance_updated
                                    }))
                                }
                            }
                            return@withTimeoutOrNull true
                        }
                        if (task.action == "preview" && previous != client.state.results && !client.state.lastOk)
                            return@withTimeoutOrNull false
                        delay(180)
                    }
                }
                if (response == null) client.problem(resources.getString(R.string.mobile_timeout))
            } finally { busy = false }
        }
    }
    LiteSheet(title, ::dismiss, secure = true) {
        Column(Modifier.fillMaxWidth().padding(top = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            if (busy || running) LinearProgressIndicator(Modifier.fillMaxWidth())
            val draft = editor
            val snap = data
            when {
                draft != null -> ExtensionEditor(draft, !locked, snap?.optBoolean("worker") == true, trial,
                    { editor = it; trial = null }, { review = it }, ::dismiss) {
                    submit(ExtensionAction("save", "id" to draft.id, "name" to draft.name,
                        "kind" to draft.kind.wire, "body" to draft.body), draft.revision)
                }
                snap == null -> LiteTool({ refresh++ }, enabled = !busy) { Text(tr(R.string.cloud_refresh)) }
                !snap.optBoolean("storage") -> {
                    Caption(tr(R.string.enhance_corrupt), palette.error)
                    if (profile == null) LiteTool({
                        review = ExtensionReview(resources.getString(R.string.enhance_recover),
                            resources.getString(R.string.enhance_recover_note), version,
                            ExtensionAction("recover", "confirmed" to true))
                    }, enabled = !locked) { Text(tr(R.string.enhance_recover)) }
                }
                else -> {
                    Caption(tr(R.string.enhance_scope))
                    if (!snap.optBoolean("worker")) Caption(tr(R.string.enhance_worker), palette.error)
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        LiteAction({ begin(ExtensionEdit(revision = version)) }, enabled = !locked, icon = R.drawable.ic_plus_sign) {
                            Text(tr(R.string.add))
                        }
                        if (snap.optBoolean("undo")) LiteTool({
                            review = ExtensionReview(resources.getString(R.string.enhance_undo_review),
                                resources.getString(R.string.enhance_undo_note), version, ExtensionAction("undo", "confirmed" to true))
                        }, enabled = !locked, tone = Tone.Plain) { Text(tr(R.string.enhance_undo)) }
                    }
                    if (profile == null) LiteTool({ inspection = ExtensionInspection.Library },
                        Modifier.fillMaxWidth(), enabled = !locked && state.count > 0) {
                        Text(tr(R.string.enhance_impact))
                    }
                    val rows = snap.array("rows").objects()
                    if (rows.isEmpty()) Caption(tr(R.string.enhance_no_items))
                    rows.forEachIndexed { index, row ->
                        key(row.text("id")) {
                            val id = row.text("id")
                            if (index != 0) SettingDivider()
                            ExtensionRow(row, version, index, rows.size, id == selection, !locked,
                                toggle = { selection = if (selection == id) null else id },
                                edit = { read(row) }, submit = { submit(it) }, confirm = { review = it },
                                inspect = { inspection = it })
                        }
                    }
                    SettingDivider()
                    ExtensionPreview(snap, running, !busy && !state.busy && client.ready,
                        { submit(it) }, { review = it }, { inspection = it })
                }
            }
        }
    }
    inspection?.let { target ->
        ExtensionReport(client, profile, version, target, { inspection = null }) {
            inspection = null
            review = ExtensionReview(resources.getString(R.string.enhance_restore),
                resources.getString(R.string.enhance_restore_note), version, ExtensionAction("restore",
                    "id" to it.id, "index" to it.index, "confirmed" to true))
        }
    }
    review?.let { op ->
        LiteDialog(op.title, { review = null }, secure = true) {
            Caption(op.note)
            DialogFooter {
                DialogAction({ review = null }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                DialogAction({ review = null; submit(op.task, op.revision) }, enabled = !locked) { Text(op.title) }
            }
        }
    }
    if (discard) LiteDialog(tr(R.string.overlay_discard), { discard = false }) {
        DialogFooter {
            DialogAction({ discard = false }, tone = Tone.Plain) { Text(tr(R.string.overlay_keep)) }
            DialogAction({ begin(null) }, tone = Tone.Danger) { Text(tr(R.string.overlay_discard_yes)) }
        }
    }
}
