package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import androidx.compose.ui.text.input.KeyboardType
import org.json.JSONArray
import org.json.JSONObject

@Composable
internal fun DraftGroupActions(editor: DraftWorkspace, row: JSONObject) {
    val name = row.text("name")
    LiteDialog(name, editor::dismiss, secure = true) {
        SheetAction(R.drawable.ic_pencil, tr(R.string.edit)) { editor.details(DraftForm.Group, name) }
        SheetAction(R.drawable.ic_list, tr(R.string.editor_members)) { editor.show(DraftForm.Members, row) }
        SheetAction(R.drawable.ic_flash, tr(R.string.editor_probe)) { editor.show(DraftForm.Probe, row) }
        SheetAction(R.drawable.ic_copy, tr(R.string.editor_duplicate)) { editor.plan("group_duplicate", "name" to name) }
        SheetAction(R.drawable.ic_delete_02, tr(R.string.remove), danger = true) {
            editor.plan("group_delete", "name" to name)
        }
    }
}

@Composable
internal fun DraftMembers(editor: DraftWorkspace, row: JSONObject) {
    val name = row.text("name")
    val manual = row.text("kind") == "select"
    val selected = row.text("selected")
    LiteDialog(name, editor::dismiss, secure = true) {
        if (manual && selected.isNotEmpty()) SettingAction(selected, tr(R.string.editor_clear), enabled = !editor.locked) {
            editor.submit("choose", "group" to name)
        }
        DraftChoices(editor, "members", name) { member ->
            if (manual) {
                val same = member.text("name") == selected
                SettingAction(member.text("name"), tr(if (same) R.string.editor_marked else R.string.editor_select),
                    enabled = !same && !editor.locked) {
                    editor.submit("choose", "group" to name, "member" to member.text("id"))
                }
            } else Text(member.text("name"))
        }
    }
}

internal data class DraftSourceRule(val kind: String = "hand", val value: String = "") {
    val multiple get() = kind == "hand" || kind == "providers"
    val field get() = when (kind) {
        "hand" -> "members"
        "providers" -> "names"
        "regex" -> "pattern"
        else -> kind
    }

    // Split on lines, not commas. Desktop node names can contain commas.
    fun entries() = value.lineSequence().map(String::trim).filter(String::isNotEmpty).toList()
    fun wire() = draftData("kind" to kind, field to if (multiple) JSONArray(entries()) else value.trim())
    companion object {
        fun read(row: JSONObject): DraftSourceRule {
            val rule = DraftSourceRule(row.text("kind"))
            return rule.copy(value = if (rule.multiple) row.array(rule.field).strings().joinToString("\n")
                else row.text(rule.field))
        }
    }
}

// The desktop evaluator accepts explicit members only in the inclusion list.
internal fun draftSourceTypes(exclude: Boolean) =
    listOf("hand", "region", "keyword", "regex", "providers").drop(if (exclude) 1 else 0)

@Composable
private fun GroupSources(editor: DraftWorkspace, title: Int, sources: List<DraftSourceRule>,
                         change: (List<DraftSourceRule>) -> Unit) {
    val exclude = title == R.string.editor_excludes
    val types = draftSourceTypes(exclude)
    val labels = listOf(tr(R.string.editor_hand), tr(R.string.node_country), tr(R.string.editor_keyword),
        tr(R.string.editor_regex), tr(R.string.editor_providers)).drop(if (exclude) 1 else 0)
    SettingAction(tr(title), tr(R.string.add), enabled = sources.size < 64) {
        change(sources + DraftSourceRule(if (exclude) "keyword" else "hand"))
    }
    sources.forEachIndexed { index, item ->
        fun replace(value: DraftSourceRule) = change(sources.toMutableList().apply { set(index, value) })
        var picker by remember(index) { mutableStateOf<String?>(null) }
        SettingSelect(tr(R.string.editor_source_index, index + 1), labels, types.indexOf(item.kind)) {
            if (item.kind != types[it]) replace(DraftSourceRule(types[it]))
        }
        LiteField(item.value, if (item.multiple) tr(R.string.editor_one_per_line) else
            if (item.kind == "region") tr(R.string.editor_region_code) else labels[types.indexOf(item.kind)],
            minLines = if (item.multiple) 2 else 1, maxLines = if (item.multiple) 6 else 1) {
            replace(item.copy(value = it))
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
            verticalAlignment = Alignment.CenterVertically) {
            if (item.kind == "hand") {
                LiteTool({ picker = "nodes" }) { Text(tr(R.string.nodes)) }
                LiteTool({ picker = "groups" }) { Text(tr(R.string.editor_groups)) }
            }
            IconTool(R.drawable.ic_delete_02, tr(R.string.remove), danger = true, compact = true) {
                change(sources.filterIndexed { i, _ -> i != index })
            }
        }
        picker?.let { pane ->
            LiteDialog(tr(R.string.editor_hand), { picker = null }, secure = true) {
                DraftChoices(editor, pane) { row ->
                    val name = row.text("name")
                    val selected = name in item.entries()
                    SettingAction(name, tr(if (selected) R.string.editor_marked else R.string.add),
                        enabled = !selected && (pane == "groups" || row.optBoolean("active"))) {
                        replace(item.copy(value = (item.entries() + name).joinToString("\n")))
                    }
                }
            }
        }
    }
}

