package app.clashlite.pages

import android.content.Context
import androidx.compose.runtime.*
import app.clashlite.R
import app.clashlite.android.*
import kotlinx.coroutines.*
import org.json.JSONObject

internal enum class DraftPage(val id: String, val title: Int) {
    Copies("profiles", R.string.editor_copies),
    Nodes("nodes", R.string.nodes),
    Groups("groups", R.string.editor_groups),
    Rules("rules", R.string.rules)
}

internal enum class DraftForm {
    Create, NodeActions, Node, Bulk, Delete, GroupActions, Group, Members, Rule, Probe, Activate
}

internal class DraftDialog(val form: DraftForm, val row: JSONObject = JSONObject())
internal class DraftSource(val id: String, val name: String)

internal fun draftData(vararg fields: Pair<String, Any?>) = JSONObject().also { out ->
    fields.forEach { (key, value) -> if (value != null) out.put(key, value) }
}

// An editor owns one foreground lease in :vpn. No server config, partial form
// or credentials are written to savedInstanceState or shared with node polling.
@Stable
internal class DraftWorkspace(
    private val client: ServiceClient, private val scope: CoroutineScope, private val context: Context,
    private val source: DraftSource?, private val close: () -> Unit
) {
    private val generation = client.generation
    private var lease: Long? = null
    var meta by mutableStateOf<JSONObject?>(null)
        private set
    var page by mutableStateOf(DraftPage.Copies)
        private set
    var rows by mutableStateOf<JSONObject?>(null)
        private set
    var dialog by mutableStateOf<DraftDialog?>(null)
        private set
    var preview by mutableStateOf<JSONObject?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    var loading by mutableStateOf(false)
        private set
    var query by mutableStateOf("")
        private set
    var window by mutableStateOf(ResultWindow())
        private set
    val selected = mutableStateListOf<String>()
    val locked get() = busy || client.state.busy || generation != client.generation || !client.ready
    val active get() = meta?.text("profile").orEmpty()
    val running get() = rows?.optJSONObject("batch")?.text("status") == "running"
    private var refresh by mutableIntStateOf(0)
    private var deleting = false
    var undoRevision by mutableLongStateOf(0L)
        private set

    fun closeUndo() { undoRevision = 0L }

    private suspend fun send(action: String, vararg fields: Pair<String, Any?>): JSONObject? {
        if (generation != client.generation) return null
        val body = draftData(*fields).put("action", action)
        val expected = meta
        repeat(20) {
            if (generation != client.generation) return null
            val value = client.request("node_editor", "editor" to lease, "revision" to expected?.optLong("revision"),
                "profile" to expected?.text("profile")?.takeIf(String::isNotEmpty), "command" to body) ?: return null
            if (!value.optBoolean("retry")) return value
            delay(100)
        }
        client.problem(context.getString(R.string.mobile_busy))
        return null
    }

    suspend fun start() {
        if (!client.ready) return
        lease = send("open")?.optLong("editor") ?: return
        if (!reload()) return
        if (source != null) show(DraftForm.Create, draftData("source" to source.id, "name" to source.name))
        if (active.isNotEmpty()) navigate(DraftPage.Nodes)
    }

    fun release() {
        val old = lease ?: return
        lease = null
        if (client.ready && generation == client.generation) {
            client.send("node_editor", "editor" to old, "command" to draftData("action" to "close"))
        }
    }

    private suspend fun reload(): Boolean {
        val latest = send("panel", "view" to "profiles") ?: return false
        if (active != latest.text("profile") || meta?.optLong("revision") != latest.optLong("revision")) {
            selected.clear()
            rows = null
        }
        meta = latest
        refresh++
        return true
    }

    fun navigate(next: DraftPage) {
        if (next != page) closeUndo()
        page = next
        search("")
    }

    fun search(value: String) {
        query = value
        move(ResultWindow())
    }

    fun move(next: ResultWindow) {
        rows = null
        window = next
        refresh++
    }

    @Composable
    fun LoadPage() {
        LaunchedEffect(meta, page, query, window, busy, refresh) {
            if (busy || meta == null) return@LaunchedEffect
            loading = true
            try {
                if (query.isNotEmpty()) delay(180)
                do {
                    val result = send("panel", "view" to page.id, "offset" to window.offset, "query" to query)
                        ?: return@LaunchedEffect
                    if (page == DraftPage.Copies && result.optLong("revision") != meta?.optLong("revision")) {
                        reload()
                        return@LaunchedEffect
                    }
                    if (window.offset > 0 && window.offset >= result.optInt("count")) {
                        move(window.previous())
                        return@LaunchedEffect
                    }
                    rows = result
                    loading = false
                    if (!running) break
                    delay(500)
                } while (isActive)
            } finally { loading = false }
        }
    }

    fun retry() {
        if (busy || !client.ready) return
        busy = true
        scope.launch {
            try {
                if (lease == null) start() else if (reload()) move(ResultWindow())
            } finally { busy = false }
        }
    }

    fun show(form: DraftForm, row: JSONObject = JSONObject()) {
        if (!busy) dialog = DraftDialog(form, row)
    }

    fun dismiss() { if (!busy) dialog = null }

    fun details(form: DraftForm, key: String) {
        if (locked) return
        busy = true
        scope.launch {
            try {
                val view = if (form == DraftForm.Node) "node" else "group"
                val result = send("panel", "view" to view, "key" to key) ?: return@launch
                dialog = DraftDialog(form, result.optJSONObject("group") ?: result)
            } finally { busy = false }
        }
    }

    suspend fun specs(protocol: String) = send("fields", "protocol" to protocol)?.array("fields")?.objects()

    suspend fun options(view: String, key: String?, offset: Int, search: String) =
        send("panel", "view" to view, "key" to key, "offset" to offset, "query" to search)

    fun plan(kind: String, vararg fields: Pair<String, Any?>) {
        if (locked) return
        deleting = kind == "delete" || kind == "group_delete"
        submit("preview", "change" to draftData(*fields).put("kind", kind))
    }

    fun review(accept: Boolean) {
        val ticket = preview?.optLong("preview") ?: return
        if (accept) submit("confirm", "ticket" to ticket, "confirmed" to true)
        else submit("cancel", "ticket" to ticket)
    }

    private suspend fun finishPublish(before: Long) {
        val ok = withTimeoutOrNull(60_000) {
            while (before == client.state.results || client.state.busy) delay(200)
            client.state.lastOk
        }
        if (ok == true) close()
        if (ok == null) client.problem(context.getString(R.string.mobile_timeout))
    }

    fun submit(action: String, vararg fields: Pair<String, Any?>) {
        if (busy || !client.ready) return
        busy = true
        scope.launch {
            val before = client.state.results
            try {
                val answer = send(action, *fields)
                if (answer == null) {
                    if (action == "confirm" || action == "cancel") {
                        // A background source refresh may supersede this review.
                        // Neither replay a confirmation nor carry stale field values forward.
                        preview = null
                        dialog = null
                        release()
                        lease = send("open")?.optLong("editor")
                        if (lease != null) reload()
                    }
                    return@launch
                }
                if (answer.optBoolean("publishing")) {
                    finishPublish(before)
                    return@launch
                }
                val ticket = answer.optLong("ticket")
                if (ticket <= 0) return@launch
                if (action == "cancel" || action == "confirm") preview = null
                while (isActive) {
                    val result = send("poll", "ticket" to ticket) ?: return@launch
                    if (result.optBoolean("busy")) {
                        delay(100)
                        continue
                    }
                    if (result.has("preview")) {
                        preview = result
                        return@launch
                    }
                    if (action == "cancel") return@launch
                    dialog = null
                    if (!reload()) return@launch
                    when (action) {
                        "import", "select" -> navigate(DraftPage.Nodes)
                        "probe", "stop_probe" -> refresh++
                        else -> move(window)
                    }
                    // 后台会保留最近一次删除。只有本次确认删除才展示，不因查询或重开编辑器重放。
                    if (action == "confirm" && deleting && !meta?.text("undo").isNullOrBlank()) {
                        undoRevision = meta?.optLong("revision") ?: 0L
                        return@launch
                    }
                    if (action == "undo") closeUndo()
                    val notice = when (action) {
                        "import" -> R.string.editor_created
                        "select" -> R.string.editor_selected
                        "probe" -> R.string.editor_probe_started
                        "stop_probe" -> R.string.editor_probe_stop
                        else -> R.string.editor_saved
                    }
                    client.success(context.getString(notice))
                    return@launch
                }
            } finally {
                busy = false
            }
        }
    }
}
