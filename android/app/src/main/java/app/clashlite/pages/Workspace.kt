package app.clashlite.pages

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.*
import app.clashlite.home.HomeHeader
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import app.clashlite.home.Home
import app.clashlite.home.homeGlow

internal enum class Tool(val title: Int, val icon: Int, val page: String) {
    Links(R.string.connections, R.drawable.ic_link_01, "Links"),
    Test(R.string.mobile_test, R.drawable.ic_activity, "Test"),
    Logs(R.string.logs, R.drawable.ic_code, "Logs"),
    Settings(R.string.settings, R.drawable.ic_settings_02, "Settings")
}

// 已停机时可以预选和按需测速。授权、启动和重载期间只能浏览。
internal fun Overview.canBrowseNodes(ready: Boolean) = ready && available && id.isNotBlank()

internal fun Overview.nodeActionBlock(ready: Boolean): Int? = when {
    !ready || !available -> R.string.mobile_service_start
    authorizing || phase == "starting" || (connected && phase != "running") -> R.string.mobile_connecting
    else -> null
}

// 导航和各页的可恢复状态由窗口持有。材质切换会替换页面宿主，不能重新读取启动页。
internal class WorkspaceState(
    val page: MutableState<Page>,
    val tool: MutableState<Tool?>,
    val saved: SaveableStateHolder
)

@Composable
internal fun rememberWorkspaceState(): WorkspaceState {
    val context = LocalContext.current
    val page = rememberSaveable { mutableStateOf(context.readStartupPage()) }
    val tool = rememberSaveable { mutableStateOf<Tool?>(null) }
    val saved = rememberSaveableStateHolder()
    return remember(page, tool, saved) { WorkspaceState(page, tool, saved) }
}

@Composable
internal fun Workspace(
    client: ServiceClient, navigation: WorkspaceState,
    share: IncomingShare?, clearShare: () -> Unit,
    showNodes: Boolean, clearNodes: () -> Unit,
    tileStart: Long, clearTile: () -> Unit, appearance: @Composable () -> Unit
) {
    // 迁移结束前不挂载空订阅库，也不执行磁贴在失败前留下的启动请求。
    if (client.state.migrating && !client.failure) {
        LaunchedEffect(tileStart) { if (tileStart != 0L) clearTile() }
        val retry = client.state.needsLegacyRetry && !client.legacyRetrying
        Box(Modifier.fillMaxSize().background(palette.background)
            .windowInsetsPadding(WindowInsets.safeDrawing).padding(24.dp), contentAlignment = Alignment.Center) {
            val hint = when {
                !retry -> R.string.legacy_import_reading
                client.state.maySkipHistory -> R.string.legacy_history_failed
                else -> R.string.legacy_import_failed
            }
            EmptyHint(tr(hint), Modifier.widthIn(max = 400.dp).verticalScroll(rememberScrollState())) {
                if (retry) {
                    LiteAction({ client.retryLegacy() }) { Text(tr(R.string.mobile_retry)) }
                    if (client.state.maySkipHistory) {
                        LiteTool({ client.retryLegacy(skipHistory = true) }, tone = Tone.Plain) {
                            Text(tr(R.string.legacy_current_only))
                        }
                    }
                } else LiteLoader(Modifier.size(24.dp), strokeWidth = 2.dp)
            }
        }
        return
    }
    val resources = LocalResources.current
    var page by navigation.page
    var tool by navigation.tool
    var menu by remember { mutableStateOf(false) }
    val focus = androidx.compose.ui.platform.LocalFocusManager.current
    val toggle = rememberVpnToggle(client)
    // 展开更多不切换页面，也不让后台停止当前页面的数据订阅。
    val go: (Page) -> Unit = { target ->
        focus.clearFocus()
        if (target == Page.More) menu = !menu else {
            menu = false
            tool = null
            page = target
            if (target != Page.Profiles) clearShare()
        }
    }
    val state = client.state
    var loaded by remember { mutableStateOf(false) }
    LaunchedEffect(client.ready) { if (client.ready) loaded = true }
    val current = tool
    val tab = if (current == null) page else Page.More
    BackHandler(current != null || page != Page.Home) {
        if (current != null) tool = null else go(Page.Home)
    }
    LaunchedEffect(share) { if (share != null) go(Page.Profiles) }
    LaunchedEffect(tileStart, client.ready, client.failure) {
        if (tileStart == 0L) return@LaunchedEffect
        if (client.failure || share != null) {
            clearTile()
            return@LaunchedEffect
        }
        if (!client.ready) return@LaunchedEffect
        clearTile()
        go(Page.Home)
        if (state.canStartFromTile(tileStart, android.os.SystemClock.elapsedRealtime())) toggle()
        else if (!state.connected) client.say(resources.getString(R.string.mobile_busy))
    }
    LaunchedEffect(showNodes, client.ready) {
        if (showNodes && client.ready) {
            go(Page.Nodes)
            clearNodes()
        }
    }
    val rustPage = when (tab) {
        Page.Home -> "Home"
        Page.Nodes -> "Proxy"
        Page.Profiles -> "Files"
        Page.Rules -> "Rules"
        Page.More -> current?.page ?: "Settings"
    }
    LaunchedEffect(client.ready, client.generation, rustPage, state.phase, state.id) {
        if (client.ready) client.request("open", "page" to rustPage)
    }
    val isHome = tab == Page.Home
    PageCanvas(
        insets = WindowInsets.systemBars.union(WindowInsets.displayCutout),
        isHome = isHome,
        modifier = if (isHome) Modifier.homeGlow(state.connected) else Modifier
    ) {
        DockFrame(tab, go, menu, menuContent = {
            MoreMenu(current, { menu = false }) {
                menu = false
                tool = it
            }
        }) { bottom ->
            // 键盘只压缩正文可用区域。悬浮导航留在窗口底部，由输入法自然盖住。
            BoxWithConstraints(Modifier.fillMaxSize().then(if (isHome) Modifier else Modifier.imePadding())) {
                val showBrand = tab == Page.Home && (maxHeight >= 460.dp || headerTaskVisible())
                Column(Modifier.fillMaxSize()) {
                    if (showBrand) HomeHeader()
                    if (client.failure || !loaded) {
                        if (tab != Page.Home) PageHeader(current?.title ?: tab.title)
                        PageBody {
                            EmptyHint(tr(if (client.failure) R.string.mobile_service_failed else R.string.mobile_service_start),
                                Modifier.weight(1f).padding(bottom = bottom)) {
                                if (client.failure) LiteAction(client::retry) { Text(tr(R.string.mobile_retry)) }
                                else LiteLoader(Modifier.size(24.dp), strokeWidth = 2.dp)
                            }
                        }
                    } else navigation.saved.SaveableStateProvider(current?.page ?: page.name) {
                        when (current) {
                            Tool.Settings -> Settings(client, bottom, appearance)
                            null -> when (page) {
                                Page.Home -> PageBody { Home(client, bottom, go, toggle) }
                                Page.Nodes -> Nodes(client, bottom, go)
                                Page.Profiles -> Profiles(client, bottom, share, clearShare)
                                Page.Rules -> Rules(client, bottom, go)
                                Page.More -> Unit
                            }
                            else -> {
                                PageHeader(current.title)
                                PageBody { Diagnostics(client, bottom, current) }
                            }
                        }
                    }
                }
            }
        }
    }
}

