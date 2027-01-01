package app.clashlite.ui

import android.os.Build
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ColorScheme
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.*
import androidx.compose.ui.graphics.shadow.Shadow as DockShadow
import androidx.compose.ui.input.pointer.pointerInput
import io.github.ershisiqiaomingyue.liquidglass.components.GlassTabBar
import io.github.ershisiqiaomingyue.liquidglass.components.GlassTabBarItem
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.*
import app.clashlite.R
import kotlin.math.*
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight

internal val DockWidth = 390.dp
internal val DockHeight = 60.dp
internal val DockBottom = 8.dp
internal val PageWidthLimit = 780.dp
private val RailSpace = 80.dp

// 页头使用整个安全窗口；只有正文限宽并为侧栏留出空间。
internal class PageFrame(
    width: Dp, height: Dp, home: Boolean = false, safeStart: Dp = 0.dp, safeEnd: Dp = 0.dp,
) {
    val rail = useNavigationRail(width, height)
    val edge = if (width < 350.dp) 14.dp else 20.dp
    val widthLimit = if (home) 436.dp + edge * 2 else PageWidthLimit
    val headerStart = if (rail && height < 460.dp) RailSpace + edge else edge

    // 仅借用正文限宽后的留白，抵消侧栏和不对称的挖孔。分屏时优先保住可读宽度。
    private val reserved = if (rail) RailSpace else 0.dp
    private val spare = (width - reserved - widthLimit).coerceAtLeast(0.dp)
    private val balance = (safeStart + reserved - safeEnd).coerceIn(-spare, spare)
    val bodyStart = reserved + (-balance).coerceAtLeast(0.dp)
    val bodyEnd = balance.coerceAtLeast(0.dp)
}
internal val LocalPageFrame = staticCompositionLocalOf { PageFrame(360.dp, 720.dp) }

@Composable
internal fun Modifier.pageHeaderInsets(): Modifier {
    val frame = LocalPageFrame.current
    return this.padding(start = frame.headerStart, end = frame.edge)
}

@Composable
internal fun PageBody(content: @Composable ColumnScope.() -> Unit) {
    val frame = LocalPageFrame.current
    Box(Modifier.fillMaxSize().padding(start = frame.bodyStart, end = frame.bodyEnd), contentAlignment = Alignment.TopCenter) {
        Column(Modifier.widthIn(max = frame.widthLimit).fillMaxSize().padding(horizontal = frame.edge), content = content)
    }
}

internal fun useNavigationRail(width: Dp, height: Dp) = width >= 600.dp && height >= 280.dp

enum class Page(val title: Int, val icon: Int) {
    Home(R.string.home, R.drawable.ic_home_01),
    Nodes(R.string.nodes, R.drawable.ic_globe_02),
    Profiles(R.string.profiles, R.drawable.ic_profile_card),
    Rules(R.string.rules, R.drawable.ic_filter),
    More(R.string.mobile_more, R.drawable.ic_more)
}

internal fun activePage(page: Page, menu: Boolean) = if (menu) Page.More else page

internal fun ColorScheme.navigationIcon(selected: Boolean): Color = if (selected) primary else iconInk

// 导航浮在卡片和页面两种背景上。无模糊时使用实色，防止下层文字透出。
internal fun ColorScheme.navigationSurface(blurred: Boolean): Color {
    val base = if (isDark) Color(0xff253449) else Color(0xfff8f8f9)
    return if (blurred) base.copy(alpha = if (isDark) .91f else .96f) else base
}

internal fun ColorScheme.navigationIndicator(): Color =
    if (isDark) Color(0xff2b4c79) else primaryContainer

@Composable
fun DockFrame(
    page: Page, go: (Page) -> Unit, menu: Boolean,
    menuContent: @Composable () -> Unit, body: @Composable (Dp) -> Unit
) {
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val direction = LocalLayoutDirection.current
        val safe = WindowInsets.systemBars.union(WindowInsets.displayCutout).asPaddingValues()
        val start = safe.calculateStartPadding(direction)
        val end = safe.calculateEndPadding(direction)
        val home = page == Page.Home
        val frame = remember(maxWidth, maxHeight, home, start, end) {
            PageFrame(maxWidth, maxHeight, home, start, end)
        }
        val rail = frame.rail
        val dock = rememberSurfaceLayer(SurfaceArea.Dock)
        val layer = if (dock == null && !rail && Build.VERSION.SDK_INT >= 31) rememberGraphicsLayer() else null
        val source = if (layer == null) dock?.source ?: Modifier else Modifier.drawWithContent {
            layer.record { this@drawWithContent.drawContent() }
            drawLayer(layer)
        }
        Box(Modifier.fillMaxSize().then(source), contentAlignment = Alignment.TopCenter) {
            CompositionLocalProvider(LocalPageFrame provides frame) {
                body(if (rail) 12.dp else DockHeight + DockBottom + 20.dp)
            }
        }
        val bounds = if (rail) Modifier.align(Alignment.CenterStart).padding(start = 12.dp).size(64.dp, minOf(340.dp, maxHeight - 20.dp))
            else Modifier.align(Alignment.BottomCenter).padding(bottom = DockBottom)
                .width(minOf(DockWidth, maxWidth - 32.dp)).height(DockHeight)
        // 菜单借用导航栏已经录下的内容，避免重复采样整页，也不把菜单录进自身。
        if (menu) SurfaceOverlay(dock) {
            GlassLayer(SurfaceArea.Dock, menuContent)
        }
        if (dock != null && !rail) {
            SurfaceOverlay(dock) {
                GlassDock(activePage(page, menu), go, bounds)
            }
            return@BoxWithConstraints
        }
        val dark = palette.isDark
        if (dock == null && !rail && !home) {
            // 最后几行可以正常滑到导航上方，底部窄缝不再露出被截断的字。
            val canvas = palette.background
            Spacer(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(DockBottom + 26.dp)
                .background(remember(canvas) {
                    Brush.verticalGradient(0f to canvas.copy(alpha = 0f), .76f to canvas, 1f to canvas)
                }))
        }
        val shell = when {
            dock != null -> bounds
            dark -> bounds.shadow(10.dp, CircleShape, ambientColor = Color.Black.copy(.42f),
                spotColor = Color.Black.copy(.55f)).clip(CircleShape)
            // 浅色导航只比白卡片深一点。用小范围的软投影分层，不描边。
            else -> bounds.dropShadow(CircleShape, remember {
                DockShadow(radius = 8.dp, color = Color(0x190f172a), offset = DpOffset(0.dp, 1.dp))
            }).clip(CircleShape)
        }
        Box(shell) {
            // 只有导航尺寸的图层使用 RenderEffect，复用同一帧正文绘制指令。
            if (layer != null) {
                Spacer(Modifier.matchParentSize().blur(22.dp).drawBehind {
                    translate((size.width - layer.size.width) / 2, size.height + DockBottom.toPx() - layer.size.height) {
                        drawLayer(layer)
                    }
                })
            }
            val fill = if (dock == null) palette.navigationSurface(blurred = layer != null)
                else palette.surface.copy(alpha = .98f)
            SurfaceOverlay(dock) {
                Box(Modifier.fillMaxSize()
                    .componentSurface(ComponentPart.Navigation, CircleShape, fill) { background(fill) }
                    .padding(6.dp)) {
                    Track(page, rail, menu, go)
                }
            }
        }
    }
}

