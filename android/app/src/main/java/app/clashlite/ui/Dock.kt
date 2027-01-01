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

// 图标下有独立的高对比标签。正常色卡保留浅底，避免亮色选项突然出现黑色胶囊。
internal fun ColorScheme.navigationIndicator(): Color {
    if (primary.contrastAgainst(primaryContainer) >= 2f) return primaryContainer
    val faint = primary.copy(alpha = .04f).compositeOver(surface)
    if (primary.contrastAgainst(faint) >= 2f) return faint
    // 纯白配浅底、纯黑配深底等冲突只调整衬底，不改图标。
    val neutral = if (isDark) Color(0xff333333) else Color(0xffe8e8e8)
    return readableInk(neutral, primary, minimum = 3f)
}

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
        val keyboard = WindowInsets.ime.exclude(WindowInsets.systemBars)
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
            else Modifier.align(Alignment.BottomCenter).imePadding().padding(bottom = DockBottom)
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
        val shell = if (dock != null) bounds else bounds.shadow(
            elevation = if (dark) 10.dp else 8.dp,
            shape = CircleShape,
            ambientColor = if (dark) Color.Black.copy(.42f) else palette.onSurface.copy(.07f),
            spotColor = if (dark) Color.Black.copy(.55f) else palette.onSurface.copy(.13f)
        ).clip(CircleShape)
        Box(shell) {
            // 只有导航尺寸的图层使用 RenderEffect，复用同一帧正文绘制指令。
            if (layer != null) {
                Spacer(Modifier.matchParentSize().blur(22.dp).drawBehind {
                    val lift = if (page == Page.Home) keyboard.getBottom(this) else 0
                    translate((size.width - layer.size.width) / 2, size.height + DockBottom.toPx() + lift - layer.size.height) {
                        drawLayer(layer)
                    }
                })
            }
            val fill = palette.surface.copy(if (layer == null) .98f else if (dark) .82f else .86f)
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
        val indicator = remember(colors) { colors.navigationIndicator() }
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
