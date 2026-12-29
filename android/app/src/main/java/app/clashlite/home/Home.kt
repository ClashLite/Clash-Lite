package app.clashlite.home

import androidx.activity.compose.BackHandler
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.shrinkVertically
import androidx.compose.ui.platform.LocalContext
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.*
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import androidx.compose.animation.core.tween
import androidx.compose.ui.draw.drawWithCache
import app.clashlite.pages.*
import app.clashlite.ui.*

@Composable
internal fun Power(on: Boolean, diameter: Dp = 82.dp, enabled: Boolean = true, toggle: () -> Unit) {
    val label = stringResource(if (on) R.string.stop else R.string.start)
    val c = palette
    val dark = c.isDark
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed) .94f else 1f, spring(.78f, 640f), label = "powerScale")
    val primary = c.primary
    val topHighlight = lerp(primary, Color.White, if (dark) .12f else .10f)
    val discTop by animateColorAsState(if (on) topHighlight else c.surfaceContainer, label = "powerTop")
    val discBottom by animateColorAsState(if (on) primary else c.surfaceContainer, label = "powerBottom")
    val ink by animateColorAsState(if (on) c.onPrimary else c.onSurfaceVariant, label = "powerInk")
    Canvas(
        Modifier.size(diameter)
            .graphicsLayer { scaleX = scale; scaleY = scale }
            .clip(CircleShape)
            .clickable(source, null, enabled = enabled, role = Role.Button, onClick = toggle)
            .semantics { contentDescription = label }
    ) {
        val unit = size.minDimension / 82f
        val discRadius = 34f * unit
        drawCircle(
            Brush.linearGradient(
                listOf(discTop, discBottom),
                start = Offset(center.x - discRadius, center.y - discRadius),
                end = Offset(center.x + discRadius, center.y + discRadius)
            ),
            radius = discRadius
        )
        val radius = 14f * unit
        val line = 3.3f * unit
        drawArc(ink, -52f, 284f, false, center - Offset(radius, radius),
            Size(radius * 2, radius * 2), style = Stroke(line, cap = StrokeCap.Round))
        drawLine(ink, center - Offset(0f, radius * 1.2f), center, line, StrokeCap.Round)
    }
}

// 在安全区和页面边距之外绘制，避免渐变在导航或屏幕两侧出现截边。
@Composable
internal fun Modifier.minimalGlow(running: Boolean): Modifier {
    val accent = palette.primary
    val dark = palette.isDark
    val opacity = animateFloatAsState(
        if (running) 1f else .52f, tween(480), label = "minimalGlow"
    )
    return drawWithCache {
        val strength = if (dark) .34f else .24f
        val glow = Brush.radialGradient(
            0f to accent.copy(alpha = strength),
            .42f to accent.copy(alpha = strength * .67f),
            .76f to accent.copy(alpha = strength * .19f),
            1f to accent.copy(alpha = 0f),
            center = Offset(size.width * .5f, size.height * .47f),
            radius = minOf(size.minDimension * .94f, 520.dp.toPx()).coerceAtLeast(1f)
        )
        onDrawBehind { drawRect(glow, alpha = opacity.value) }
    }
}

