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
import org.json.JSONObject

@Composable
internal fun DraftNodeActions(editor: DraftWorkspace, row: JSONObject) {
    val id = row.text("id")
    val deleted = row.optBoolean("deleted")
    val enabled = row.optBoolean("active")
    val supported = editor.meta?.array("protocols")?.strings()?.contains(row.text("kind")) == true
    fun transition(state: String) = editor.plan("transition", "id" to id, "state" to state)
    LiteDialog(row.text("name"), editor::dismiss, secure = true) {
        if (deleted) {
            if (row.optBoolean("present")) SheetAction(R.drawable.ic_refresh, tr(R.string.restore)) { transition("restore") }
            else Caption(tr(R.string.editor_absent))
        } else {
            if (supported) {
                SheetAction(R.drawable.ic_pencil, tr(R.string.edit)) { editor.details(DraftForm.Node, id) }
                SheetAction(R.drawable.ic_copy, tr(R.string.editor_duplicate)) { editor.plan("duplicate", "id" to id) }
            } else Caption(tr(R.string.editor_unsupported))
            if (row.optBoolean("modified")) {
                SheetAction(R.drawable.ic_refresh, tr(R.string.editor_reset)) { transition("reset") }
            }
            if (enabled) {
                SheetAction(R.drawable.ic_flash, tr(R.string.editor_probe)) { editor.show(DraftForm.Probe, row) }
                SheetAction(R.drawable.ic_cancel_01, tr(R.string.editor_disable)) { transition("disable") }
            } else if (row.optBoolean("disabled")) {
                SheetAction(R.drawable.ic_tick_02, tr(R.string.editor_enable)) { transition("enable") }
            }
            SheetAction(R.drawable.ic_delete_02, tr(R.string.remove), danger = true) { editor.show(DraftForm.Delete, row) }
        }
    }
}

internal data class DraftField(val key: String, val label: String, val type: String, val required: Boolean,
    val secret: Boolean, val choices: List<String>, val min: Long?, val max: Long?) {
    val numeric get() = type == "port" || type == "number"

    fun valid(value: String, existing: Boolean): Boolean {
        if (value.isBlank() || secret && value == "••••••••") return !required || secret && existing
        if (numeric) return value.toLongOrNull()?.let { it >= (min ?: 0) && it <= (max ?: Long.MAX_VALUE) } == true
        return when (type) {
            "select" -> value in choices
            "bool" -> value.toBooleanStrictOrNull() != null
            else -> true
        }
    }

    fun wire(value: String): Any? = when {
        value.isBlank() || secret && value == "••••••••" -> null
        numeric -> value.toLongOrNull()
        type == "bool" -> value.toBooleanStrictOrNull()
        secret -> value
        else -> value.trim()
    }

    companion object {
        fun read(item: JSONObject) = DraftField(item.text("key"), item.text("label"), item.text("input"),
            item.optBoolean("required"), item.optBoolean("secret"), item.array("options").strings(),
            item.text("min").toLongOrNull(), item.text("max").toLongOrNull())
    }
}