internal fun reselectDock(index: Int, go: (Page) -> Unit) {
    if (index == Page.More.ordinal) go(Page.More)
}

@Composable
private fun GlassDock(active: Page, go: (Page) -> Unit, modifier: Modifier) {
    val pages = Page.entries
    val items = pages.map { item ->
        GlassTabBarItem(item.name, stringResource(item.title), requireNotNull(glassGlyph(item.icon)),
            isAction = item == Page.More)
    }
    GlassLayer(SurfaceArea.Dock) {
        GlassTabBar(items, active.ordinal, { go(pages[it]) },
            modifier, height = DockHeight, accentColor = palette.onPrimaryContainer,
            onReselect = { reselectDock(it, go) })
    }
}

@Composable
private fun Track(page: Page, rail: Boolean, menu: Boolean, go: (Page) -> Unit) {
    val pages = Page.entries
    val active = activePage(page, menu)
    val select by rememberUpdatedState(go)
    var drag by remember(rail) { mutableStateOf<Float?>(null) }
    val position by animateFloatAsState(drag ?: active.ordinal.toFloat(),
        spring(.79f, if (drag == null) 490f else 1700f), label = "position")
    val stretch by animateFloatAsState(if (drag == null) 0f else 1f, spring(.58f, 420f), label = "stretch")
    val gestures = if (rail) Modifier else Modifier.pointerInput(Unit) {
        fun index(x: Float) = (x / size.width * pages.size - .5f).coerceIn(0f, pages.lastIndex.toFloat())
        detectHorizontalDragGestures(
            onDragStart = { drag = index(it.x) },
            onDragCancel = { drag = null },
            onDragEnd = { drag?.let { select(pages[it.roundToInt()]) }; drag = null }
        ) { change, _ -> change.consume(); drag = index(change.position.x) }
    }
    BoxWithConstraints(Modifier.fillMaxSize().then(gestures).selectableGroup()) {
        val w = if (rail) maxWidth else maxWidth / pages.size
        val h = if (rail) maxHeight / pages.size else maxHeight
        val colors = palette
        val indicator = if (glassComponents) colors.primaryContainer else colors.navigationIndicator()
        Spacer(Modifier.size(w, h).padding(horizontal = 1.dp).graphicsLayer {
            translationX = if (rail) 0f else position * w.toPx()
            translationY = if (rail) position * h.toPx() else 0f
            scaleX = 1f + stretch * .12f
            scaleY = 1f - stretch * .06f
        }.componentSurface(ComponentPart.NavigationIndicator, CircleShape, indicator) {
            background(indicator, CircleShape)
        })
        pages.forEachIndexed { i, item ->
            val selected = item == active
            val tint = if (selected) colors.accentText(indicator) else colors.iconInk
            // “更多”始终打开菜单，即使当前就在其中一个工具页。
            val action = if (item == Page.More) Modifier.semantics { this.selected = selected }
                .clickable(role = Role.Button) { go(item) }
                else Modifier.selectable(selected, role = Role.Tab) { go(item) }
            Box(Modifier.offset(if (rail) 0.dp else w * i, if (rail) h * i else 0.dp)
                .size(w, h).clip(CircleShape).then(action)
                .graphicsLayer {
                    scaleX = 1f + .12f * stretch * (1f - abs(position - i)).coerceAtLeast(0f)
                    scaleY = scaleX
                }, contentAlignment = Alignment.Center) {
                Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    NavigationGlyph(item, selected)
                    BasicText(stringResource(item.title), maxLines = 1, softWrap = false,
                        style = TextStyle(color = tint, lineHeight = 13.sp,
                            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium),
                        autoSize = TextAutoSize.StepBased(8.sp, 10.5.sp, .5.sp))
                }
            }
        }
    }
}
