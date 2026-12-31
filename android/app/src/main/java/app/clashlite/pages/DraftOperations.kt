package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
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
internal fun DraftProbe(editor: DraftWorkspace, row: JSONObject) {
    val group = row.text("name").takeIf { !row.has("id") }
    val ids = row.text("id").takeIf { it.isNotBlank() }?.let { listOf(it) } ?: editor.selected.toList()
    var checked by remember { mutableStateOf(ids.isNotEmpty()) }
    var timeout by remember { mutableStateOf("2000") }
    val valid = (timeout.toIntOrNull() ?: -1) in 50..15000
    LiteDialog(tr(R.string.editor_probe), editor::dismiss, secure = true) {
        if (row.has("name")) Text(row.text("name"))
        else if (ids.isNotEmpty()) SettingSelect(tr(R.string.editor_filter),
            listOf(tr(R.string.all), tr(R.string.editor_checked, ids.size)), if (checked) 1 else 0) { checked = it == 1 }
        else Text(tr(R.string.editor_all_nodes))
        LiteField(timeout, tr(R.string.editor_timeout), error = !valid, keyboard = KeyboardType.Number) { timeout = it }
        Caption(tr(R.string.editor_tcp))
        DraftFooter(editor, valid, R.string.ping) {
            editor.submit("probe", "group" to group?.takeIf(String::isNotEmpty),
                "ids" to if (checked && group.isNullOrEmpty()) JSONArray(ids) else null,
                "timeout" to timeout.toIntOrNull())
        }
    }
}

internal enum class BulkFilter(val wire: String, val title: Int) {
    Selected("node_ids", R.string.editor_selected_nodes), Keyword("keyword", R.string.editor_keyword),
    Region("region", R.string.node_country), Regex("regex", R.string.editor_regex),
    Provider("provider", R.string.editor_providers), All("all", R.string.all);

    val needsQuery get() = this != All && this != Selected
}

internal enum class BulkEdit(val wire: String, val title: Int) {
    Prefix("prefix", R.string.editor_prefix), Suffix("suffix", R.string.editor_suffix),
    Replace("rename_literal", R.string.editor_replace), Disable("disable", R.string.editor_disable),
    Enable("enable", R.string.editor_enable), Restore("restore", R.string.restore), Delete("delete", R.string.remove);

    fun valid(find: String, value: String) = when (this) {
        Prefix, Suffix -> value.isNotEmpty()
        Replace -> find.isNotEmpty()
        else -> true
    }
}

@Composable
internal fun DraftBulk(editor: DraftWorkspace) {
    val filters = BulkFilter.entries.filter { it != BulkFilter.Selected || editor.selected.isNotEmpty() }
    var filter by remember { mutableStateOf(filters.first()) }
    var action by remember { mutableStateOf(BulkEdit.Prefix) }
    var query by remember(filter) { mutableStateOf(if (filter == BulkFilter.Keyword) editor.query else "") }
    var value by remember(action) { mutableStateOf("") }
    var find by remember(action) { mutableStateOf("") }
    var replacement by remember(filter, action) { mutableStateOf<JSONObject?>(null) }
    LiteDialog(tr(R.string.editor_bulk), editor::dismiss, secure = true) {
        SettingSelect(tr(R.string.editor_filter), filters.map { tr(it.title) }, filters.indexOf(filter)) { filter = filters[it] }
        if (filter.needsQuery) {
            LiteField(query, tr(if (filter == BulkFilter.Region) R.string.editor_region_code else filter.title)) { query = it }
        }
        if (filter == BulkFilter.Selected) {
            SettingAction(tr(R.string.editor_checked, editor.selected.size), tr(R.string.editor_clear)) {
                editor.selected.clear()
                editor.dismiss()
            }
        }
        SettingSelect(tr(R.string.editor_operation), BulkEdit.entries.map { tr(it.title) }, action.ordinal) {
            action = BulkEdit.entries[it]
        }
        if (action == BulkEdit.Replace) LiteField(find, tr(R.string.editor_find)) { find = it }
        if (action == BulkEdit.Prefix || action == BulkEdit.Suffix || action == BulkEdit.Replace) {
            LiteField(value, tr(if (action == BulkEdit.Replace) R.string.editor_replace_with else action.title)) { value = it }
        }
        if (action == BulkEdit.Delete && filter != BulkFilter.All) {
            DraftReplacement(editor, if (filter == BulkFilter.Selected) editor.selected else emptyList(),
                replacement) { replacement = it }
        }
        DraftFooter(editor, (!filter.needsQuery || query.isNotBlank()) && action.valid(find, value)) {
            editor.plan("bulk", "operation" to action.wire, "filter" to filter.wire,
                "ids" to if (filter == BulkFilter.Selected) JSONArray(editor.selected.toList()) else null,
                "query" to if (filter == BulkFilter.Region) query.trim().uppercase() else query.trim(),
                "value" to value, "find" to find, "replacement" to replacement?.text("id"))
        }
    }
}

@Composable
internal fun EditDraftRule(editor: DraftWorkspace, row: JSONObject) {
    val index = row.optInt("index").takeIf { row.has("index") }
    val options = editor.meta?.array("rules")?.strings().orEmpty()
    var kind by remember { mutableStateOf(row.text("kind").ifEmpty { "DOMAIN" }) }
    var value by remember { mutableStateOf(row.text("value")) }
    var target by remember { mutableStateOf(row.text("target").ifEmpty { "DIRECT" }) }
    var picker by remember { mutableStateOf<String?>(null) }
    LiteDialog(tr(R.string.editor_rule_title), editor::dismiss, secure = true) {
        SettingSelect(tr(R.string.editor_rule_type), options, options.indexOf(kind)) { kind = options[it] }
        if (kind != "MATCH") LiteField(value, tr(R.string.editor_rule_value)) { if (it.length <= 512) value = it }
        LiteField(target, tr(R.string.editor_target)) { target = it }
        ActionGrid(listOf(
            ButtonAction(tr(R.string.nodes), R.drawable.ic_server_stack_01) { picker = "nodes" },
            ButtonAction(tr(R.string.editor_groups), R.drawable.ic_layers) { picker = "groups" }
        ))
        if (index != null) SheetAction(R.drawable.ic_delete_02, tr(R.string.remove), danger = true) {
            editor.plan("rule_delete", "index" to index)
        }
        DraftFooter(editor, (kind == "MATCH" || value.isNotBlank()) && target.isNotBlank()) {
            val rule = draftData("kind" to kind, "value" to if (kind == "MATCH") "" else value.trim(),
                "target" to target.trim())
            editor.plan("rule", "index" to index, "rule" to rule)
        }
    }
    picker?.let { pane ->
        LiteDialog(tr(R.string.editor_target), { picker = null }, secure = true) {
            DraftChoices(editor, pane) { option ->
                if (pane == "groups" || option.optBoolean("active")) {
                    SettingAction(option.text("name"), tr(R.string.editor_select)) {
                        target = option.text("name")
                        picker = null
                    }
                }
            }
        }
    }
}
