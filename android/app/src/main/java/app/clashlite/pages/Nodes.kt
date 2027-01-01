package app.clashlite.pages

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.lazy.staggeredgrid.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import androidx.core.content.edit
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.*
import androidx.compose.ui.semantics.*
import androidx.compose.ui.draw.clip
import app.clashlite.home.ModeChooser
import app.clashlite.home.nodeDetails

internal data class Server(val name: String, val kind: String, val ms: Int, val selected: Boolean,
    val region: String, val udp: Boolean, val favorite: Boolean = false, val endpoint: Boolean = true) {
    // 本地内核的健康检查也会记录超时。离线只保留确定测到的毫秒数。
    fun visibleDelay(live: Boolean): Int? = ms.takeIf { live || it > 0 }
}
internal data class Group(val name: String, val kind: String)
internal data class Members(
    val groups: List<Group>, val group: String, val current: String, val exit: String, val selectable: Boolean,
    val rows: List<Server>, val count: Int, val empty: Boolean,
    val fixed: Boolean = false, val countries: List<String> = emptyList(), val editable: Boolean = false,
    val revision: Long = 0, val fixedTarget: String = "",
    val countryCounts: Map<String, Int> = emptyMap(), val endpoints: Boolean = true
) {
    fun probeGroup(idle: Boolean) = group.takeUnless { empty || (idle && !endpoints) }.orEmpty()
    val kind get() = groups.firstOrNull { it.name == group }?.kind.orEmpty()
    val hasGroupChoice get() = groups.size > 1
    val automatic get() = kind == "URLTest" || kind == "Fallback"
    val usingFallback get() = automatic && fixed && fixedTarget.isNotEmpty() && fixedTarget != current
    fun acknowledges(name: String): Boolean = if (automatic) {
        fixed && fixedTarget.ifBlank { current } == name
    } else current == name
    fun sameChoice(node: Server) = if (usingFallback) node.name == fixedTarget else node.selected
}

// 只清理装饰性的地球前缀，不改变传给内核的原名，也不合并重名分组。
internal fun groupLabels(groups: List<Group>): List<String> {
    val labels = groups.map { group ->
        group.name.trim().replaceFirst(GlobePrefix, "").ifBlank { group.name }
    }
    val counts = labels.groupingBy { it }.eachCount()
    return labels.mapIndexed { index, label -> if (counts[label] == 1) label else groups[index].name }
}

private val GlobePrefix = Regex("^(?:(?:🌐|🌍|🌎|🌏)\uFE0F?\\s*)+")

@Composable
private fun GroupTabs(page: Members, onCanvas: Boolean, enabled: Boolean = true, choose: (String) -> Unit) {
    if (!page.hasGroupChoice) return
    val labels = remember(page.groups) { groupLabels(page.groups) }
    val selected = page.groups.indexOfFirst { it.name == page.group }.coerceAtLeast(0)
    ScrollableSegments(labels, selected, onCanvas = onCanvas, enabled = enabled, fitLabels = true) {
        if (it != selected) choose(page.groups[it].name)
    }
}

internal fun nodeActionNotice(state: Overview, ready: Boolean, selectable: Boolean, selected: Boolean): Int? =
    state.nodeActionBlock(ready) ?: when {
        state.busy -> R.string.mobile_busy
        !selectable -> R.string.mobile_auto_group
        selected -> R.string.mobile_same_node
        else -> null
    }

private fun Members.noticeFor(state: Overview, ready: Boolean, node: Server): Int? =
    nodeActionNotice(state, ready, selectable, sameChoice(node))?.let {
        if (it == R.string.mobile_same_node && usingFallback) R.string.node_pin_fallback else it
    }

internal fun Members.selectionMessage(state: Overview) = when {
    state.phase == "idle" -> R.string.mobile_node_preselected
    automatic -> R.string.node_pinned_hint
    else -> R.string.mobile_node_changed
}

internal fun currentExit(actual: String, groupExit: String): String = actual.ifBlank { groupExit }

@Composable
internal fun groupType(kind: String) = when (kind) {
    "Selector" -> tr(R.string.manual)
    "URLTest" -> tr(R.string.auto)
    "LoadBalance" -> tr(R.string.balance)
    "Fallback" -> tr(R.string.mobile_fallback)
    else -> kind
}

