package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.delay

internal data class Targets(val rows: List<String>, val count: Int)
internal data class Overrides(val rows: Map<String, String>, val count: Int, val version: Long)

@Composable
internal fun rememberOverrides(client: ServiceClient, apps: Boolean, query: String, pages: Int): Overrides? {
    val state = client.state
    var current by remember(state.id, apps, query) { mutableStateOf<Overrides?>(null) }
    // Applications need the selected keys for the "configured" filter, without loading installed apps.
    LaunchedEffect(client.ready, state.id, state.results, state.busy, apps, query, pages) {
        if (!client.ready) return@LaunchedEffect
        if (query.isNotBlank()) delay(150)
        val rows = linkedMapOf<String, String>()
        var offset = 0
        var count: Int
        var page = 0
        do {
            val batch = client.request("overrides", "id" to state.id, "app" to apps, "search" to query,
                "offset" to offset) ?: return@LaunchedEffect
            if (batch.getLong("version") != state.results) return@LaunchedEffect
            val entries = batch.array("rows")
            for (i in 0 until entries.length()) {
                val entry = entries.getJSONArray(i)
                rows[entry.getString(0)] = entry.getString(1)
            }
            count = batch.getInt("count")
            offset += entries.length()
            page++
        } while (entries.length() > 0 && offset < count && (apps || page < pages))
        current = Overrides(rows, count, state.results)
    }
    return current
}

/** The common selector stays compact for small profiles. Search larger ones in the service. */
@Composable
internal fun RouteChoice(client: ServiceClient, targets: Targets, policies: Boolean,
                         value: String, choose: (String) -> Unit) {
    val title = tr(R.string.rule_target)
    val extra = if (policies) listOf("DIRECT", "REJECT") else emptyList()
    if (targets.count <= targets.rows.size) {
        val options = extra + targets.rows
        ChoiceMenu(title, options.map { targetLabel(it) }, options.indexOf(value), options.size > 8) {
            choose(options[it])
        }
        return
    }
    var open by remember { mutableStateOf(false) }
    val label = if (value.isBlank()) tr(R.string.mobile_select_exit) else targetLabel(value)
    ChoiceAnchor(title, label, open, { open = true }) {
        if (open) LiteDialog(title, { open = false }, tr(R.string.cancel), secure = true) {
            var search by remember { mutableStateOf("") }
            LiteField(search, tr(R.string.search), search = true) { search = it }
            val query = search.trim()
            val id = client.state.id
            key(id, targets, query) {
                var rows by remember { mutableStateOf(if (query.isEmpty()) targets.rows else emptyList()) }
                var count by remember { mutableIntStateOf(if (query.isEmpty()) targets.count else 0) }
                var load by remember { mutableStateOf(query.isNotEmpty()) }
                LaunchedEffect(load, client.ready) {
                    if (!load || !client.ready) return@LaunchedEffect
                    if (rows.isEmpty()) delay(150)
                    val next = client.request("targets", "id" to id, "search" to query, "offset" to rows.size)
                    if (next != null) {
                        rows = (rows + next.array("rows").strings()).distinct()
                        count = next.getInt("count")
                    }
                    load = false
                }
                val matches = extra.filter { it.contains(query, true) || targetLabel(it).contains(query, true) } + rows
                if (!load && matches.isEmpty()) Caption(tr(R.string.no_results))
                LazyColumn(Modifier.fillMaxWidth().heightIn(max = 340.dp)) {
                    items(matches, key = { it }) { name ->
                        LiteMenuOption(targetLabel(name), name == value) { open = false; choose(name) }
                    }
                    if (load) item { LinearProgressIndicator(Modifier.fillMaxWidth()) }
                    else if (rows.size < count) item {
                        LiteTool({ load = true }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
                    }
                }
            }
        }
    }
}
