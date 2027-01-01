package app.clashlite.ui

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.*
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.res.*
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.*
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.drawOutline
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalWindowInfo
import kotlin.math.roundToInt
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.selection.selectable
import app.clashlite.R
import app.clashlite.android.Notice
import app.clashlite.android.NoticeKind
import io.github.ershisiqiaomingyue.liquidglass.components.LocalGlassMenuHighlight
import io.github.ershisiqiaomingyue.liquidglass.core.LocalGlassColors
import io.github.ershisiqiaomingyue.liquidglass.core.LocalReducedGlass
import io.github.ershisiqiaomingyue.liquidglass.components.GlassIcon

val palette @Composable get() = MaterialTheme.colorScheme
val panelShape = RoundedCornerShape(22.dp)
private val porcelain = Color(0xff1689fa)
private val day = lightColorScheme(
    background = Color(0xfff5f7fa), surface = Color.White,
    onBackground = Color(0xff0f172a), onSurface = Color(0xff0f172a), onSurfaceVariant = Color(0xff5d6c82),
    primary = porcelain, onPrimary = Color.White, primaryContainer = Color(0xffe8f3ff),
    onPrimaryContainer = Color(0xff1269c7), secondary = Color(0xff32bdff), tertiary = Color(0xff11956c),
    outlineVariant = Color(0x110f172a), outline = Color(0x300f172a),
    surfaceContainerLow = Color(0xffedf1f6), surfaceContainer = Color(0xffe3e9f2),
    surfaceContainerHigh = Color(0xffedf2f9),
    error = Color(0xffd83f48), scrim = Color(0xff0f172a)
)

internal val ColorScheme.strongTint: Color
    get() = if (isDark) primaryContainer else tintSurface(primary, surface, .16f)
internal val ColorScheme.gradientTop: Color
    get() = if (!isDark && primary == porcelain) Color(0xff32bdff) else lerp(primary, Color.White, .17f)
internal val ColorScheme.gradientEnd: Color
    get() = if (!isDark && primary == porcelain) Color(0xff1953e5) else primary
internal val ColorScheme.amber: Color
    get() = if (isDark) Color(0xffffc166) else Color(0xffc97a06)
internal val ColorScheme.idlePower: Color
    get() = if (isDark) surfaceContainer else Color(0xffe7edf5)
// 普通图标独立于正文、按钮和主题主色。实色底上的符号只在黑白之间取色。
internal val ColorScheme.iconInk: Color
    get() = if (isDark) Color(0xffc4c4c4) else Color(0xff555555)

internal fun ColorScheme.iconOn(fill: Color): Color =
    if (fill == primary && onPrimary == Color.White) Color.White else contrastInk(fill)

internal fun contrastInk(fill: Color): Color =
    if (fill.luminance() > .179f) Color.Black else Color.White

private val night = darkColorScheme(
    background = Color(0xff0c121e), surface = Color(0xff172131),
    onSurface = Color(0xffedf3ff), onSurfaceVariant = Color(0xffacbbd2),
    primary = Color(0xff7aa6ff), onPrimary = Color(0xff0a2650), primaryContainer = Color(0xff223b65),
    secondary = Color(0xff57c6ff), tertiary = Color(0xff70dbb6),
    outlineVariant = Color(0xff25344b), outline = Color(0xff485972),
    surfaceContainerLow = Color(0xff1d2a3e), surfaceContainer = Color(0xff26364d),
    surfaceContainerHigh = Color(0xff293950),
    error = Color(0xffff9dae), onPrimaryContainer = Color(0xffd8e7ff)
)

internal val ColorScheme.isDark: Boolean get() = background.luminance() < .4f
internal fun navigationHighlight(dark: Boolean): Color =
    glassColors(dark).tabHighlight

// 普通交互沿用玻璃导航选中层的色相。品牌色只参与明确选中的控件。
internal fun Color.feedbackTint(pressed: Boolean, hovered: Boolean): Color = copy(alpha = alpha * when {
    pressed -> .80f
    hovered -> .60f
    else -> 0f
})
internal val ColorScheme.progressInk: Color get() = if (isDark) night.primary else day.primary

// 测速使用独立语义色。延迟沿用桌面分档，带宽按原始字节/秒分档。
private enum class Measurement(val light: Color, val dark: Color) {
    Fast(Color(0xff006b4b), Color(0xff77e6b7)),
    Good(Color(0xff155eb4), Color(0xff9acbff)),
    Slow(Color(0xff934c00), Color(0xffffce85)),
    Poor(Color(0xffb3263b), Color(0xffffb1bc));

    fun ink(darkTheme: Boolean) = if (darkTheme) dark else light
}