@Composable
internal fun Nodes(client: ServiceClient, bottom: Dp, go: (Page) -> Unit) {
    val state = client.state
    var search by rememberSaveable { mutableStateOf(false) }
    var text by rememberSaveable { mutableStateOf("") }
    val byGroup = remember(state.id) { mutableStateMapOf<String, GroupFilter>() }
    val context = LocalContext.current
    val resources = LocalResources.current
    val appearance = remember(context) { context.getSharedPreferences("appearance", Context.MODE_PRIVATE) }
    var columns by remember(appearance) { mutableStateOf(appearance.getBoolean("nodeColumns", true)) }
    var group by remember(state.id, state.mode) { mutableStateOf("") }
    val browse = state.canBrowseNodes(client.ready)
    val ready = browse && state.nodeActionBlock(client.ready) == null
    var data by remember(state.id, state.mode, state.phase, ready, client.generation) { mutableStateOf<Members?>(null) }
    val currentGroup = group.ifEmpty { data?.group.orEmpty() }
    val filter = byGroup[currentGroup].takeIf { ready } ?: GroupFilter()
    var pages by remember(state.id, currentGroup, filter, text) { mutableIntStateOf(1) }
    var options by remember(currentGroup, ready) { mutableStateOf(false) }
    var selectedName by remember(currentGroup, ready) { mutableStateOf<String?>(null) }
    var pending by remember(state.id, state.mode, ready) { mutableStateOf<NodeChange?>(null) }
    var editor by remember { mutableStateOf(false) }
    var overlays by remember(state.id) { mutableStateOf<OverlayStart?>(null) }
    val scroll = rememberLazyStaggeredGridState()
    val active = data
    fun closeSearch() { search = false; text = "" }
    BackHandler(search) { closeSearch() }
    LaunchedEffect(group, filter, text, state.id, state.mode) {
        scroll.scrollToItem(0)
    }
    val pager = remember(client.generation, browse, ready, state.phase, group, state.revision, state.favoriteCount,
        state.mode, state.id, text, filter) { MemberPager() }
    LaunchedEffect(pager, pages) {
        if (!browse) return@LaunchedEffect
        if (text.isNotEmpty()) delay(140)
        val next = readMembers(client, group, text, pages, filter.sorted, filter.hideTimeouts,
            favoritesOnly = filter.favoritesOnly, country = filter.country, pager = pager) ?: return@LaunchedEffect
        if (group.isNotEmpty() && group != next.group) group = next.group
        if (filter.country != null && filter.country !in next.countries) {
            byGroup[next.group] = filter.copy(country = null)
        }
        data = next
    }
    if (editor) NodeEditor(client) { editor = false }
    NodeFeedback(client, pending, active) { pending = null }
    overlays?.let { OverlaySheet(client, it) { overlays = null } }
    val hasGroups = browse && active != null && active.groups.isNotEmpty()
    PageHeader(Page.Nodes) {
        if (hasGroups) {
            IconTool(if (search) R.drawable.ic_cancel_01 else R.drawable.ic_search_01,
                tr(if (search) R.string.cancel else R.string.search)) {
                if (search) closeSearch() else {
                    if (filter.collapsed) byGroup[currentGroup] = filter.copy(collapsed = false)
                    search = true
                }
            }
            if (ready) PingButton(client, active.probeGroup(state.phase == "idle"))
        }
        if (ready && state.id.isNotEmpty()) {
            NodeOverflow(client, hasGroups, columns, filter.filtering) { command ->
                when (command) {
                    NodeCommand.Filters -> options = true
                    NodeCommand.Chains -> overlays = OverlayStart(OverlaySection.Chain)
                    NodeCommand.Single, NodeCommand.Grid -> {
                        columns = command == NodeCommand.Grid
                        appearance.edit { putBoolean("nodeColumns", columns) }
                    }
                    NodeCommand.Editor -> editor = true
                }
            }
        }
    }
    PageBody {
        when {
            state.id.isEmpty() -> NoProfile(bottom, go)
            !browse -> EmptyHint(tr(R.string.mobile_service_start), Modifier.fillMaxSize().padding(bottom = bottom))
            active == null || active.groups.isEmpty() -> {
                if (ready && state.phase == "running") ModeChooser(client)
                EmptyHint(tr(when {
                    active == null -> R.string.mobile_loading
                    state.phase == "running" -> R.string.mobile_no_node
                    else -> R.string.mobile_preview_empty
                }), Modifier.fillMaxSize().padding(bottom = bottom)) {
                    // refresh 可启动本地内核，离线预览不能调用。
                    if (ready && state.phase == "running") LiteTool({ client.send("refresh") }) { Text(tr(R.string.refresh)) }
                }
            }
            else -> {
                fun actionAllowed(): Boolean {
                    val why = client.state.nodeActionBlock(client.ready)
                    if (why == null && !client.state.busy && client.state.id == state.id &&
                        active.group == currentGroup && pending == null) return true
                    client.say(resources.getString(why ?: R.string.mobile_busy))
                    return false
                }
                fun select(node: Server) {
                    if (!actionAllowed()) return
                    val notice = active.noticeFor(client.state, client.ready, node)
                    if (notice != null) client.say(resources.getString(notice))
                    else client.send("select", "id" to state.id, "group" to active.group, "node" to node.name) {
                        pending = NodeChange(active.group, active.selectionMessage(state), selected = node.name)
                    }
                }
                fun restore() {
                    if (!actionAllowed()) return
                    options = false
                    client.send("unpin", "id" to state.id, "group" to active.group) {
                        pending = NodeChange(active.group, R.string.node_unpinned, restoreAuto = true)
                    }
                }
                if (options) NodeFilters(client, active, filter, { byGroup[active.group] = it }, ::restore,
                    { overlays = OverlayStart(OverlaySection.Group, editGroup = active.group.takeIf { active.editable }) },
                    { editor = true }
                ) { options = false }
                val target = selectedName?.let { name -> active.rows.find { it.name == name } }
                if (target != null) NodeActions(client, active, target, { selectedName = null }, { select(target) },
                    { overlays = OverlayStart(OverlaySection.Group, seed = target.name) }) {
                    if (actionAllowed()) {
                        val enable = !target.favorite
                        client.send("favorite", "id" to state.id, "group" to active.group,
                            "node" to target.name, "enabled" to enable) {
                            pending = NodeChange(active.group,
                                if (enable) R.string.node_added_fav else R.string.node_dropped_fav,
                                favoriteCount = state.favoriteCount + if (enable) 1 else -1)
                        }
                    }
                }
                Column(Modifier.fillMaxSize().padding(bottom = bottom)) {
                    val lanes = if (columns) 2 else 1
                    // 同屏测速图标尺寸和颜色相同，复用一个矢量绘制缓存。卡片不订阅每秒更新的网速。
                    val actions = if (ready && active.group == currentGroup) {
                        val flash = glyphPainter(R.drawable.ic_flash)
                        val canPing = !state.testing && !state.bandwidth && !state.busy
                        remember(flash, state.id, state.testingNode, canPing, state.phase) {
                            NodeCardActions(flash, state.id, state.testingNode, canPing, state.phase == "idle")
                        }
                    } else null
                    val more = active.count > active.rows.size
                    val showBar = search || active.hasGroupChoice || (ready && active.fixed)
                    FloatingList(scroll, Modifier.weight(1f), floatingTabs = active.hasGroupChoice && !search,
                        floatingBar = if (!showBar) null else ({
                        if (search || active.hasGroupChoice) {
                            Spacer(Modifier.height(6.dp))
                            if (search) LiteField(text, tr(R.string.search), search = true, onCanvas = true) { text = it }
                            else GroupTabs(active, onCanvas = true, enabled = pending == null) { group = it }
                        }
                        if (ready && active.fixed) {
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                if (active.usingFallback) PinFallbackLabel(active, Modifier.weight(1f))
                                else Box(Modifier.weight(1f)) { Caption(tr(R.string.node_pinned)) }
                                Spacer(Modifier.width(8.dp))
                                LiteTool(::restore, enabled = !state.busy && pending == null) { Text(tr(R.string.node_unpin)) }
                            }
                        }
                    }), fadeTop = true) { edge, inset ->
                        val top = if (showBar) inset else 12.dp
                        if (filter.collapsed) Box(Modifier.fillMaxSize().padding(top = top), contentAlignment = Alignment.TopCenter) {
                            LiteTool({ byGroup[active.group] = filter.copy(collapsed = false) }, icon = R.drawable.ic_arrow_down_01) {
                                Text(tr(R.string.node_expand))
                            }
                        } else if (active.rows.isEmpty()) EmptyHint(tr(when {
                            !active.empty -> R.string.mobile_none
                            state.phase == "running" -> R.string.mobile_group_empty
                            else -> R.string.mobile_preview_empty
                        }),
                            Modifier.fillMaxSize().padding(top = top))
                        else LazyVerticalStaggeredGrid(StaggeredGridCells.Fixed(lanes),
                            edge.fillMaxSize().scrollBar(scroll, lanes, more),
                            state = scroll, verticalItemSpacing = 9.dp,
                            horizontalArrangement = Arrangement.spacedBy(9.dp), contentPadding = PaddingValues(top = top, bottom = 8.dp)) {
                            items(active.rows, key = Server::name) { item ->
                                NodeCard(client, item, columns, actions,
                                    { select(item) }, { selectedName = item.name })
                            }
                            if (more) item(key = 0, span = StaggeredGridItemSpan.FullLine, contentType = "more") {
                                LiteTool({ pages++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
                            }
                        }
                    }
                    HorizontalDivider(color = palette.outlineVariant)
                    Row(Modifier.padding(top = 10.dp).heightIn(min = 28.dp), verticalAlignment = Alignment.CenterVertically) {
                        Caption(tr(if (state.phase == "idle") R.string.mobile_preselection else R.string.mobile_current))
                        Spacer(Modifier.width(8.dp))
                        val exit = when {
                            !ready -> ""
                            state.phase == "idle" -> active.current
                            else -> currentExit(state.node, active.exit)
                        }
                        val code = if (state.node.isNotBlank() && state.node == exit) state.region
                            else active.rows.firstOrNull { it.name == exit }?.region.orEmpty()
                        if (exit.isNotEmpty() && flagResource(code) != null) {
                            RegionBadge(code, 17.dp)
                            Spacer(Modifier.width(5.dp))
                        }
                        Text(flaggedNodeLabel(exit, code).ifBlank {
                            tr(when {
                                !ready -> R.string.off
                                state.phase == "idle" && active.selectable && !active.empty -> R.string.mobile_not_set
                                active.selectable || active.empty -> R.string.mobile_no_exit
                                else -> R.string.mobile_auto_exit
                            })
                        },
                            Modifier.weight(1f), color = if (exit.isNotBlank()) palette.onPrimaryContainer else palette.onSurfaceVariant,
                            fontWeight = FontWeight.SemiBold, maxLines = 1, fontSize = 13.sp, overflow = TextOverflow.Ellipsis)
                        Spacer(Modifier.width(8.dp))
                        Caption("${active.rows.size}/${active.count}")
                    }
                }
            }
        }
    }
}

@Composable
internal fun PingButton(client: ServiceClient, group: String, node: String? = null) {
    val resources = LocalResources.current
    val id = client.state.id
    val testing = client.state.testing
    val enabled = client.ready && !client.state.bandwidth && (testing || (!client.state.busy && group.isNotEmpty()))
    val label = tr(if (testing) R.string.cancel else R.string.ping)
    IconTool(R.drawable.ic_flash, label, enabled, loading = testing) {
        val notice = client.state.nodeActionBlock(client.ready)
        when {
            client.state.testing -> client.send("cancel_delay", "id" to id)
            notice != null -> client.say(resources.getString(notice))
            node != null -> client.send("delay_node", "id" to id, "node" to node)
            else -> client.send("delay", "id" to id, "group" to group)
        }
    }
}

@Composable
private fun NodeName(node: Server, modifier: Modifier = Modifier) {
    NodeLabel(flaggedNodeLabel(node.name, node.region), nodeDetails(groupType(node.kind), node.udp),
        modifier, node.selected, node.favorite, maxLines = 1)
}

// 节点卡片、分组和代理链沿用同一套标题和辅助行，避免继承正文的额外字距。
@Composable
internal fun NodeLabel(
    name: String, detail: String, modifier: Modifier = Modifier, selected: Boolean = false,
    favorite: Boolean = false, maxLines: Int = 2, detailLines: Int = 1
) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(1.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (favorite) {
                Glyph(R.drawable.ic_favorite, tr(R.string.node_flags), 14.dp)
                Spacer(Modifier.width(4.dp))
            }
            Text(name, fontSize = 14.sp, lineHeight = 19.sp, letterSpacing = 0.sp,
                color = if (selected) palette.onPrimaryContainer else palette.onSurface,
                fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                maxLines = maxLines, overflow = TextOverflow.Ellipsis)
        }
        if (detail.isNotBlank()) Text(detail, color = palette.onSurfaceVariant, fontSize = 11.5.sp,
            letterSpacing = 0.sp, fontWeight = FontWeight.Normal, lineHeight = 15.sp,
            maxLines = detailLines, overflow = TextOverflow.Ellipsis)
    }
}

