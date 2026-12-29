package app.clashlite.pages

import app.clashlite.android.*
import kotlinx.coroutines.delay
import org.json.JSONArray
import org.json.JSONObject

internal data class TransferProfile(val index: Int, val name: String, val valid: Boolean, val remote: Boolean, val active: Boolean)

/** The service owns paths, account details, payloads and tokens. UI choices live for one scan. */
internal data class TransferSelection(
    val selected: Set<Int> = emptySet(),
    val active: Int? = null,
    val prefs: Boolean = false,
    val dns: Boolean = false
) {
    fun select(ids: Set<Int>) = copy(selected = ids, active = active?.takeIf { it in ids })
    fun toggle(row: TransferProfile, enabled: Boolean): TransferSelection {
        if (!row.valid) return this
        return select(if (enabled) selected + row.index else selected - row.index)
    }
    fun command() = JSONObject().put("action", "preview")
        .put("selected", JSONArray(selected.sorted())).put("active", active ?: JSONObject.NULL)
        .put("prefs", prefs).put("dns", dns)
}

internal data class TransferReview(val status: JSONObject, val profiles: List<TransferProfile>) {
    val revision = status.getLong("revision")
    val valid = profiles.filter { it.valid }.map { it.index }.toSet()
    val undo = status.optJSONObject("undo")
    val plan = status.optJSONObject("plan")
    val loaded = status.optBoolean("loaded")
    val issue = status.text("error")
    val notice = status.text("notice")
    fun confirm(action: String): JSONObject {
        val cmd = JSONObject().put("action", action).put("confirmed", true)
        return if (action == "apply") cmd.put("token", requireNotNull(plan).getLong("token"))
        else cmd.put("id", requireNotNull(undo).getLong("id"))
    }
}

internal class TransferStale : Exception()

internal fun transferPageFits(revision: Long, expected: Int, nextRevision: Long, nextCount: Int,
                              offset: Int, indices: List<Int>): Boolean =
    revision == nextRevision && expected == nextCount && offset in 0..expected &&
        indices.size <= expected - offset && (offset == expected || indices.isNotEmpty()) &&
        indices.withIndex().all { (i, actual) -> actual == offset + i }

private suspend fun ServiceClient.transferPage(index: Int) = request("migration",
    "command" to JSONObject().put("action", "status").put("offset", index))

/** Wait for a service receipt, including commit or rollback. An accepted enqueue is not a result. */
internal suspend fun ServiceClient.transferReview(first: JSONObject? = null, after: Long? = null): TransferReview? {
    var current = first ?: transferPage(0) ?: return null
    while (current.getLong("revision") == after ||
        (current.optBoolean("busy") && current.text("error").isEmpty())) {
        delay(250)
        current = transferPage(0) ?: return null
    }
    val rev = current.getLong("revision")
    val count = current.getInt("count")
    var page = current
    val rows = mutableListOf<TransferProfile>()
    do {
        val entries = page.array("rows").objects()
        if (!transferPageFits(rev, count, page.getLong("revision"), page.getInt("count"),
                rows.size, entries.map { it.getInt("index") })) throw TransferStale()
        entries.forEach {
            rows += TransferProfile(it.getInt("index"), it.text("name"), it.optBoolean("valid"),
                it.optBoolean("link"), it.optBoolean("active"))
        }
        if (rows.size == count) break
        page = transferPage(rows.size) ?: return null
    } while (true)
    return TransferReview(current, rows)
}

internal suspend fun ServiceClient.transfer(previous: TransferReview, command: JSONObject): TransferReview? {
    val accepted = request("migration", "command" to command.put("revision", previous.revision))
    if (accepted?.optBoolean("accepted") != true) return null
    return transferReview(after = previous.revision)
}
