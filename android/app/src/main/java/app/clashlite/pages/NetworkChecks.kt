package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.home.binaryBytesLabel
import app.clashlite.ui.*

@Composable
private fun CheckRow(row: SiteCheck, enabled: Boolean, test: () -> Unit) {
    SettingRow(row.name, row.error.takeIf(String::isNotBlank), open = test.takeIf { enabled },
        mark = if (row.media) null else probeMark(row.host)) {
        Row(verticalAlignment = androidx.compose.ui.Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            when {
                row.busy -> Unit
                row.label.isNotEmpty() -> ValueTag(row.label, if (row.failed) TagTone.Pending else TagTone.Muted)
                row.code >= 400 -> Caption("HTTP ${row.code}", palette.error)
                row.error.isNotBlank() -> Caption(tr(R.string.probe_unavailable), palette.error)
                row.ms > 0 -> DelayLabel(row.ms)
            }
            IconTool(R.drawable.ic_flash, tr(R.string.probe_check, row.name),
                enabled = enabled, compact = true, loading = row.busy, onClick = test)
        }
    }
}

@Composable
internal fun SiteChecks(client: ServiceClient, tools: NetworkTools) {
    val status = tools.checks
    val rows = tools.rows.filterNot { it.media }
    val running = tools.checking
    val available = tools.routeReady && status?.optBoolean("available") == true
    val canChoose = client.ready && !tools.loading && !client.state.bandwidth && !running
    val enabled = canChoose && available
    SectionPanel(R.drawable.ic_globe_02, tr(R.string.probe_sites), action = {
        if (running) LiteTool(tools::cancelChecks, enabled = !tools.loading) { Text(tr(R.string.cancel)) }
        else Row(verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
            val failed = rows.retryIds()
            if (failed.isNotEmpty()) IconTool(R.drawable.ic_refresh, tr(R.string.probe_again),
                enabled = enabled, compact = true) { tools.check(failed) }
            LiteTool({ tools.check(rows.map(SiteCheck::index)) }, enabled = enabled) { Text(tr(R.string.probe_all)) }
        }
    }) {
        val automatic = if (tools.route == SiteRoute.Auto && available) {
            val viaProxy = status?.optBoolean("proxy") == true
            tr(R.string.probe_auto_route, tr(if (viaProxy) R.string.probe_local else R.string.direct))
        } else null
        val unavailable = when {
            !tools.routeReady || available -> null
            tools.route == SiteRoute.Proxy && (client.state.phase != "running" || client.state.port <= 0) ->
                tr(R.string.probe_need_core)
            else -> tr(R.string.probe_no_network)
        }
        SettingSelect(tr(R.string.probe_route), listOf(tr(R.string.probe_follow), tr(R.string.direct),
            tr(R.string.probe_proxy)), tools.route.ordinal, enabled = canChoose,
            detail = unavailable, selectedText = automatic) { tools.chooseRoute(SiteRoute.entries[it]) }
        if (running && tools.rows.none { it.busy }) Caption(tr(R.string.probe_break))
        rows.forEach { row ->
            SettingDivider()
            CheckRow(row, enabled) { tools.check(listOf(row.index)) }
        }
    }
}

@Composable
internal fun MediaChecks(client: ServiceClient, tools: NetworkTools) {
    val available = tools.checks?.optBoolean("media") == true
    SectionPanel(R.drawable.ic_activity, tr(R.string.probe_media)) {
        if (available) {
            val enabled = client.ready && tools.routeReady && !tools.loading && !tools.checking && !client.state.bandwidth
            tools.rows.filter { it.media }.forEachIndexed { i, row ->
                if (i > 0) SettingDivider()
                CheckRow(row, enabled) { tools.check(listOf(row.index)) }
            }
        } else Caption(tr(R.string.probe_need_core))
    }
}

@Composable
internal fun BandwidthPanel(client: ServiceClient, tools: NetworkTools) {
    val state = client.state
    val data = tools.bandwidth ?: return
    if (!state.ownsDownload(data.text("active"), data.optLong("core_generation"),
            data.text("group"), data.text("mode"))) return
    val group = state.group
    val key = data.text("key")
    val running = state.bandwidth || data.optBoolean("running")
    val enabled = client.ready && !state.testing && !state.busy && !tools.loading && !tools.checking && key.isNotBlank()
    var auto by remember(key, state.node, tools.network) { mutableStateOf(false) }
    var asking by remember(key, state.node, tools.network) { mutableStateOf(false) }
    val rows = data.array("rows").objects()
    SectionPanel(R.drawable.ic_flash, tr(R.string.probe_bandwidth), action = {
        if (running) LiteTool(tools::cancelSpeed, enabled = client.ready && !tools.loading) { Text(tr(R.string.cancel)) }
        else LiteTool({ asking = true }, enabled = enabled) { Text(tr(R.string.probe_action)) }
    }) {
        if (running) LinearProgressIndicator(Modifier.fillMaxWidth())
        SettingRow(group) { ValueTag(quantityText(R.plurals.mobile_count, data.optInt("members"))) }
        if (data.text("message").isNotBlank()) Caption(data.text("message"))
        val from = data.optInt("offset")
        val total = data.optInt("count")
        if (!running && rows.isNotEmpty() && (from > 0 || rows.size < total)) {
            val current = tools.page
            val active = from == current.offset && !tools.loading && client.ready
            SettingDivider()
            Row(Modifier.fillMaxWidth(), verticalAlignment = androidx.compose.ui.Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween) {
                LiteTool({ tools.page = current.previous() }, enabled = active && from > 0) {
                    Text(tr(R.string.mobile_prev_page))
                }
                Caption("${from + 1}–${from + rows.size} / $total")
                LiteTool({ tools.page = current.next(rows.size, total) }, enabled = active && from + rows.size < total) {
                    Text(tr(R.string.mobile_next_page))
                }
            }
        }
        rows.forEach { row ->
            SettingDivider()
            SettingRow(row.text("node")) {
                val rate = row.optLong("rate")
                val ink = palette.bandwidthColor(rate)
                StatusTag(if (rate > 0) row.text("label") else tr(R.string.probe_unavailable), ink, ink.copy(alpha = .08f))
            }
        }
    }
    if (asking) LiteDialog(tr(R.string.probe_bandwidth), { asking = false }, secure = true) {
        Text(group)
        Caption(tr(R.string.probe_limit, binaryBytesLabel(data.optLong("estimate"))))
        if (data.optBoolean("selectable")) Toggle(tr(R.string.probe_best), auto) { auto = it }
        Caption(tr(if (auto) R.string.probe_bandwidth_alert else R.string.probe_keep))
        DialogFooter {
            DialogAction({ asking = false }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            DialogAction({ asking = false; tools.speed(group, key, auto) }, enabled = enabled && !running) {
                Text(tr(R.string.probe_start))
            }
        }
    }
}