// 浮层独立接收返回键、点按外部和键盘焦点，不改变下方列表的位置。
@Composable
private fun MoreMenu(selected: Tool?, dismiss: () -> Unit, choose: (Tool) -> Unit) {
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val rail = useNavigationRail(maxWidth, maxHeight)
        val inset = ((maxWidth - DockWidth) / 2).coerceAtLeast(16.dp)
        val align = if (rail) Alignment.CenterStart else Alignment.BottomEnd
        val offset = with(androidx.compose.ui.platform.LocalDensity.current) {
            IntOffset(if (rail) 86.dp.roundToPx() else -inset.roundToPx(),
                if (rail) 0 else -(DockBottom + DockHeight + 10.dp).roundToPx())
        }
        val width = minOf(236.dp, maxWidth - if (rail) 106.dp else inset * 2)
        val height = (maxHeight - if (rail) 20.dp else 98.dp).coerceAtLeast(96.dp)
        val label = tr(R.string.mobile_more)
        if (glassComponents) {
            val commands = Tool.entries.map { item ->
                ActionItem(item.icon, tr(item.title), checked = item == selected) { choose(item) }
            }
            val anchor = if (rail) {
                // 4 行，各 48 dp，上下各有 6 dp 边距。高度不足时库内滚动。
                val top = ((maxHeight - 204.dp) / 2).coerceAtLeast(8.dp)
                Modifier.align(Alignment.TopStart).padding(start = 86.dp, top = top)
            } else Modifier.align(Alignment.BottomEnd)
                .padding(end = inset, bottom = DockHeight + DockBottom + 8.dp)
            GlassDockMenu(label, commands, dismiss, anchor.width(width).height(1.dp))
            return@BoxWithConstraints
        }
        androidx.compose.ui.window.Popup(
            alignment = align, offset = offset, onDismissRequest = dismiss,
            properties = androidx.compose.ui.window.PopupProperties(focusable = true)
        ) {
            val appear = remember { androidx.compose.animation.core.Animatable(0f) }
            LaunchedEffect(Unit) { appear.animateTo(1f, androidx.compose.animation.core.tween(170)) }
            Surface(
                Modifier.width(width).heightIn(max = height).semantics { paneTitle = label }.graphicsLayer {
                    transformOrigin = if (rail) TransformOrigin(0f, .5f) else TransformOrigin(1f, 1f)
                    alpha = appear.value
                    scaleX = .94f + .06f * appear.value
                    scaleY = scaleX
                },
                shape = panelShape, color = palette.surface,
                border = BorderStroke(1.dp, palette.outlineVariant)
            ) {
                Column(Modifier.verticalScroll(rememberScrollState()).padding(7.dp)) {
                    Tool.entries.forEach { item ->
                        val active = item == selected
                        Row(Modifier.fillMaxWidth().clip(controlShape)
                            .background(if (active) palette.primaryContainer else Color.Transparent)
                            .optionHover().clickable(role = Role.Button) { choose(item) }
                            .heightIn(min = 48.dp).padding(horizontal = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            Glyph(item.icon, size = 19.dp)
                            Text(tr(item.title), fontSize = 14.sp, fontWeight = FontWeight.Medium,
                                modifier = Modifier.weight(1f))
                            if (active) Glyph(R.drawable.ic_tick_02, size = 16.dp)
                        }
                    }
                }
            }
        }
    }
}

@Composable
internal fun NoProfile(bottom: Dp, go: (Page) -> Unit) {
    EmptyHint(tr(R.string.mobile_no_profile), Modifier.fillMaxSize().padding(bottom = bottom)) {
        LiteAction({ go(Page.Profiles) }, icon = R.drawable.ic_plus_sign) { Text(tr(R.string.import_title)) }
    }
}