private val nodeCardShape = androidx.compose.foundation.shape.RoundedCornerShape(18.dp)

private class NodeCardActions(
    val flash: Painter, val profile: String, val testingNode: String, val canPing: Boolean, val idle: Boolean
)

@Composable
private fun NodeCard(
    client: ServiceClient, node: Server, compact: Boolean, actions: NodeCardActions?,
    select: () -> Unit, menu: () -> Unit
) {
    val resources = LocalResources.current
    val shape = nodeCardShape
    val bg = if (node.selected) palette.primaryContainer else palette.surface
    val speed: @Composable RowScope.() -> Unit = {
        if (actions == null || (actions.idle && !node.endpoint)) {
            Box(Modifier.heightIn(min = 38.dp), contentAlignment = Alignment.Center) {
                node.visibleDelay(live = false)?.let { DelayLabel(it) }
            }
        } else Row(Modifier.widthIn(min = 40.dp).clip(controlShape).clickable(
            enabled = actions.canPing, role = Role.Button,
            onClickLabel = tr(R.string.ping)
        ) {
            val notice = client.state.nodeActionBlock(client.ready)
            if (notice != null) client.say(resources.getString(notice))
            else client.send("delay_node", "id" to actions.profile, "node" to node.name)
        }
            .heightIn(min = 38.dp).padding(horizontal = 4.dp),
            horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
            when {
                actions.testingNode == node.name -> LiteLoader(
                    Modifier.padding(horizontal = 5.dp).size(16.dp), strokeWidth = 2.dp)
                node.ms < 0 -> DrawGlyph(actions.flash, tr(R.string.ping), 17.dp)
                else -> DelayLabel(node.ms)
            }
        }
    }
    val interaction = if (actions != null) Modifier.semantics { selected = node.selected }
        .optionHover(clipContent = false).combinedClickable(role = Role.Button, onClick = select,
            onLongClickLabel = tr(R.string.node_actions), onLongClick = menu)
    else Modifier.semantics { disabled() }
    NodePanel(node.selected, shape, bg, interaction,
        PaddingValues(horizontal = if (compact) 12.dp else 14.dp, vertical = if (compact) 7.dp else 13.dp)) {
        if (compact) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween) {
                RegionBadge(node.region)
                speed()
            }
            NodeName(node, Modifier.padding(top = 2.dp, bottom = 4.dp))
        } else {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                RegionBadge(node.region)
                NodeName(node, Modifier.weight(1f))
                speed()
            }
        }
    }
}

