package app.clashlite.pages

import app.clashlite.R
import app.clashlite.android.*
import org.json.JSONObject

internal enum class ExtensionKind(val wire: String, val label: Int, val template: String) {
    Merge("merge", R.string.enhance_merge, "format: 1\nops:\n  - op: merge\n    path: []\n    value: {}"),
    Nodes("nodes", R.string.enhance_nodes, "format: 1\nop: rename\nrename:\n  Old: New"),
    Script("script", R.string.enhance_script, "function main(config) {\n  return config;\n}"),
}

internal data class ExtensionEdit(
    val id: String? = null,
    val name: String = "",
    val kind: ExtensionKind = ExtensionKind.Merge,
    val body: String = kind.template,
    val revision: Long,
) {
    val valid get() = name.isNotBlank() && body.isNotBlank()
    val allowKindChange get() = id == null && (body.isBlank() || body == kind.template)
    fun switch(to: ExtensionKind) = if (allowKindChange) copy(kind = to, body = to.template) else this
    override fun toString() = "Extension draft"
}

internal class ExtensionAction(val action: String, vararg val args: Pair<String, Any?>) {
    fun command(): JSONObject = JSONObject().put("action", action).also { cmd ->
        for ((name, value) in args) cmd.put(name, value ?: JSONObject.NULL)
    }
}

internal class ExtensionReview(val title: String, val note: String, val revision: Long, val task: ExtensionAction)

internal suspend fun ServiceClient.extension(
    profile: String?, revision: Long?, task: ExtensionAction
): JSONObject? = request("enhance", "profile" to profile, "revision" to revision, "command" to task.command())

internal suspend fun ServiceClient.extensions(profile: String?): JSONObject? {
    val first = extension(profile, null, ExtensionAction("status", "offset" to 0)) ?: return null
    val rows = first.array("rows")
    while (rows.length() < first.optInt("count")) {
        val next = extension(profile, null, ExtensionAction("status", "offset" to rows.length())) ?: return null
        if (first.optLong("revision") != next.optLong("revision") || next.array("rows").length() == 0) return null
        next.array("rows").objects().forEach { rows.put(it) }
    }
    return first
}