internal fun ColorScheme.latencyColor(ms: Int): Color {
    if (ms < 0) return onSurfaceVariant
    return when (ms) {
        in 1..99 -> Measurement.Fast
        in 100..299 -> Measurement.Good
        in 300..500 -> Measurement.Slow
        else -> Measurement.Poor
    }.ink(isDark)
}

internal fun ColorScheme.bandwidthColor(bytesPerSecond: Long): Color = when {
    bytesPerSecond >= 10L * 1024 * 1024 -> Measurement.Fast
    bytesPerSecond >= 5L * 1024 * 1024 -> Measurement.Good
    bytesPerSecond >= 1024L * 1024 -> Measurement.Slow
    else -> Measurement.Poor
}.ink(isDark)

internal fun ColorScheme.panelBorder(highlighted: Boolean = false): BorderStroke? =
    if (highlighted) BorderStroke(1.5.dp, primary.copy(if (isDark) .48f else .16f)) else null

// 同一层级使用同一组阴影。暗色卡片依靠表面色区分，避免出现黑边。
@Composable
internal fun Modifier.panelShadow(
    shape: Shape = panelShape, floating: Boolean = false, clipContent: Boolean = false
): Modifier {
    if (palette.isDark) return if (clipContent) clip(shape) else this
    val tint = palette.onSurface
    return shadow(if (floating) 12.dp else 5.dp, shape, clip = clipContent,
        ambientColor = tint.copy(if (floating) .55f else .19f),
        spotColor = tint.copy(if (floating) .35f else .12f))
}

internal fun Color.contrastAgainst(background: Color): Float {
    val a = luminance() + .05f
    val b = background.luminance() + .05f
    return maxOf(a, b) / minOf(a, b)
}

internal fun ColorScheme.accentText(fill: Color): Color = when {
    onPrimaryContainer.contrastAgainst(fill) >= 4.5f -> onPrimaryContainer
    onSurface.contrastAgainst(fill) >= 4.5f -> onSurface
    else -> contrastInk(fill)
}

private fun ColorScheme.tintSurface(tint: Color, base: Color, opacity: Float, minimum: Float = 1.06f): Color {
    val fill = tint.copy(alpha = opacity).compositeOver(base)
    if (fill.contrastAgainst(base) >= minimum) return fill
    return onSurface.copy(alpha = .10f).compositeOver(base)
}

internal fun liteColors(dark: Boolean): ColorScheme = if (dark) night else day

@Composable
internal fun LiteTheme(
    dark: Boolean, components: ComponentStyle? = null, content: @Composable () -> Unit
) {
    val glass = components === GlassComponentStyle
    val glassColors = if (glass) glassColors(dark) else LocalGlassColors.current
    val colors = remember(dark, glass, glassColors) {
        if (glass) glassColors.materialColors() else liteColors(dark)
    }
    val reduce = glass && (android.os.Build.VERSION.SDK_INT < 31 ||
        !androidx.compose.ui.platform.LocalView.current.isHardwareAccelerated)
    MaterialTheme(colorScheme = colors,
        shapes = Shapes(small = controlShape, medium = RoundedCornerShape(16.dp), large = panelShape,
            extraLarge = RoundedCornerShape(26.dp))) {
        CompositionLocalProvider(
            LocalContentColor provides palette.onSurface,
            LocalComponentStyle provides components,
            LocalGlassColors provides glassColors,
            LocalGlassMenuHighlight provides navigationHighlight(dark),
            LocalReducedGlass provides (reduce || LocalReducedGlass.current),
            LocalRegionImages provides remember { RegionImages() },
            content = content
        )
    }
}

internal val CardContentGap = 6.dp

// 背景和阴影一起交给材质。透明卡片下保留实色卡片的投影会露出方形阴影。
@Composable
internal fun Modifier.panelMaterial(
    highlighted: Boolean, shape: Shape = panelShape, fill: Color = palette.surface,
    clipContent: Boolean = false
): Modifier {
    val skin = Modifier.componentSurface(ComponentPart.Card, shape, fill, active = highlighted) { this }
    val panel = fillMaxWidth()
    if (skin !== Modifier) return (if (clipContent) panel.clip(shape) else panel).then(skin)
    // 节点行自行裁剪，普通卡片由 Surface 裁剪。默认投影与节点圆角共用图层。
    return when {
        !clipContent -> panel.panelShadow(shape).background(fill, shape)
        highlighted -> panel.clip(shape).background(fill)
        else -> panel.panelShadow(shape, clipContent = true).background(fill)
    }
}

// 原版订阅卡的渐变从右上角向左下淡出。玻璃保留白底和边缘，只在内容下方叠这一层。
internal val ColorScheme.selectionTint: Color
    get() = primary.copy(alpha = if (isDark) .13f else .10f)

