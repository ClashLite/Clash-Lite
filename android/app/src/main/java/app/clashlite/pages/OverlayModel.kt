package app.clashlite.pages

import app.clashlite.R
import app.clashlite.android.ServiceClient
import app.clashlite.android.array
import app.clashlite.android.objects
import app.clashlite.android.strings
import app.clashlite.android.text
import org.json.JSONArray
import org.json.JSONObject

internal enum class OverlaySection(val code: String, val label: Int) {
    Group("group", R.string.overlay_groups), Chain("chain", R.string.overlay_chains),
    Rule("rule", R.string.overlay_rules), Set("set", R.string.overlay_sets);

    val nodes get() = this == Group || this == Chain
}

internal data class OverlayStart(val section: OverlaySection, val seed: String? = null, val editGroup: String? = null)

internal fun needsGroupSnapshot(action: String, edit: String?) =
    action == "candidates" || (action == "apply" && (edit == "group" || edit == "chain"))

internal suspend fun ServiceClient.overlay(id: String, action: String, vararg fields: Pair<String, Any?>): JSONObject? {
    val command = JSONObject().put("action", action)
    val snapshot = state
    for ((key, value) in fields) if (value != null) {
        val keep = key == "version" && value is Long && id == snapshot.id && snapshot.acceptsRouteDraft(value)
        command.put(key, if (keep) snapshot.results else value)
    }
    val edit = command.optJSONObject("change")?.text("edit")
    if (needsGroupSnapshot(action, edit) && !awaitGroups(id)) return null
    return request("overlay", "id" to id, "command" to command)
}

internal data class OverlayRow(
    val index: Int, val name: String, val kind: String, val size: Int, val format: String, val target: String,
    val entry: String = "", val exit: String = ""
) {
    companion object {
        fun read(row: JSONObject) = OverlayRow(row.getInt("index"), row.text("name"), row.text("kind"),
            row.optInt("size"), row.text("format"), row.text("target"), row.text("entry"), row.text("exit"))
    }
}

internal data class OverlayPage(
    val version: Long, val rows: List<OverlayRow>, val count: Int, val total: Int,
    val kinds: List<String>, val formats: List<String>, val maxHops: Int, val testUrl: String
)

internal suspend fun ServiceClient.overlays(
    id: String, section: OverlaySection, query: String, pages: Int
): OverlayPage? {
    val rows = mutableListOf<OverlayRow>()
    var first: JSONObject? = null
    for (i in 0 until pages) {
        val response = overlay(id, "list", "section" to section.code, "offset" to rows.size,
            "search" to query) ?: return null
        if (first == null) first = response
        if (first.getLong("version") != response.getLong("version")) return null
        val batch = response.array("rows").objects()
        rows.addAll(batch.map(OverlayRow::read))
        if (batch.isEmpty() || rows.size >= response.getInt("count")) break
    }
    return first?.let { OverlayPage(it.getLong("version"), rows, it.getInt("count"), it.getInt("total"),
        it.array("kinds").strings(), it.array("formats").strings(), it.getInt("max_hops"), it.text("test_url")) }
}

internal data class RemovalImpact(val rules: Int, val groups: Int, val chains: Int, val blocked: Boolean) {
    val related get() = rules > 0 || groups > 0 || chains > 0
    val valid get() = rules >= 0 && groups >= 0 && chains >= 0
}

// Only the draft for the specific item the user opened crosses the process boundary.
// Never keep URLs, rules, or server names in a saved instance state bundle.
internal data class OverlayDraft(
    val version: Long, val index: Int? = null, val original: String = "",
    val name: String = "", val kind: String = "", val url: String = "", val interval: String = "300",
    val members: List<String> = emptyList(), val target: String = "DIRECT", val format: String = "",
    val batch: Boolean = false, val impact: RemovalImpact? = null
) {
    fun canSubmit(section: OverlaySection): Boolean = name.isNotBlank() && when (section) {
        OverlaySection.Group -> members.isNotEmpty()
        OverlaySection.Chain -> members.size >= 2
        else -> true
    }

    fun duplicate() = copy(index = null, original = "", name = "", impact = null)

    fun canDelete(section: OverlaySection) = index != null && !batch &&
        (!section.nodes || impact?.let { it.valid && !it.blocked } == true)

    fun payload(section: OverlaySection): JSONObject {
        if (batch) return JSONObject().put("edit", "append").put("input", name)
        val value = when (section) {
            OverlaySection.Group -> JSONObject().put("name", name).put("kind", kind).put("members", JSONArray(members))
                .put("url", url).put("interval", interval.toIntOrNull() ?: 0)
            OverlaySection.Chain -> JSONObject().put("name", name).put("hops", JSONArray(members))
            OverlaySection.Set -> JSONObject().put("name", name).put("url", url).put("behavior", kind).put("format", format)
            OverlaySection.Rule -> JSONObject().put("value", name).put("kind", kind).put("target", target)
        }
        return JSONObject().put("edit", section.code).put("value", value).also { if (index != null) it.put("index", index) }
    }

    fun move(from: Int, to: Int): OverlayDraft {
        if (from !in members.indices || to !in members.indices || from == to) return this
        return copy(members = members.toMutableList().apply { add(to, removeAt(from)) })
    }

    fun toggle(name: String): OverlayDraft =
        copy(members = if (name in members) members - name else members + name)

    companion object {
        fun open(page: OverlayPage, section: OverlaySection, row: OverlayRow? = null,
                 item: JSONObject? = null, seed: String? = null) = OverlayDraft(
            version = page.version, index = row?.index, original = row?.name.orEmpty(),
            name = row?.name.orEmpty(), kind = row?.kind ?: page.kinds.firstOrNull().orEmpty(),
            target = row?.target ?: "DIRECT", format = row?.format ?: page.formats.firstOrNull().orEmpty(),
            url = item?.text("url").orEmpty(),
            interval = item?.optInt("interval")?.takeIf { it > 0 }?.toString() ?: "300",
            members = item?.array(if (section == OverlaySection.Group) "members" else "hops")?.strings()
                ?: listOfNotNull(seed)
        )
    }
}

internal fun overlayScope(section: OverlaySection, selected: Int) = when {
    section == OverlaySection.Group -> "members"
    selected == 0 -> "entry"
    else -> "hop"
}

internal fun overlayRemoval(section: OverlaySection, index: Int): JSONObject =
    JSONObject().put("edit", "delete").put("section", section.code).put("index", index)

internal enum class EditResult { Waiting, Saved, Failed, Changed }

internal fun editResult(expected: Long, current: Long, busy: Boolean, success: Boolean): EditResult = when {
    busy || current == expected -> EditResult.Waiting
    current != expected + 1 -> EditResult.Changed
    success -> EditResult.Saved
    else -> EditResult.Failed
}
