package app.clashlite.pages

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.ServiceClient
import app.clashlite.home.nodeDetails
import app.clashlite.ui.*
import java.util.Locale
import kotlinx.coroutines.delay

internal data class GroupFilter(
    val sorted: Boolean = false,
    val hideTimeouts: Boolean = false,
    val favoritesOnly: Boolean = false,
    val country: String? = null,
    val collapsed: Boolean = false
) {
    val filtering get() = sorted || hideTimeouts || favoritesOnly || country != null
}

internal enum class NodeCommand(val icon: Int, val title: Int) {
    Filters(R.drawable.ic_sliders_horizontal, R.string.node_group_menu),
    Chains(R.drawable.ic_link_01, R.string.overlay_nodes),
    Single(R.drawable.ic_list, R.string.mobile_single),
    Grid(R.drawable.ic_grid, R.string.mobile_grid),
    Editor(R.drawable.ic_pencil, R.string.editor_title)
}

internal fun nodeCommands(hasGroups: Boolean, columns: Boolean): List<NodeCommand> =
    if (hasGroups) listOf(NodeCommand.Filters, NodeCommand.Chains, if (columns) NodeCommand.Single else NodeCommand.Grid)
    else listOf(NodeCommand.Editor)

@Composable
internal fun NodeOverflow(
    client: ServiceClient, hasGroups: Boolean, columns: Boolean, filtering: Boolean,
    run: (NodeCommand) -> Unit
) {
    val state = client.state
    var open by remember(state.id, state.mode, hasGroups) { mutableStateOf(false) }
    val commands = remember(hasGroups, columns) { nodeCommands(hasGroups, columns) }
    ProviderAccess(client) { sources ->
        if (!hasGroups && sources == null) {
            IconTool(R.drawable.ic_pencil, tr(R.string.editor_title), enabled = !state.busy) {
                run(NodeCommand.Editor)
            }
            return@ProviderAccess
        }
        Box {
            IconTool(R.drawable.ic_more, tr(R.string.node_more_actions)) { open = true }
            if (filtering || sources?.problem == true) {
                Spacer(Modifier.align(Alignment.TopEnd).padding(top = 9.dp, end = 8.dp)
                    .size(5.dp).background(palette.iconInk, CircleShape))
            }
            LitePopupMenu(open, { open = false }, actions = true) {
                commands.forEach { command ->
                    val enabled = !state.busy || (command != NodeCommand.Chains && command != NodeCommand.Editor)
                    LiteMenuAction(command.icon, tr(command.title), enabled = enabled) {
                        open = false
                        run(command)
                    }
                }
                if (sources != null) {
                    LiteMenuDivider()
                    LiteMenuAction(R.drawable.ic_rss, tr(R.string.mobile_feeds_title)) {
                        open = false
                        sources.open()
                    }
                }
            }
        }
    }
}

internal fun displayRegion(code: String, locale: Locale): String =
    runCatching { Locale.Builder().setRegion(code).build().getDisplayCountry(locale) }
        .getOrNull()?.takeIf(String::isNotBlank) ?: code

internal fun regionOption(code: String, count: Int?, locale: Locale, unknown: String): String {
    val name = if (code.isEmpty()) unknown else displayRegion(code, locale)
    return if (count != null && count > 0) "$name · $count" else name
}

// 异步命令入队时内核还没有改变。等同一分组的回读结果，避免误报操作成功。
internal data class NodeChange(
    val group: String, val message: Int, val selected: String? = null,
    val favoriteCount: Int? = null, val restoreAuto: Boolean = false
) {
    fun matches(page: Members?, count: Int) = when {
        favoriteCount != null -> count == favoriteCount
        page?.group != group -> false
        restoreAuto -> page.automatic && !page.fixed
        else -> selected != null && page.acknowledges(selected)
    }
}

@Composable
internal fun NodeFeedback(client: ServiceClient, change: NodeChange?, page: Members?, clear: () -> Unit) {
    val context = LocalContext.current
    val count = client.state.favoriteCount
    LaunchedEffect(change, page?.group, page?.fixed, page?.fixedTarget, page?.current, count, client.state.saveFailed) {
        if (change == null) return@LaunchedEffect
        if (client.state.saveFailed) {
            clear()
        } else if (change.matches(page, count)) {
            if (change.selected != null && page?.usingFallback == true) {
                client.say(context.getString(R.string.node_pin_fallback))
            } else client.success(context.getString(change.message))
            clear()
        }
    }
    LaunchedEffect(change) {
        if (change == null) return@LaunchedEffect
        delay(5500)
        clear()
        client.problem(context.getString(R.string.mobile_timeout))
    }
}