internal fun Modifier.panelWash(tint: Color, shape: Shape? = null) = drawWithCache {
    val outline = shape?.createOutline(size, layoutDirection, this)
    val brush = Brush.linearGradient(
        listOf(tint, tint.copy(alpha = 0f)),
        start = Offset(size.width, 0f),
        end = Offset(size.width * .25f, size.height)
    )
    onDrawBehind {
        if (outline == null) drawRect(brush) else drawOutline(outline, brush)
    }
}

@Composable
fun Panel(
    modifier: Modifier = Modifier,
    highlighted: Boolean = false,
    contentPadding: PaddingValues = PaddingValues(18.dp),
    contentSpacing: Dp = 0.dp,
    content: @Composable ColumnScope.() -> Unit
) {
    if (glassComponents) {
        GlassPanel(modifier, highlighted, contentPadding, contentSpacing, content = content)
        return
    }
    val c = palette
    val wash = if (highlighted) Modifier.panelWash(c.selectionTint) else Modifier

    Surface(
        modifier = modifier.panelMaterial(highlighted),
        shape = panelShape,
        color = Color.Transparent,
        contentColor = c.onSurface,
        border = c.panelBorder(highlighted),
        tonalElevation = 0.dp
    ) {
        Column(wash.padding(contentPadding), verticalArrangement = Arrangement.spacedBy(contentSpacing), content = content)
    }
}

@Composable
fun ClickablePanel(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    highlighted: Boolean = false,
    contentPadding: PaddingValues = PaddingValues(18.dp),
    content: @Composable ColumnScope.() -> Unit
) {
    if (glassComponents) {
        GlassPanel(modifier, highlighted, contentPadding, onClick = onClick, content = content)
        return
    }
    val c = palette
    Surface(
        onClick = onClick,
        modifier = modifier.panelMaterial(highlighted),
        shape = panelShape,
        color = Color.Transparent,
        contentColor = c.onSurface,
        border = c.panelBorder(highlighted),
        tonalElevation = 0.dp
    ) {
        Column(Modifier.padding(contentPadding), content = content)
    }
}

@Composable
internal fun LiteInsetPanel(content: @Composable () -> Unit) {
    val shape = MaterialTheme.shapes.medium
    if (glassComponents) GlassPanel(Modifier, false, PaddingValues(0.dp), shape = shape) { content() }
    else Surface(shape = shape, color = palette.surfaceContainerLow, content = content)
}

@Composable
internal fun NodePanel(
    highlighted: Boolean, shape: Shape, fill: Color, modifier: Modifier, padding: PaddingValues,
    content: @Composable ColumnScope.() -> Unit
) {
    if (glassComponents) {
        GlassPanel(Modifier.clip(shape).then(modifier), highlighted, padding, shape = shape, content = content)
    } else Column(Modifier.panelMaterial(highlighted, shape, fill, clipContent = true)
        .then(modifier).padding(padding), content = content)
}

@Composable
fun EmptyHint(message: String, modifier: Modifier = Modifier, action: (@Composable () -> Unit)? = null) {
    Column(modifier.fillMaxWidth().heightIn(min = 64.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterVertically)) {
        Text(message, color = palette.onSurfaceVariant, fontSize = 14.sp, lineHeight = 20.sp,
            textAlign = androidx.compose.ui.text.style.TextAlign.Center)
        action?.invoke()
    }
}

@Composable
fun Caption(value: String, color: Color = palette.onSurfaceVariant, maxLines: Int = Int.MAX_VALUE) {
    Text(value, fontSize = 12.5.sp, lineHeight = 18.sp, letterSpacing = 0.sp, color = color,
        maxLines = maxLines, overflow = TextOverflow.Ellipsis)
}

@Composable
fun Glyph(id: Int, label: String? = null, size: Dp = 22.dp, enabled: Boolean = true, onFill: Color? = null,
          animationKey: Int? = null) {
    if (glassComponents && onFill == null) {
        val vector = glassGlyph(id)
        if (vector != null) {
            val bounds = Modifier.size(size)
            GlassIcon(vector, label, if (enabled) bounds else bounds.graphicsLayer { alpha = .46f },
                animationKey = animationKey)
            return
        }
    }
    val colors = palette
    val ink = if (onFill == null) colors.iconInk else colors.iconOn(onFill)
    DrawGlyph(id, label, size, if (enabled) ink else ink.copy(alpha = .46f))
}

@Composable
internal fun NavigationGlyph(page: Page, selected: Boolean) {
    if (glassComponents) Glyph(page.icon, size = 19.dp)
    else DrawGlyph(page.icon, null, 19.dp, palette.navigationIcon(selected))
}

@Composable
internal fun glyphPainter(id: Int): Painter = componentIcon(id) { painterResource(id) }