@Composable
internal fun EditDraftGroup(editor: DraftWorkspace, row: JSONObject) {
    val options = editor.meta?.array("group_kinds")?.strings().orEmpty()
    val strategies = editor.meta?.array("strategies")?.strings().orEmpty()
    val original = row.text("name").takeIf(String::isNotEmpty)
    var name by remember { mutableStateOf(original.orEmpty()) }
    var kind by remember { mutableStateOf(row.text("type").ifEmpty { "select" }) }
    var url by remember { mutableStateOf(row.text("url")) }
    var interval by remember { mutableStateOf(row.text("interval")) }
    var tolerance by remember { mutableStateOf(row.text("tolerance")) }
    var strategy by remember { mutableStateOf(row.text("strategy").ifBlank { strategies.firstOrNull().orEmpty() }) }
    var sources by remember { mutableStateOf(row.array("sources").objects().map(DraftSourceRule::read)
        .ifEmpty { listOf(DraftSourceRule()) }) }
    var excludes by remember { mutableStateOf(row.array("excludes").objects().map(DraftSourceRule::read)) }
    val testable = kind != "select"
    val badInterval = testable && interval.isNotEmpty() && (interval.toIntOrNull() ?: -1) !in 30..86400
    val badTolerance = kind == "url-test" && tolerance.isNotEmpty() && (tolerance.toIntOrNull() ?: -1) !in 0..60000
    LiteDialog(tr(R.string.editor_group_title), editor::dismiss, secure = true) {
        LiteField(name, tr(R.string.name)) { if (it.length <= 64) name = it }
        SettingSelect(tr(R.string.editor_group_type),
            listOf(tr(R.string.manual), tr(R.string.auto), tr(R.string.mobile_fallback), tr(R.string.balance)),
            options.indexOf(kind)) { options.getOrNull(it)?.let { value -> kind = value } }
        if (testable) {
            LiteField(url, tr(R.string.editor_test_address), keyboard = KeyboardType.Uri) { url = it }
            LiteField(interval, tr(R.string.editor_interval), error = badInterval, keyboard = KeyboardType.Number) { interval = it }
            if (kind == "url-test") LiteField(tolerance, tr(R.string.editor_tolerance),
                error = badTolerance, keyboard = KeyboardType.Number) { tolerance = it }
            if (kind == "load-balance") SettingSelect(tr(R.string.editor_strategy), strategies,
                strategies.indexOf(strategy)) { strategy = strategies[it] }
        }
        GroupSources(editor, R.string.editor_includes, sources) { sources = it }
        GroupSources(editor, R.string.editor_excludes, excludes) { excludes = it }
        val valid = name.isNotBlank() && !badTolerance && !badInterval && sources.isNotEmpty() &&
            (sources + excludes).none { it.value.isBlank() }
        DraftFooter(editor, valid) {
            val group = draftData("name" to name.trim(), "type" to kind,
                "sources" to JSONArray(sources.map { it.wire() }), "excludes" to JSONArray(excludes.map { it.wire() }),
                "url" to url.trim().takeIf { testable && it.isNotBlank() },
                "interval" to interval.toIntOrNull()?.takeIf { testable },
                "tolerance" to tolerance.toIntOrNull()?.takeIf { kind == "url-test" },
                "strategy" to strategy.takeIf { kind == "load-balance" })
            editor.plan("group", "original" to original, "group" to group)
        }
    }
}
