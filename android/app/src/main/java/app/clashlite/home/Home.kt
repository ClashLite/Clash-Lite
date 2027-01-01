package app.clashlite.home

import androidx.activity.compose.BackHandler
import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.pages.*
import app.clashlite.ui.*
import kotlinx.coroutines.delay
import java.util.Locale

@Composable
internal fun HomeHeader() {
    if (headerTaskVisible()) {
        PageHeader(Page.Home)
        return
    }
    Row(Modifier.pageHeaderInsets().fillMaxWidth().heightIn(min = 52.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(9.dp)) {
        BrandMark()
        Text("Clash Lite", Modifier.semantics { heading() }, fontSize = 16.5.sp,
            fontWeight = FontWeight.SemiBold, letterSpacing = (-.3).sp)
    }
}

internal fun connectionDuration(started: Long, now: Long): String {
    val seconds = if (started > 0 && now >= started) now - started else 0L
    return String.format(Locale.ROOT, "%02d:%02d:%02d", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

// 只刷新计时文字，重新打开界面时仍使用后台记录的连接时间。
@Composable
private fun ConnectionStatus(state: Overview, client: ServiceClient) {
    val started = if (state.connected) state.started else 0L
    val epoch = client.generation
    val label by produceState(connectionDuration(started, System.currentTimeMillis() / 1000), started, client.ready, epoch) {
        do {
            val now = System.currentTimeMillis()
            value = connectionDuration(started, now / 1000)
            if (!client.ready || client.generation != epoch || started <= 0L) break
            delay(1000L - now % 1000)
        } while (true)
    }
    val status = tr(when {
        state.authorizing || state.phase == "starting" -> R.string.mobile_connecting
        state.connected -> R.string.connected
        else -> R.string.off
    })
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(status, color = if (state.connected) palette.tertiary else palette.onSurfaceVariant,
            fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold)
        Caption("·")
        Text(label, fontFamily = FontFamily.Monospace, fontSize = 12.5.sp,
            lineHeight = 18.sp, color = palette.onSurfaceVariant, maxLines = 1)
    }
}

// 已连接时保留电源外观。重绑完成前的点击由 rememberVpnToggle 拦截，不发送命令。
internal fun Overview.powerAvailable(ready: Boolean) = connected || (ready && canRequestVpn)

@Composable
internal fun Home(client: ServiceClient, bottom: Dp, go: (Page) -> Unit, toggle: () -> Unit) {
    val state = client.state
    if (state.id.isEmpty() && !state.connected) {
        Box(Modifier.fillMaxSize().padding(bottom = bottom), contentAlignment = Alignment.Center) {
            Column(Modifier.verticalScroll(rememberScrollState()), horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Image(painterResource(if (palette.isDark) R.drawable.home_sleep_dark else R.drawable.home_sleep_light),
                    null, Modifier.size(178.dp, 78.dp))
                LiteAction({ go(Page.Profiles) }, icon = if (state.count == 0) R.drawable.ic_plus_sign else null) {
                    Text(tr(if (state.count == 0) R.string.zen_add_profile else R.string.zen_choose_profile))
                }
            }
        }
        return
    }
    val browse = state.canBrowseNodes(client.ready)
    var expanded by remember(state.id, state.mode, browse) { mutableStateOf(false) }
    var traffic by remember { mutableStateOf(false) }
    BackHandler(expanded) { expanded = false }
    // 电源与定位点只在可见的首页共用一条动画，绘制阶段读取，不重组正文。
    var foreground by remember { mutableStateOf(false) }
    StartedEffect(Unit) {
        foreground = true
        val stop = { foreground = false }
        stop
    }
    val exit = rememberExit(client, foreground)
    val motionActive = client.ready && foreground && !expanded && !traffic && LocalWindowInfo.current.isWindowFocused
    val pulse = if (state.connected && motionActive) {
        produceState(0f) { repeatHomeMotion(3400) { value = it } }
    } else null
    val available = state.powerAvailable(client.ready)
    BoxWithConstraints(Modifier.fillMaxSize().padding(bottom = bottom), contentAlignment = Alignment.Center) {
        val width = maxWidth
        val stage = homeStageHeight(maxHeight)
        Box(Modifier.width(width).fillMaxHeight()) {
            BoxWithConstraints(Modifier.fillMaxWidth().height(stage), contentAlignment = Alignment.Center) {
                val compact = maxHeight < 390.dp
                val narrow = maxHeight < 218.dp
                val edge = if (compact) ((maxHeight - 149.dp) * 2.2f).coerceIn(116.dp, 245.dp)
                    else minOf(width, 340.dp, (maxHeight * .66f).coerceAtLeast(194.dp))
                val orb = (maxHeight * .33f).coerceIn(104.dp, 170.dp)
                val gap = if (compact) 6.dp else (maxHeight * .035f).coerceIn(8.dp, 18.dp)
                // 在地图下和内容底部等量留白，只上移星图，不移动网速与电源。
                val lift = homeMapLift(maxHeight)
                Column(Modifier.verticalScroll(rememberScrollState()).padding(top = 3.dp, bottom = 3.dp + lift),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(gap)) {
                    ExitDetails(state, exit, edge, compact, narrow, lift, pulse, motionActive)
                    if (compact) {
                        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp),
                            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                                SpeedReadout(client, compact = true) { traffic = true }
                            }
                            Power(state.connected, 50.dp, available, pulse, large = false, toggle = toggle)
                        }
                        ConnectionStatus(state, client)
                    } else {
                        SpeedReadout(client, compact = false) { traffic = true }
                        Column(horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Power(state.connected, orb, available, pulse, large = true, toggle = toggle)
                            ConnectionStatus(state, client)
                        }
                    }
                }
            }
            // 正文尺寸固定，只有浮窗、节点胶囊和悬浮导航栏随输入法上移。
            val dismiss = { expanded = false }
            if (expanded) {
                Spacer(Modifier.matchParentSize().clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null, onClickLabel = tr(R.string.cancel), onClick = dismiss))
            }
            BoxWithConstraints(Modifier.matchParentSize().imePadding(), contentAlignment = Alignment.BottomCenter) {
                val picker = remember { MutableTransitionState(false) }
                picker.targetState = expanded
                val showStrip = (!picker.currentState && !expanded) || enoughRoomForNodeStrip(maxHeight)
                val limit = pickerHeight(stage)
                Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
                    androidx.compose.animation.AnimatedVisibility(picker,
                        modifier = Modifier.weight(1f, fill = false).clipToBounds(),
                        enter = slideInVertically(tween(200)) { it },
                        exit = slideOutVertically(tween(165, easing = FastOutLinearInEasing)) { it }) {
                        Box(Modifier.heightIn(max = limit)) {
                            QuickNodes(client, dismiss)
                        }
                    }
                    if (showStrip) {
                        Spacer(Modifier.height(NodeStripSpacing))
                        NodeStrip(state, expanded) {
                            if (browse) expanded = !expanded
                        }
                    }
                }
            }
        }
    }
    if (traffic) TrafficDetails(client) { traffic = false }
}