@Composable
internal fun DrawGlyph(id: Int, label: String?, size: Dp, ink: Color) =
    DrawGlyph(glyphPainter(id), label, size, ink)

@Composable
internal fun DrawGlyph(painter: Painter, label: String?, size: Dp, ink: Color = palette.iconInk) {
    Icon(painter, label, Modifier.size(size), ink)
}

// 关闭键与正文分开对齐。视觉圆片距上边和右边各 12 dp，触控区保持 48 dp。
@Composable
private fun ModalHeader(title: String, close: () -> Unit, dismiss: String,
                        sheet: Boolean = false, leading: (@Composable () -> Unit)? = null) {
    Box(Modifier.fillMaxWidth()) {
        if (sheet) SheetGrip(Modifier.align(Alignment.TopCenter).padding(top = 8.dp))
        Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 5.dp, top = 5.dp, bottom = 5.dp),
            verticalAlignment = Alignment.CenterVertically) {
            Text(title, Modifier.weight(1f).padding(top = if (sheet) 8.dp else 0.dp, end = 6.dp)
                .semantics { heading() }, fontWeight = FontWeight.SemiBold,
                fontSize = 17.sp, lineHeight = 22.sp, letterSpacing = 0.sp,
                maxLines = 2, overflow = TextOverflow.Ellipsis)
            leading?.invoke()
            ModalClose(dismiss, close)
        }
    }
}

internal fun modalProperties(secure: Boolean) = DialogProperties(usePlatformDefaultWidth = false,
    securePolicy = if (secure) androidx.compose.ui.window.SecureFlagPolicy.SecureOn
        else androidx.compose.ui.window.SecureFlagPolicy.Inherit)