@Composable
internal fun Home(client: ServiceClient, bottom: Dp, minimal: Boolean, go: (Page) -> Unit, toggle: () -> Unit) {
    val state = client.state
    val running = state.connected
    val pending = state.authorizing || state.phase == "starting"
    val available = running || (!state.busy && !pending)
    val status = stringResource(when {
        pending -> R.string.mobile_connecting
        running -> R.string.connected
        else -> R.string.off
    })
    if (state.id.isEmpty() && !running) {
        Box(Modifier.fillMaxSize().padding(bottom = bottom), contentAlignment = Alignment.Center) {
            Column(horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Image(androidx.compose.ui.res.painterResource(if (palette.isDark)
                    R.drawable.home_sleep_dark else R.drawable.home_sleep_light), null,
                    Modifier.width(154.dp).aspectRatio(244f / 106f))
                Caption(stringResource(R.string.mobile_no_profile))
                LiteAction({ go(Page.Profiles) }, icon = R.drawable.ic_plus_sign) {
                    Text(stringResource(R.string.import_title))
                }
            }
        }
        return
    }
    val context = LocalContext.current
    val cards = remember(context) { HomeLayout.read(context) }
    val exit = rememberExit(client, minimal || cards.exit)
    var expanded by remember(state.id, state.mode, state.phase) { mutableStateOf(false) }
    BackHandler(expanded) { expanded = false }
    val pick: () -> Unit = {
        if (state.phase == "running") expanded = !expanded else go(Page.Nodes)
    }
    val choices: @Composable () -> Unit = {
        QuickNodes(client, { expanded = false }) { expanded = false; go(Page.Nodes) }
    }
    if (minimal) {
        BoxWithConstraints(Modifier.fillMaxSize().padding(bottom = bottom), contentAlignment = Alignment.Center) {
            val side = minOf(maxWidth * .64f, (maxHeight * .32f).coerceIn(128.dp, 224.dp))
            val gap = (maxHeight * .028f).coerceIn(8.dp, 24.dp)
            val mapWidth = (maxHeight * .38f).coerceIn(180.dp, 290.dp)
            Column(Modifier.widthIn(max = 408.dp).fillMaxSize().padding(vertical = 6.dp),
                horizontalAlignment = Alignment.CenterHorizontally) {
                Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                    if (!expanded) Column(Modifier.verticalScroll(rememberScrollState()),
                        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(gap)) {
                        ExitDetails(state, exit, true, mapWidth)
                        SpeedReadout(client.flows.lastOrNull(), true)
                        Power(running, side, available, toggle)
                        Caption(status, if (running) palette.tertiary else palette.onSurfaceVariant)
                    }
                    androidx.compose.animation.AnimatedVisibility(expanded, Modifier.align(Alignment.BottomCenter),
                        enter = expandVertically(expandFrom = Alignment.Bottom),
                        exit = shrinkVertically(shrinkTowards = Alignment.Bottom)) { choices() }
                }
                Spacer(Modifier.height(10.dp))
                NodeStrip(state, expanded, true, pick)
            }
        }
    } else Feed(bottom) {
        item("service") {
            Panel {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        val dotColor = if (running) palette.tertiary else palette.onSurfaceVariant
                        Surface(shape = CircleShape, color = if (running) palette.tertiary.copy(.14f) else palette.surfaceContainer) {
                            Row(Modifier.padding(horizontal = 10.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                                if (pending) CircularProgressIndicator(Modifier.size(12.dp), strokeWidth = 2.dp)
                                else Box(Modifier.size(10.dp), contentAlignment = Alignment.Center) {
                                    Spacer(Modifier.size(10.dp).background(dotColor.copy(.18f), CircleShape))
                                    Spacer(Modifier.size(6.5.dp).background(dotColor, CircleShape))
                                }
                                Spacer(Modifier.width(7.dp))
                                Text(status, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = dotColor)
                            }
                        }
                        Spacer(Modifier.height(8.dp))
                        Text(state.profile, fontSize = 17.sp, fontWeight = FontWeight.SemiBold,
                            maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    Power(running, enabled = available, toggle = toggle)
                }
                Spacer(Modifier.height(12.dp))
                NodeStrip(state, expanded, false, pick)
                if (expanded) {
                    Spacer(Modifier.height(10.dp))
                    choices()
                }
                if (state.phase == "running") {
                    Spacer(Modifier.height(14.dp))
                    ModeChooser(client)
                }
            }
        }
        val detail: @Composable () -> Unit = { Panel { ExitDetails(state, exit, false, 256.dp) } }
        if (cards.exit && cards.exitFirst) item("exit") { detail() }
        if (cards.traffic) item("traffic") { Traffic(client) }
        if (cards.exit && !cards.exitFirst) item("exit") { detail() }
    }
}

@Composable
internal fun ModeChooser(client: ServiceClient) {
    val modes = listOf("rule", "global", "direct")
    val labels = listOf(stringResource(R.string.rule), stringResource(R.string.global), stringResource(R.string.direct))
    LiteSegments(labels, modes.indexOf(client.state.mode).coerceAtLeast(0)) {
        if (modes[it] != client.state.mode) client.send("mode", "mode" to modes[it])
    }
}

@Composable
private fun NodeStrip(state: Overview, expanded: Boolean, upward: Boolean, click: () -> Unit) {
    Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp))
        .background(palette.surfaceContainerLow).clickable(onClick = click).padding(14.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Glyph(R.drawable.ic_globe_02, tint = palette.primary, size = 19.dp)
        Text(when {
            state.mode == "direct" -> stringResource(R.string.direct)
            state.node.isNotBlank() -> state.node
            else -> stringResource(R.string.nodes)
        }, Modifier.weight(1f), fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Glyph(if (upward != expanded) R.drawable.ic_arrow_up_01 else R.drawable.ic_arrow_down_01,
            size = 16.dp, tint = palette.primary)
    }
}