private val NodeStripHeight = 48.dp
private val NodeStripSpacing = 12.dp
private val MinimumPickerHeight = 204.dp

// 有订阅时节点栏常驻，离线可展开浏览，连接后可切换节点。
internal fun homeStageHeight(available: Dp): Dp =
    (available - NodeStripHeight - NodeStripSpacing).coerceAtLeast(0.dp)

internal fun homeMapLift(stage: Dp): Dp =
    ((stage - 520.dp) * .15f).coerceIn(0.dp, 12.dp)

// 首页节点栏直接位于页面上，沿用同层选择器的底色和前景，展开只改变底色。
internal fun ColorScheme.homeNodeColors(expanded: Boolean) =
    selectColors(enabled = true, highlighted = expanded, onCanvas = true)

// 小屏上优先保留输入、分组和首行，下面的五项导航始终保留。
internal fun enoughRoomForNodeStrip(available: Dp) =
    available >= MinimumPickerHeight + NodeStripHeight + NodeStripSpacing

internal fun pickerHeight(stage: Dp): Dp =
    (stage * .70f).coerceIn(MinimumPickerHeight, 414.dp).coerceAtMost(stage.coerceAtLeast(0.dp))

@Composable
internal fun ModeChooser(client: ServiceClient) {
    val modes = listOf("rule", "global", "direct")
    val labels = listOf(tr(R.string.rule), tr(R.string.global), tr(R.string.direct))
    val state = client.state
    LiteSegments(labels, modes.indexOf(state.mode).coerceAtLeast(0), onCanvas = true,
        enabled = state.phase == "running" && !state.busy) {
        if (modes[it] != state.mode) client.send("mode", "mode" to modes[it])
    }
}

internal fun nodeDetails(protocol: String, udp: Boolean, group: String = ""): String {
    val kind = when (protocol.lowercase(Locale.ROOT)) {
        "shadowsocks" -> "SS"
        "shadowsocksr" -> "SSR"
        "http", "https", "socks5", "vmess", "vless" -> protocol.uppercase(Locale.ROOT)
        else -> protocol
    }
    return listOf(group, kind, if (udp) "UDP" else "").filter { it.isNotBlank() }.joinToString(" · ")
}

@Composable
private fun NodeStrip(state: Overview, expanded: Boolean, click: () -> Unit) {
    val direct = state.mode == "direct"
    val ready = state.nodeActionBlock(true) == null
    val label = when {
        !ready -> tr(R.string.mobile_browse_nodes)
        direct && state.phase == "running" -> tr(R.string.direct)
        state.node.isNotBlank() -> flaggedNodeLabel(state.node, state.region)
        else -> tr(R.string.mobile_select_exit)
    }
    val (ink, fill) = palette.homeNodeColors(expanded)
    val content: @Composable RowScope.() -> Unit = {
        RegionBadge(if (!ready || direct) "" else state.region)
        Text(label, Modifier.weight(1f, fill = false), color = ink,
            fontWeight = FontWeight.SemiBold, fontSize = 14.sp, lineHeight = 20.sp,
            maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (ready && !direct && state.node.isNotEmpty()) {
            if (state.testingNode == state.node) {
                LiteLoader(Modifier.size(15.dp), strokeWidth = 2.dp)
            } else if (state.nodeDelay >= 0 || state.phase == "running") DelayLabel(state.nodeDelay)
        }
        Glyph(if (expanded) R.drawable.ic_arrow_down_01 else R.drawable.ic_arrow_up_01,
            size = 16.dp)
    }
    if (glassComponents) {
        HomeNodeButton(expanded, NodeStripHeight, click, content)
        return
    }
    val interactions = remember { MutableInteractionSource() }
    Row(Modifier.fillMaxWidth().clip(CircleShape)
        .componentSurface(ComponentPart.HomeNode, CircleShape, fill, interactions, active = expanded) { background(fill) }
        .clickable(interactionSource = interactions, indication = LocalIndication.current,
            role = Role.Button, onClick = click).height(NodeStripHeight)
        .padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(9.dp, Alignment.CenterHorizontally), content = content)
}