@Composable
fun LiteDialog(
    title: String, close: () -> Unit, dismiss: String = stringResource(R.string.close_panel),
    secure: Boolean = false, actions: (@Composable RowScope.() -> Unit)? = null,
    body: @Composable ColumnScope.() -> Unit
) {
    val properties = modalProperties(secure)
    if (glassComponents) {
        GlassModal(title, dismiss, close, properties, actions = actions, body = body)
        return
    }
    Dialog(close, properties = properties) {
        NoticeOverlay()
        LiteOverlay(Modifier.padding(horizontal = 20.dp, vertical = 16.dp).widthIn(max = 440.dp)
            .fillMaxWidth().semantics { paneTitle = title }, shape = MaterialTheme.shapes.extraLarge,
            elevation = if (palette.isDark) 0.dp else 12.dp) {
            Column(Modifier.padding(bottom = 18.dp)) {
                ModalHeader(title, close, dismiss)
                val scroll = rememberScrollState()
                Column(Modifier.fillMaxWidth().weight(1f, fill = false).padding(horizontal = 20.dp)
                    .scrollBar(scroll).verticalScroll(scroll).padding(top = 4.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    body()
                    if (actions != null) DialogFooter(actions = actions)
                }
            }
        }
    }
}

internal fun sheetHeightLimit(window: Dp, scrollBody: Boolean): Dp {
    if (window <= 0.dp) return Dp.Infinity
    // 长操作列表保留上方页面作为上下文，编辑器给键盘和固定工具栏留出空间。
    val cap = window * .84f
    return if (scrollBody) minOf(cap, (window * .64f).coerceIn(380.dp, 550.dp)) else cap
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LiteSheet(
    title: String, close: () -> Unit, leading: (@Composable () -> Unit)? = null,
    secure: Boolean = false, scrollBody: Boolean = true, footer: (@Composable () -> Unit)? = null,
    form: Boolean = false, scrollState: ScrollState? = null, body: @Composable ColumnScope.() -> Unit
) {
    val size = androidx.compose.ui.platform.LocalWindowInfo.current.containerSize
    val density = LocalDensity.current
    val maxHeight = sheetHeightLimit(with(density) { size.height.toDp() }, scrollBody)
    val width = if (with(density) { size.width.toDp() } < 600.dp) Dp.Unspecified else 520.dp
    // 让抽屉本身绘制安全区背景。Material 协调拖动、列表滚动、键盘和系统导航栏。
    val sheetShape = RoundedCornerShape(topStart = 26.dp, topEnd = 26.dp)
    ModalBottomSheet(onDismissRequest = close, containerColor = palette.surface, tonalElevation = 0.dp,
        contentColor = palette.onSurface, dragHandle = null, sheetMaxWidth = width,
        scrimColor = palette.scrim.copy(if (palette.isDark) .56f else .30f),
        properties = ModalBottomSheetProperties(securePolicy = if (secure)
            androidx.compose.ui.window.SecureFlagPolicy.SecureOn else androidx.compose.ui.window.SecureFlagPolicy.Inherit),
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        shape = sheetShape) {
        NoticeOverlay()
        SheetBody(Modifier.fillMaxWidth().heightIn(max = maxHeight).padding(bottom = 8.dp), sheetShape) {
            ModalHeader(title, close, stringResource(R.string.close_panel), sheet = true, leading = leading)
            Column(Modifier.fillMaxWidth().weight(1f, fill = false).padding(horizontal = 18.dp)) {
                SettingDivider()
                val content = Modifier.fillMaxWidth().weight(1f, fill = false)
                if (scrollBody) {
                    val scroll = scrollState ?: rememberScrollState()
                    val gap = if (form) 12.dp else 0.dp
                    Column(content.scrollBar(scroll).verticalScroll(scroll).padding(top = gap, bottom = if (footer == null) gap / 2 else gap),
                        verticalArrangement = Arrangement.spacedBy(gap), content = body)
                } else Column(content, content = body)
                footer?.invoke()
            }
        }
    }
}

@Composable
internal fun FormSheet(
    title: String, close: () -> Unit, secure: Boolean = false,
    footer: (@Composable () -> Unit)? = null, body: @Composable ColumnScope.() -> Unit
) {
    LiteSheet(title, close, secure = secure, form = true, footer = footer, body = body)
}

// 菜单内的选中行要和浮层本身区分，不能用校正过的文字色反推背景色。
internal fun ColorScheme.menuSelection(): Pair<Color, Color> {
    val fill = tintSurface(primary, surfaceContainerHigh, if (isDark) .21f else .16f, 1.12f)
    return accentText(fill) to fill
}

@Composable
fun LitePopupMenu(
    expanded: Boolean,
    close: () -> Unit,
    modifier: Modifier = Modifier,
    actions: Boolean = false,
    compact: Boolean = false,
    content: @Composable ColumnScope.() -> Unit
) {
    // 短操作按最长一项展开，选择器仍为当前值和勾选图标留出位置。
    if (glassComponents) {
        GlassOptionPopup(expanded, close, modifier, content)
        return
    }
    val minimum = if (actions || compact) 112.dp else 176.dp
    val shape = RoundedCornerShape(16.dp)
    val fill = palette.surfaceContainerHigh
    val menu = if (actions || !expanded) modifier else
        modifier.componentSurface(ComponentPart.SelectMenu, shape, fill) { this }
    DropdownMenu(
        expanded = expanded,
        onDismissRequest = close,
        modifier = menu.widthIn(min = minimum, max = 300.dp).heightIn(max = 380.dp),
        offset = if (actions) DpOffset(0.dp, 4.dp) else DpOffset.Zero,
        shape = shape,
        shadowElevation = 8.dp,
        tonalElevation = 0.dp,
        containerColor = fill,
        content = content
    )
}

@Composable
fun LiteMenuOption(
    label: String,
    selected: Boolean,
    mark: ChoiceMark? = null,
    editSelected: String? = null,
    maxLines: Int = Int.MAX_VALUE,
    compact: Boolean = false,
    trailing: (@Composable () -> Unit)? = null,
    onClick: () -> Unit
) {
    val colors = palette
    val (ink, fill) = remember(colors, selected) {
        if (selected) colors.menuSelection() else colors.onSurface to Color.Transparent
    }
    // Android omits ACTION_CLICK on a checked radio button. Some menus also
    // let the user open the editor for the currently selected item.
    val source = remember { MutableInteractionSource() }
    val action = if (selected && editSelected != null)
        Modifier.clickable(source, null, role = Role.Button, onClickLabel = editSelected, onClick = onClick)
    else Modifier.selectable(selected, source, null, role = Role.RadioButton, onClick = onClick)
    MenuRow(label, mark, ink, if (glassComponents) Color.Transparent else fill, selected,
        Modifier.menuFeedback(source, selected = selected).then(action), maxLines, trailing, compact)
}

internal fun ColorScheme.menuActionInk(danger: Boolean): Color =
    if (danger) readableInk(error, surfaceContainerHigh) else onSurface

@Composable
internal fun LiteMenuAction(
    icon: Int, label: String, danger: Boolean = false, enabled: Boolean = true, onClick: () -> Unit
) {
    val source = remember { MutableInteractionSource() }
    val action = Modifier.menuFeedback(source, enabled, danger = danger)
        .clickable(source, null,
            enabled = enabled, role = Role.Button, onClick = onClick)
        .then(if (enabled) Modifier else Modifier.graphicsLayer { alpha = .46f })
    MenuRow(label, ChoiceMark.Icon(icon, monochrome = true), palette.menuActionInk(danger),
        Color.Transparent, false, action)
}

@Composable
internal fun LiteMenuDivider() {
    HorizontalDivider(Modifier.padding(horizontal = 14.dp), color = palette.onSurface.copy(alpha = .09f))
}

@Composable
private fun MenuRow(
    label: String, mark: ChoiceMark?, ink: Color, fill: Color, selected: Boolean, modifier: Modifier,
    maxLines: Int = Int.MAX_VALUE, trailing: (@Composable () -> Unit)? = null, compact: Boolean = false
) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = if (compact) 4.dp else 6.dp).clip(RoundedCornerShape(12.dp))
            .background(fill)
            .then(modifier)
            .heightIn(min = if (compact) 40.dp else 48.dp)
            .padding(horizontal = if (compact) 9.dp else 12.dp, vertical = if (compact) 5.dp else 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(if (compact) 6.dp else 10.dp)
    ) {
        if (mark != null) SelectMark(mark)
        Text(
            label,
            Modifier.weight(1f),
            fontSize = 13.5.sp,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = maxLines, overflow = TextOverflow.Ellipsis, color = ink
        )
        trailing?.invoke()
        if (selected) Glyph(R.drawable.ic_tick_02, size = 16.dp)
    }
}