@Composable
internal fun NodeFilters(
    client: ServiceClient, page: Members, filter: GroupFilter, update: (GroupFilter) -> Unit,
    restore: () -> Unit, manage: () -> Unit, editor: () -> Unit, close: () -> Unit
) {
    val context = LocalContext.current
    val locale = androidx.compose.ui.platform.LocalConfiguration.current.locales[0]
    LiteSheet(if (page.hasGroupChoice) page.group else tr(R.string.node_group_menu), close) {
        SettingRow(groupType(page.kind), page.current.takeIf(String::isNotBlank),
            R.drawable.ic_layers, detailLines = 1) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (page.fixed) LiteTool(restore) { Text(tr(R.string.node_unpin)) }
                if (!page.empty) PingButton(client, page.group)
            }
        }
        SettingDivider()
        Toggle(tr(R.string.sort), filter.sorted, icon = R.drawable.ic_sorting_05) { update(filter.copy(sorted = it)) }
        SettingDivider()
        Toggle(tr(R.string.hide), filter.hideTimeouts, icon = R.drawable.ic_eye_off) { update(filter.copy(hideTimeouts = it)) }
        SettingDivider()
        Toggle(tr(R.string.node_fav_only), filter.favoritesOnly, icon = R.drawable.ic_favorite) {
            update(filter.copy(favoritesOnly = it))
        }
        if (page.countries.any { it.isNotEmpty() } || filter.country != null) {
            SettingDivider()
            // 未知地区在共享内核中是空字符串，全部地区使用 null，不能共用一个选项。
            val other = tr(R.string.node_other_region)
            val codes = page.countries
            val countries = listOf(null) + codes
            val names = remember(codes, page.countryCounts, locale, other) {
                codes.map { regionOption(it, page.countryCounts[it], locale, other) }
            }
            SettingSelect(tr(R.string.node_country), listOf(tr(R.string.all)) + names,
                countries.indexOf(filter.country).coerceAtLeast(0),
                marks = countries.map { it?.let(ChoiceMark::Region) }) {
                update(filter.copy(country = countries[it]))
            }
        }
        if (filter.filtering) {
            SettingDivider()
            SheetAction(R.drawable.ic_refresh, tr(R.string.node_filter_clear)) {
                update(GroupFilter(collapsed = filter.collapsed))
            }
        }
        if (page.current.isNotBlank()) {
            SettingDivider()
            SheetAction(R.drawable.ic_copy, tr(R.string.node_copy_selected)) {
                close()
                copySensitiveText(context, client, page.current)
            }
        }
        SettingDivider()
        SheetAction(R.drawable.ic_layers, tr(if (page.editable) R.string.overlay_edit else R.string.overlay_groups),
            drillIn = true) { close(); manage() }
        SettingDivider()
        SheetAction(R.drawable.ic_pencil, tr(R.string.editor_title), drillIn = true) { close(); editor() }
        SettingDivider()
        SheetAction(if (filter.collapsed) R.drawable.ic_arrow_down_01 else R.drawable.ic_arrow_up_01,
            tr(if (filter.collapsed) R.string.node_expand else R.string.node_collapse)) {
            update(filter.copy(collapsed = !filter.collapsed))
            close()
        }
    }
}

@Composable
internal fun NodeActions(
    client: ServiceClient, page: Members, node: Server, close: () -> Unit,
    select: () -> Unit, addGroup: () -> Unit, favorite: () -> Unit
) {
    val profileId = client.state.id
    val context = LocalContext.current
    val locale = androidx.compose.ui.platform.LocalConfiguration.current.locales[0]
    var details by remember { mutableStateOf(false) }
    LiteSheet(if (details) tr(R.string.node_examine) else node.name, close) {
        if (details) {
            Text(node.name, Modifier.fillMaxWidth().padding(vertical = 12.dp))
            SettingDivider()
            SettingRow(tr(R.string.node_group), page.group) { StatusTag(groupType(page.kind)) }
            SettingDivider()
            SettingRow(tr(R.string.node_protocol)) { StatusTag(nodeDetails(node.kind, node.udp)) }
            if (node.region.isNotEmpty()) {
                SettingDivider()
                SettingRow(tr(R.string.node_country), displayRegion(node.region, locale)) {
                    RegionBadge(node.region, describe = false)
                }
            }
            SettingDivider()
            SettingRow(tr(R.string.node_latency)) {
                if (node.ms < 0) Caption(tr(R.string.node_untested)) else DelayLabel(node.ms)
            }
        } else {
            if (page.selectable && !node.selected) {
                SheetAction(R.drawable.ic_tick_02, tr(R.string.node_choose)) { close(); select() }
                SettingDivider()
            }
            if (!client.state.testing && !client.state.bandwidth && !client.state.busy &&
                (client.state.phase == "running" || node.endpoint)) {
                SheetAction(R.drawable.ic_flash, tr(R.string.ping)) {
                    close()
                    client.send("delay_node", "id" to profileId, "node" to node.name)
                }
                SettingDivider()
            }
            SheetAction(R.drawable.ic_favorite, tr(if (node.favorite) R.string.node_drop_fav else R.string.node_add_fav)) {
                close()
                favorite()
            }
            SettingDivider()
            SheetAction(R.drawable.ic_layers, tr(R.string.overlay_add_group), drillIn = true) { close(); addGroup() }
            SettingDivider()
            SheetAction(R.drawable.ic_copy, tr(R.string.node_copy)) {
                close()
                copySensitiveText(context, client, node.name)
            }
            SettingDivider()
            SheetAction(R.drawable.ic_server_stack_01, tr(R.string.node_examine), drillIn = true) { details = true }
        }
    }
}