@Composable
internal fun EditDraftNode(editor: DraftWorkspace, row: JSONObject) {
    val edit = row.has("id")
    val protocols = editor.meta?.array("protocols")?.strings().orEmpty()
    var kind by remember { mutableStateOf(row.text("kind").ifEmpty { protocols.firstOrNull().orEmpty() }) }
    var name by remember { mutableStateOf(row.text("name")) }
    var specs by remember(kind) { mutableStateOf<List<DraftField>?>(null) }
    var failed by remember(kind) { mutableStateOf(false) }
    var refresh by remember { mutableIntStateOf(0) }
    val updated = remember(kind) { mutableStateMapOf<String, String>() }
    val previous = row.optJSONObject("fields")
    val set = remember { row.array("set").strings().toSet() }
    LaunchedEffect(kind, refresh) {
        failed = false
        specs = editor.specs(kind)?.map(DraftField::read)
        failed = specs == null
    }
    fun value(field: DraftField) = updated[field.key] ?: previous?.text(field.key).orEmpty()
    LiteDialog(tr(if (edit) R.string.editor_edit_node else R.string.editor_add_node), editor::dismiss, secure = true) {
        LiteField(name, tr(R.string.name)) { if (it.length <= 128) name = it }
        SettingSelect(tr(R.string.node_protocol), protocols, protocols.indexOf(kind), !editor.busy) { kind = protocols[it] }
        if (edit && kind != row.text("kind")) Caption(tr(R.string.editor_switch_warning), palette.error)
        if (failed) LiteTool({ refresh++ }) { Text(tr(R.string.refresh)) }
        if (set.isNotEmpty()) Caption(tr(R.string.editor_keep))
        for (field in specs.orEmpty()) {
            key(kind, field.key) {
                val existing = field.key in set
                val current = value(field)
                val title = field.label + if (field.required && !existing) " *" else ""
                when (field.type) {
                    "bool", "select" -> {
                        val choices = if (field.type == "bool") listOf("true", "false") else field.choices
                        val labels = if (field.type == "bool") listOf(tr(R.string.editor_yes), tr(R.string.editor_no)) else choices
                        SettingSelect(title, listOf(tr(R.string.editor_unset)) + labels,
                            choices.indexOf(current) + 1) {
                            updated[field.key] = choices.getOrNull(it - 1).orEmpty()
                        }
                    }
                    else -> LiteField(current, if (existing) tr(R.string.editor_stored, title) else title,
                        secret = field.secret, error = current.isNotBlank() && !field.valid(current, existing),
                        keyboard = when {
                            field.secret -> KeyboardType.Password
                            field.numeric -> KeyboardType.Number
                            else -> KeyboardType.Text
                        }) {
                        if (it.length <= 512) updated[field.key] = it
                    }
                }
            }
        }
        val valid = name.isNotBlank() && specs?.all { it.valid(value(it), it.key in set) } == true
        DraftFooter(editor, valid) {
            val fields = JSONObject()
            for (field in specs.orEmpty()) {
                if (edit && field.key !in updated) continue
                val raw = field.wire(value(field))
                if (raw != null) fields.put(field.key, raw)
                else if (edit && !field.secret && !field.required) fields.put(field.key, JSONObject.NULL)
            }
            editor.plan("node", "name" to name.trim(), "id" to row.text("id").ifEmpty { null },
                "protocol" to kind, "fields" to fields)
        }
    }
}

@Composable
internal fun DraftDelete(editor: DraftWorkspace, row: JSONObject) {
    var replacement by remember { mutableStateOf<JSONObject?>(null) }
    LiteDialog(tr(R.string.confirm_delete), editor::dismiss, secure = true) {
        Text(row.text("name"))
        DraftReplacement(editor, listOf(row.text("id")), replacement) { replacement = it }
        DraftFooter(editor, true) {
            editor.plan("delete", "id" to row.text("id"), "replacement" to replacement?.text("id"))
        }
    }
}

@Composable
internal fun DraftReplacement(editor: DraftWorkspace, skip: Collection<String>, replacement: JSONObject?,
                              update: (JSONObject?) -> Unit) {
    var open by remember { mutableStateOf(false) }
    SettingAction(tr(R.string.editor_replacement), tr(R.string.editor_select),
        replacement?.text("name") ?: tr(R.string.editor_ref_hint)) { open = true }
    if (open) LiteDialog(tr(R.string.editor_replacement), { open = false }, secure = true) {
        LiteTool({ update(null); open = false }) { Text(tr(R.string.editor_unset)) }
        DraftChoices(editor, "nodes") { item ->
            if (item.optBoolean("active") && item.text("id") !in skip) {
                SettingAction(item.text("name"), tr(R.string.editor_select), item.text("kind")) {
                    update(item)
                    open = false
                }
            }
        }
    }
}

@Composable
internal fun DraftChoices(editor: DraftWorkspace, view: String, parent: String? = null,
                          render: @Composable (JSONObject) -> Unit) {
    var query by remember { mutableStateOf("") }
    var page by remember(query) { mutableStateOf(ResultWindow()) }
    var data by remember(query, page) { mutableStateOf<JSONObject?>(null) }
    LaunchedEffect(page, query, parent) {
        if (query.isNotBlank()) kotlinx.coroutines.delay(180)
        data = editor.options(view, parent, page.offset, query)
    }
    Entry(query, R.string.search) { query = it }
    data?.let {
        val rows = it.array("rows").objects()
        if (rows.isEmpty()) Caption(tr(R.string.editor_empty))
        rows.forEach { row -> key(row.text("id"), row.text("name")) { render(row) } }
        ResultPaging(page, rows.size, it.optInt("count")) { next -> page = next }
    }
}