@Composable
fun ChoiceMenu(title: String, options: List<String>, selected: Int, searchable: Boolean = false,
               onCanvas: Boolean = false, choose: (Int) -> Unit) {
    if (glassComponents && !searchable && options.size <= 32) {
        if (title.isBlank()) GlassChoice(options, selected, fill = true, choose = choose)
        else SettingRow(title) { GlassChoice(options, selected, choose = choose) }
        return
    }
    var open by remember { mutableStateOf(false) }
    var width by remember { mutableIntStateOf(0) }
    val trigger = if (title.isBlank()) Modifier.onSizeChanged { width = it.width } else Modifier
    ChoiceAnchor(title, options.getOrNull(selected) ?: "—", open, { open = true }, trigger, onCanvas) {
        if (open && (searchable || options.size > 32)) {
            LiteDialog(title, { open = false }, stringResource(R.string.cancel), secure = true) {
                var query by remember { mutableStateOf("") }
                LiteField(query, stringResource(R.string.search), search = true) { query = it }
                val matches = remember(options, query) {
                    options.indices.filter { options[it].contains(query.trim(), ignoreCase = true) }
                }
                if (matches.isEmpty()) Caption(stringResource(R.string.no_results))
                key(query) {
                    LazyColumn(Modifier.fillMaxWidth().heightIn(max = 340.dp)) {
                        items(matches, key = { it }) { i ->
                            LiteMenuOption(options[i], i == selected) { open = false; choose(i) }
                        }
                    }
                }
            }
        } else LitePopupMenu(open, { open = false }, if (width > 0 && title.isBlank())
            Modifier.width(with(LocalDensity.current) { width.toDp() }) else Modifier) {
            options.forEachIndexed { i, option ->
                LiteMenuOption(option, i == selected) { open = false; choose(i) }
            }
        }
    }
}

@Composable
internal fun ChoiceAnchor(
    title: String, label: String, open: Boolean, show: () -> Unit,
    modifier: Modifier = Modifier, onCanvas: Boolean = false,
    menu: @Composable () -> Unit
) {
    if (title.isBlank()) {
        Box(Modifier.fillMaxWidth().heightIn(min = SettingHeight), contentAlignment = Alignment.CenterStart) {
            SelectTrigger(label, open, modifier = modifier.fillMaxWidth(), fill = true, onCanvas = onCanvas, onClick = show)
            menu()
        }
    } else SettingRow(title, open = show) {
        SelectTrigger(label, open, modifier = modifier, onCanvas = onCanvas, onClick = show)
        menu()
    }
}

@Composable
internal fun ConfirmActions(
    confirmLabel: String,
    onCancel: () -> Unit,
    enabled: Boolean,
    tone: Tone = Tone.Primary,
    fullWidth: Boolean = true,
    onConfirm: () -> Unit
) {
    DialogFooter(fullWidth = fullWidth) {
        DialogAction(onCancel, tone = Tone.Plain) { Text(stringResource(R.string.cancel)) }
        DialogAction(onConfirm, enabled = enabled, tone = tone) { Text(confirmLabel) }
    }
}

// 共用较长文案所需的宽度。约束不足时等分整行，大字号换行时两侧同步增高。
@Composable
internal fun DialogFooter(
    divided: Boolean = false,
    fullWidth: Boolean = true,
    actions: @Composable RowScope.() -> Unit
) {
    if (divided) HorizontalDivider(color = palette.outlineVariant)
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) {
        DialogButtons(if (fullWidth) Modifier.fillMaxWidth() else Modifier, actions)
    }
}

