package app.clashlite.pages

import androidx.compose.runtime.*
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import app.clashlite.R
import app.clashlite.android.ServiceClient
import app.clashlite.android.array
import app.clashlite.android.strings
import app.clashlite.android.text
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONObject

/** Activity memory only. Never put raw config into SavedState, logs or a scratch file. */
internal class DocumentDraft {
    private var base: String? = null
    private data class Edit(val text: String, val delta: Int)
    private val edits = linkedMapOf<Int, Edit>()
    val dirty get() = edits.isNotEmpty()

    fun attach(stamp: String, unsent: Boolean = false): Boolean {
        if ((dirty || unsent) && stamp != base) return false
        base = stamp
        return true
    }

    fun set(page: Int, text: String?, originalBytes: Int = 0) {
        if (text == null) edits.remove(page)
        else edits[page] = Edit(text, text.toByteArray().size - originalBytes)
    }

    fun replay(stamp: String): Map<Int, String>? {
        if (stamp != base) return null
        // Free space before growing another page near the total document limit.
        return edits.entries.sortedBy { it.value.delta }.associate { it.key to it.value.text }
    }

    fun clear() {
        base = null
        edits.clear()
    }
}

internal fun documentFits(value: String, bytes: Int) = value.length <= bytes &&
    Charsets.UTF_8.newEncoder().canEncode(value) && value.toByteArray().size <= bytes

internal sealed interface DocumentKind {
    data object Local : DocumentKind
    data object Effective : DocumentKind
    data class History(val version: String) : DocumentKind
}

internal enum class DocumentPane { Edit, Check, Changes, Copy, Discard, Reload }

@Stable
internal class DocumentEditor(
    private val client: ServiceClient,
    private val id: String,
    private val string: (Int) -> String,
    initialName: String,
    private val kind: DocumentKind
) {
    private val draft = DocumentDraft()
    private var token = 0L
    private var generation = -1L
    private var stored by mutableStateOf("")
    private var edited by mutableStateOf(false)
    var pane by mutableStateOf(DocumentPane.Edit)
    var pending by mutableStateOf(false)
    var opening by mutableStateOf(true)
    var conflict by mutableStateOf(false)
    var detached by mutableStateOf(false)
    var index by mutableIntStateOf(0)
    var pages by mutableIntStateOf(0)
    var limit by mutableIntStateOf(0)
    var input by mutableStateOf(TextFieldValue())
    var query by mutableStateOf("")
    var searching by mutableStateOf(false)
    var copyName by mutableStateOf(initialName)
    var lines by mutableStateOf(emptyList<String>())
    var count by mutableIntStateOf(0)
    val dirty get() = edited || input.text != stored
    val available get() = client.ready && generation == client.generation && !opening && !pending
    val valid by derivedStateOf { documentFits(input.text, limit) }

    private suspend fun request(action: String, vararg fields: Pair<String, Any?>): JSONObject? {
        val args = JSONObject().put("action", action)
        if (action != "open") args.put("token", token)
        fields.forEach { (key, value) -> args.put(key, value) }
        return client.request("document", "id" to id, "command" to args)
    }

    private fun display(reply: JSONObject) {
        index = reply.getInt("index")
        pages = reply.getInt("pages")
        stored = reply.getString("text")
        limit = reply.getInt("limit")
        edited = reply.getBoolean("dirty")
        input = TextFieldValue(stored, TextRange(reply.optInt("start", 0), reply.optInt("end", 0)))
    }

    suspend fun open(reset: Boolean = false) {
        val binding = client.generation
        if (reset) {
            draft.clear()
            input = TextFieldValue()
            stored = ""
            index = 0
            edited = false
        }
        // Unstaged input may exceed a page limit or include a composing character. Keep
        // it in the editor until the user fixes it, never serialize it on a rebind.
        val unsent = input.takeIf { kind == DocumentKind.Local && it.text != stored }
        opening = true
        pane = DocumentPane.Edit
        pages = 0
        detached = false
        lines = emptyList()
        generation = binding
        try {
            val first = when (kind) {
                DocumentKind.Local -> request("open")
                DocumentKind.Effective -> request("effective")
                is DocumentKind.History -> request("history", "version" to kind.version)
            } ?: return
            token = first.getLong("token")
            if (kind != DocumentKind.Local) {
                display(first)
                return
            }
            val base = first.getString("base")
            if (!draft.attach(base, unsent != null)) {
                detached = true
                return
            }
            // Only replay pages changed by this Activity against exactly the same bytes.
            val changes = draft.replay(base).orEmpty()
            for ((part, text) in changes) {
                if (request("edit", "index" to part, "text" to text) == null) return
            }
            val page = index.coerceIn(0, first.getInt("pages") - 1)
            if (page == 0 && changes.isEmpty()) display(first)
            else display(request("page", "index" to page) ?: return)
            if (unsent != null) input = unsent
            conflict = false
        } finally {
            if (client.generation == binding) opening = false
        }
    }

    private suspend fun stage(): Boolean {
        if (input.text == stored) return true
        val result = request("edit", "index" to index, "text" to input.text) ?: return false
        stored = result.getString("text")
        edited = result.getBoolean("dirty")
        draft.set(index, stored.takeIf { result.optBoolean("changed") }, result.getInt("original_size"))
        if (input.text != stored) input = TextFieldValue(stored)
        return true
    }

    val checkToken get() = token

    suspend fun checkDraft() {
        if (kind == DocumentKind.Local && valid && stage()) pane = DocumentPane.Check
    }

    suspend fun move(page: Int) {
        if (stage()) request("page", "index" to page)?.let(::display)
    }

    suspend fun find() {
        if (!stage()) return
        val result = request("find", "index" to index, "query" to query, "after" to input.selection.max) ?: return
        if (result.optBoolean("found")) display(result)
        else client.say(string(R.string.document_not_found))
    }

    suspend fun compare(more: Boolean = false) {
        if (!stage()) return
        val before = if (more) lines else emptyList()
        val result = request("compare", "offset" to before.size) ?: return
        lines = before + result.array("rows").strings()
        count = result.getInt("count")
        pane = DocumentPane.Changes
    }

    suspend fun save(asCopy: Boolean, close: () -> Unit) {
        if (!stage() || client.state.busy) return
        val binding = generation
        val response = request("save", "name" to copyName.trim().takeIf { asCopy }) ?: return
        if (response.optBoolean("conflict")) {
            // Keep unsaved text available for comparison and saving a copy.
            client.problem(string(R.string.document_changed))
            conflict = true
            pane = DocumentPane.Edit
            return
        }
        if (!response.optBoolean("accepted")) return
        val before = response.getLong("before")
        // The first acknowledgement only admits the operation to the service queue.
        val ok = withTimeoutOrNull(150_000) {
            while (binding == client.generation && (client.state.results <= before || client.state.busy)) delay(200)
            client.state.lastOk
        }
        if (binding != client.generation) return
        if (ok == true) {
            val result = request("verify") ?: return
            if (result.optBoolean("committed")) close()
            else client.problem(string(R.string.document_unconfirmed))
        } else if (ok == null) client.problem(string(R.string.mobile_timeout))
    }

    fun release() {
        if (token != 0L && client.generation == generation && client.ready) {
            client.send("document", "id" to id,
                "command" to JSONObject().put("action", "close").put("token", token))
        }
        token = 0L
        draft.clear()
    }
}