@Composable
fun DelayLabel(ms: Int) {
    Text(
        if (ms < 0) "—" else if (ms > 0) "$ms ms" else tr(R.string.timeout),
        fontSize = 13.sp,
        lineHeight = 18.sp,
        fontWeight = if (ms > 0) FontWeight.SemiBold else FontWeight.Medium,
        color = palette.latencyColor(ms),
        maxLines = 1,
        style = LocalTextStyle.current.copy(fontFeatureSettings = "tnum")
    )
}

@Composable
private fun PinFallbackLabel(page: Members, modifier: Modifier) {
    val description = tr(R.string.node_pin_targets, page.fixedTarget, page.current)
    Row(modifier.clearAndSetSemantics { contentDescription = description },
        horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(tr(R.string.node_pinned) + " " + page.fixedTarget, Modifier.weight(1f),
            style = MaterialTheme.typography.labelMedium, color = palette.onSurfaceVariant,
            maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(tr(R.string.mobile_current) + " " + page.current, Modifier.weight(1f),
            style = MaterialTheme.typography.labelMedium, color = palette.onPrimaryContainer,
            maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
internal fun QuickNodes(client: ServiceClient, close: () -> Unit) {
    val state = client.state
    var query by remember { mutableStateOf("") }
    val browse = state.canBrowseNodes(client.ready)
    val ready = browse && state.nodeActionBlock(client.ready) == null
    // 分组顺序由 Rust 统一提供，首页与节点页始终使用相同的默认分组。
    var group by remember(state.id, state.mode) { mutableStateOf("") }
    var target by remember(state.id, state.mode, group, ready) { mutableStateOf<String?>(null) }
    var data by remember(group, state.id, state.mode, state.phase, ready, client.generation) { mutableStateOf<Members?>(null) }
    var pages by remember(group, query) { mutableIntStateOf(1) }
    val scroll = rememberLazyListState()
    val resources = LocalResources.current
    LaunchedEffect(group, query) { scroll.scrollToItem(0) }
    val pager = remember(client.generation, client.ready, state.phase, state.id, state.mode, state.revision,
        state.testing, ready, group, query) { MemberPager() }
    LaunchedEffect(pager, pages) {
        if (!browse || (ready && state.phase == "running" && state.mode == "direct")) return@LaunchedEffect
        if (query.isNotBlank()) delay(140)
        data = readMembers(client, group, query, pages, pinned = true, pager = pager) ?: return@LaunchedEffect
    }
    // 接受请求和收到确认快照的顺序不固定，只有收到选中结果才反馈成功。
    LaunchedEffect(target, data?.current, data?.fixed, data?.fixedTarget, state.saveFailed) {
        val requested = target ?: return@LaunchedEffect
        val page = data ?: return@LaunchedEffect
        if (state.saveFailed) target = null
        else if (page.acknowledges(requested)) {
            if (page.usingFallback) client.say(resources.getString(R.string.node_pin_fallback))
            else client.success(resources.getString(page.selectionMessage(state)))
            close()
        }
    }
    LaunchedEffect(target) {
        if (target == null) return@LaunchedEffect
        delay(5500)
        target = null
        client.problem(resources.getString(R.string.mobile_timeout))
    }
    val page = data
    FloatingPicker(tr(R.string.zen_close_picker), close) {
        if (!browse) return@FloatingPicker
        if (ready && state.phase == "running" && state.mode == "direct") {
            ModeChooser(client)
            return@FloatingPicker
        }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Box(Modifier.weight(1f)) {
                LiteField(query, tr(R.string.zen_find_node), search = true) { query = it }
            }
            if (ready) PingButton(client, page?.probeGroup(state.phase == "idle").orEmpty())
        }
        if (page == null || page.groups.isEmpty()) {
            EmptyHint(tr(when {
                page == null -> R.string.mobile_loading
                state.phase == "running" -> R.string.mobile_no_node
                else -> R.string.mobile_preview_empty
            }))
            return@FloatingPicker
        }
        val showBar = page.hasGroupChoice || (ready && page.usingFallback)
        FloatingList(scroll, Modifier.weight(1f, fill = false), canvas = palette.surface,
            floatingBar = if (!showBar) null else ({
                if (page.hasGroupChoice) {
                    GroupTabs(page, onCanvas = false, enabled = target == null) { group = it }
                }
                if (ready && page.usingFallback) PinFallbackLabel(page, Modifier.fillMaxWidth())
            }), fadeTop = true) { edge, top ->
            if (page.rows.isEmpty()) {
                EmptyHint(tr(when {
                    !page.empty -> R.string.mobile_none
                    state.phase == "running" -> R.string.mobile_group_empty
                    else -> R.string.mobile_preview_empty
                }),
                    Modifier.padding(top = top))
                return@FloatingList
            }
            LazyColumn(edge.fillMaxWidth().scrollBar(scroll), state = scroll,
                contentPadding = PaddingValues(top = top), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                items(page.rows, key = Server::name) { node ->
                    // 和节点页共用点击反馈，负载均衡只提示自动调度，不发送切换命令。
                    val enabled = ready && target == null
                    Row(Modifier.fillMaxWidth().clip(androidx.compose.foundation.shape.RoundedCornerShape(12.dp))
                        .background(if (node.selected) palette.primaryContainer else palette.surface)
                        .then(if (enabled) Modifier.semantics { selected = node.selected }.optionHover()
                            .clickable(role = Role.Button) {
                                val notice = page.noticeFor(client.state, client.ready, node)
                                if (notice != null) client.say(resources.getString(notice))
                                else client.send("select", "id" to state.id, "group" to page.group, "node" to node.name) {
                                    target = node.name
                                }
                            } else Modifier.semantics { disabled() })
                        .heightIn(min = 46.dp).padding(vertical = 6.dp, horizontal = 12.dp),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        RegionBadge(node.region)
                        NodeName(node, Modifier.weight(1f))
                        if (target == node.name) LiteLoader(Modifier.size(15.dp), strokeWidth = 2.dp)
                        else node.visibleDelay(ready && (state.phase == "running" || node.endpoint))?.let { DelayLabel(it) }
                    }
                }
                if (page.rows.size < page.count) item(0) {
                    LiteTool({ pages++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
                }
            }
        }
    }
}