@Composable
internal fun DialogButtons(
    modifier: Modifier = Modifier, actions: @Composable RowScope.() -> Unit
) {
    Row(modifier.width(IntrinsicSize.Max).height(IntrinsicSize.Min),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically, content = actions)
}

@Composable
internal fun RowScope.DialogAction(
    onClick: () -> Unit,
    enabled: Boolean = true,
    tone: Tone = Tone.Primary,
    content: @Composable RowScope.() -> Unit
) {
    if (glassComponents) {
        GlassModalAction(onClick, tone, enabled, content)
        return
    }
    ProvideTextStyle(LocalTextStyle.current.copy(textAlign = TextAlign.Center)) {
        LiteAction(onClick, Modifier.weight(1f).widthIn(min = 80.dp).fillMaxHeight(),
            enabled = enabled, tone = tone, content = content)
    }
}

internal data class NoticeColors(val background: Color, val text: Color, val badge: Color)

// 语义色独立于控件主色，底色和文字一起随界面明暗切换。
internal fun noticeColors(kind: NoticeKind, dark: Boolean): NoticeColors = if (dark) when (kind) {
    NoticeKind.Normal -> NoticeColors(Color(0xff233147), Color(0xffedf4ff), Color(0xff606060))
    NoticeKind.Success -> NoticeColors(Color(0xff173731), Color(0xffc2f3dc), Color(0xff148466))
    NoticeKind.Failure -> NoticeColors(Color(0xff422632), Color(0xffffdbe1), Color(0xffcc3e58))
    NoticeKind.Warning -> NoticeColors(Color(0xff3b301d), Color(0xffffe6af), Color(0xff966010))
    NoticeKind.Danger -> NoticeColors(Color(0xff472520), Color(0xffffe2d9), Color(0xffb74027))
    NoticeKind.Confirm -> NoticeColors(Color(0xff2d2c49), Color(0xffe5e1ff), Color(0xff6355bd))
} else when (kind) {
    NoticeKind.Normal -> NoticeColors(Color.White, Color(0xff1e293b), Color(0xff555555))
    NoticeKind.Success -> NoticeColors(Color(0xffe7f8f0), Color(0xff126449), Color(0xff0a8061))
    NoticeKind.Failure -> NoticeColors(Color(0xffffeff1), Color(0xffa72540), Color(0xffc53050))
    NoticeKind.Warning -> NoticeColors(Color(0xfffff6df), Color(0xff78500d), Color(0xff90610d))
    NoticeKind.Danger -> NoticeColors(Color(0xfffff1eb), Color(0xff9f321c), Color(0xffbf4123))
    NoticeKind.Confirm -> NoticeColors(Color(0xfff1efff), Color(0xff4b3da0), Color(0xff6252be))
}

@Composable
internal fun Capsule(notice: Notice, modifier: Modifier, actions: (@Composable RowScope.() -> Unit)? = null) {
    val colors = noticeColors(notice.kind, palette.isDark)
    val shape = if (actions == null) RoundedCornerShape(21.dp) else CircleShape
    Surface(modifier.semantics { liveRegion = LiveRegionMode.Polite }, shape = shape,
        color = colors.background, contentColor = colors.text,
        border = BorderStroke(1.dp, colors.badge.copy(.14f)), shadowElevation = 5.dp) {
        val padding = if (actions == null) PaddingValues(start = 10.dp, end = 16.dp, top = 8.dp, bottom = 8.dp)
            else PaddingValues(start = 10.dp, end = 4.dp)
        Row(Modifier.heightIn(min = if (actions == null) 40.dp else 48.dp).padding(padding),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(if (actions == null) 9.dp else 6.dp)) {
            Box(Modifier.size(24.dp).background(colors.badge, CircleShape), contentAlignment = Alignment.Center) {
                when (notice.kind) {
                    NoticeKind.Success -> Glyph(R.drawable.ic_tick_02, size = 15.dp, onFill = colors.badge)
                    NoticeKind.Failure -> Glyph(R.drawable.ic_cancel_01, size = 15.dp, onFill = colors.badge)
                    else -> Text(when (notice.kind) {
                        NoticeKind.Normal -> "i"
                        NoticeKind.Confirm -> "?"
                        else -> "!"
                    }, color = Color.White, fontWeight = FontWeight.Bold, fontSize = 14.sp, lineHeight = 16.sp)
                }
            }
            Text(notice.message, Modifier.weight(1f, fill = false), fontSize = 14.sp,
                maxLines = if (actions == null) Int.MAX_VALUE else 1, overflow = TextOverflow.Ellipsis,
                lineHeight = 19.sp, fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Start)
            actions?.invoke(this)
        }
    }
}

