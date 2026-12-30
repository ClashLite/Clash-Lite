package app.clashlite.pages

import android.content.Context
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.input.KeyboardType
import app.clashlite.R
import app.clashlite.android.ServiceClient
import app.clashlite.ui.*
import kotlinx.coroutines.launch

// Only split entries for presentation. Rust validates patterns and resolver schemes.
internal fun dnsPolicies(value: String) = value.split(';', '\n').map { it.trim() }.filter { it.isNotEmpty() }

internal data class DnsRule(val pattern: String, val servers: String) {
    val single get() = pattern.isNotBlank() && servers.isNotBlank() && '=' !in pattern &&
        listOf(pattern, servers).none { ';' in it || '\n' in it || '\r' in it }
    fun line() = pattern.trim() + "=" + servers.trim()

    companion object {
        fun read(line: String) = DnsRule(line.substringBefore('=').trim(), line.substringAfter('=', "").trim())
    }
}

private suspend fun ServiceClient.validEntries(
    context: Context, field: String, text: String, label: Int, max: Int
): Boolean {
    val result = request("check_dns_entries", "field" to field, "text" to text) ?: return false
    if (result.has("count")) return true
    val limit = result.optBoolean("overflow")
    problem(context.getString(if (limit) R.string.dns_field_limit else R.string.dns_field_invalid,
        context.getString(label), if (limit) max else result.optInt("invalid", 1)))
    return false
}

internal suspend fun ServiceClient.validDnsFields(
    context: Context, form: DnsForm, servers: Int, entries: Int
) = validEntries(context, "primary", form.primary, R.string.mobile_main_dns, servers) &&
    validEntries(context, "fallback", form.fallback, R.string.mobile_alternate_dns, servers) &&
    validEntries(context, "policy", form.policy, R.string.dns_policy, entries) &&
    validEntries(context, "filter", form.filter, R.string.dns_exceptions, entries)

/** Stage all changes in the outer DNS draft. Closing this dialog never saves settings. */
@Composable
internal fun DnsPolicies(
    client: ServiceClient, original: String, limit: Int, close: () -> Unit, use: (String) -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var value by remember { mutableStateOf(original) }
    var batch by remember { mutableStateOf(false) }
    var index by remember { mutableStateOf<Int?>(null) }
    var rule by remember { mutableStateOf(DnsRule("", "")) }
    var busy by remember { mutableStateOf(false) }
    val rows = remember(value) { dnsPolicies(value) }
    fun open(row: Int) {
        index = row
        rule = DnsRule.read(rows.getOrNull(row).orEmpty())
    }
    fun accept(candidate: String, finish: Boolean) {
        if (busy) return
        val previous = value
        val selection = index
        val entry = rule
        busy = true
        scope.launch {
            try {
                if (!client.validEntries(context, "policy", candidate, R.string.dns_policy, limit) ||
                    previous != value || selection != index || entry != rule) return@launch
                if (finish) use(candidate)
                else {
                    value = candidate
                    index = null
                }
            } finally { busy = false }
        }
    }
    LiteDialog(tr(R.string.dns_policy), { if (index == null) close() else index = null }, secure = true) {
        val editing = index
        if (editing != null) {
            ResolverInput(R.string.dns_pattern, rule.pattern, "+.corp.test") { rule = rule.copy(pattern = it) }
            ResolverInput(R.string.dns_resolvers, rule.servers, "192.0.2.1, 192.0.2.2") {
                rule = rule.copy(servers = it)
            }
            if (editing in rows.indices) SheetAction(R.drawable.ic_delete_02, tr(R.string.remove), danger = true) {
                value = rows.filterIndexed { i, _ -> i != editing }.joinToString("; ")
                index = null
            }
            DialogFooter {
                DialogAction({ index = null }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
                DialogAction({
                    val updated = rows.toMutableList()
                    if (editing in updated.indices) updated[editing] = rule.line() else updated.add(rule.line())
                    accept(updated.joinToString("; "), false)
                }, enabled = !busy && rule.single) { Text(tr(R.string.done)) }
            }
            return@LiteDialog
        }
        SettingSelect(tr(R.string.dns_edit_kind), listOf(tr(R.string.dns_single), tr(R.string.dns_batch)),
            if (batch) 1 else 0, enabled = !busy, detail = tr(R.string.dns_policy_count, rows.size, limit)) {
            batch = it == 1
            if (batch) value = rows.joinToString("\n")
        }
        if (batch) {
            LiteField(value, "+.corp.test=192.0.2.1", minLines = 4, maxLines = 9,
                keyboard = KeyboardType.Uri) { value = it }
        } else {
            rows.forEachIndexed { i, line ->
                val item = DnsRule.read(line)
                SettingRow("${i + 1}. ${item.pattern}", item.servers, open = { open(i) }) {
                    Glyph(R.drawable.ic_pencil, tint = palette.primary)
                }
            }
            LiteTool({ open(rows.size) }, enabled = rows.size < limit && !busy) { Text(tr(R.string.add)) }
        }
        DialogFooter {
            DialogAction(close, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            DialogAction({ accept(rows.joinToString("; "), true) }, enabled = !busy) {
                Text(tr(R.string.done))
            }
        }
    }
}