// 诊断列表提供独立的滚动空间，标题和关闭入口始终可见。
@Composable
internal fun ToolDialog(title: String,close: () -> Unit, secure: Boolean = false, content: @Composable ColumnScope.() -> Unit) {
    val properties = modalProperties(secure)
    if (glassComponents) {
        GlassModal(title, stringResource(R.string.close_panel), close, properties, wide = true, body = content)
        return
    }
    Dialog(close, properties = properties) {
        NoticeOverlay()
        LiteOverlay(Modifier.padding(12.dp).widthIn(max = 800.dp).fillMaxWidth().fillMaxHeight(.94f)
            .semantics { paneTitle = title }, shape = panelShape) {
            Column(Modifier.padding(bottom = 10.dp)) {
                ModalHeader(title, close, stringResource(R.string.close_panel))
                val scroll = rememberScrollState()
                Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).scrollBar(scroll).verticalScroll(scroll),
                    verticalArrangement = Arrangement.spacedBy(8.dp),content = content)
            }
        }
    }
}

@Composable
internal fun SettingDivider() {
    HorizontalDivider(thickness = 1.dp, color = palette.outlineVariant)
}

internal fun brandSize(rail: Boolean, about: Boolean) = when {
    about -> if (rail) 56.dp else 48.dp
    rail -> 30.dp
    else -> 25.dp
}

@Composable
internal fun BrandMark(about: Boolean = false) {
    Image(painterResource(R.drawable.ic_clash_lite), null, Modifier.requiredSize(brandSize(LocalPageFrame.current.rail, about)))
}

@Composable
internal fun PageHeader(page: Page, actions: @Composable RowScope.() -> Unit = {}) {
    PageHeader(page.title, actions)
}

@Composable
internal fun PageHeader(title: Int, actions: @Composable RowScope.() -> Unit = {}) {
    val label = stringResource(title)
    val task = headerTaskVisible()
    val windowWidth = if (task) LocalWindowInfo.current.containerSize.width else 0
    val style = LocalTextStyle.current.copy(color = LocalContentColor.current, fontWeight = FontWeight.SemiBold,
        fontSize = 18.sp, lineHeight = 27.sp, letterSpacing = (-.4).sp)
    val minimum = if (task) with(LocalDensity.current) { 172.dp.roundToPx() }
        else rememberTextMeasurer().measure(label, style, maxLines = 1, softWrap = false).size.width
    // Preserve full touch targets. Only move tools below the heading when the
    // translated title cannot fit at the minimum font size, including font scale.
    Layout(modifier = Modifier.pageHeaderInsets().fillMaxWidth().heightIn(min = 52.dp), content = {
        BrandMark()
        if (task) HeaderTask()
        else BasicText(label, Modifier.semantics { heading() }, style = style,
            autoSize = TextAutoSize.StepBased(18.sp, 21.sp, .5.sp),
            maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
        Row(Modifier.horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically,
            content = actions)
    }) { children, constraints ->
        val loose = constraints.copy(minWidth = 0, minHeight = 0)
        val logo = children[0].measure(loose)
        val tools = children[2].measure(loose)
        val width = constraints.maxWidth
        val leading = logo.width + 8.dp.roundToPx()
        val available = (width - leading).coerceAtLeast(0)
        val stacked = headerNeedsSecondRow(available, minimum, tools.width)
        val textWidth = if (stacked) available else (available - tools.width).coerceAtLeast(0)
        val heading = children[1].measure(loose.copy(maxWidth = textWidth))
        val line = maxOf(logo.height, heading.height)
        val height = constraints.constrainHeight(if (stacked) line + tools.height else maxOf(line, tools.height))
        layout(width, height) {
            val center = (if (stacked) height - tools.height else height) / 2
            logo.placeRelative(0, center - logo.height / 2)
            // 按实际窗口定位。侧栏、分屏和单侧开孔都可能让页头中心偏离窗口中心。
            val start = if (task) {
                val left = coordinates?.positionInWindow()?.x?.roundToInt()
                val origin = if (left != null && layoutDirection == LayoutDirection.Rtl) windowWidth - left - width else left
                val middle = if (origin != null && windowWidth > 0) windowWidth / 2 - origin else width / 2
                centeredStart(middle, heading.width, leading, leading + textWidth)
            } else leading
            // 横滑进度提示时需要覆盖两侧的图标，避免关闭按钮压在移动的文字上。
            heading.placeRelative(start, center - heading.height / 2, zIndex = if (task) 1f else 0f)
            tools.placeRelative(width - tools.width, if (stacked) height - tools.height else (height - tools.height) / 2)
        }
    }
}

internal fun headerNeedsSecondRow(available: Int, minimumTitle: Int, tools: Int): Boolean =
    tools > 0 && minimumTitle > available - tools
