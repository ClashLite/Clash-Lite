package app.clashlite.ui

import android.os.Build
import android.view.View
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.material3.ColorScheme
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import app.clashlite.R
import com.kyant.backdrop.backdrops.LayerBackdrop
import com.kyant.backdrop.backdrops.layerBackdrop
import com.kyant.backdrop.backdrops.rememberLayerBackdrop
import io.github.ershisiqiaomingyue.liquidglass.components.GlassTabItem
import io.github.ershisiqiaomingyue.liquidglass.components.GlassTabs
import io.github.ershisiqiaomingyue.liquidglass.core.*

internal val glassComponents @Composable get() = LocalComponentStyle.current === GlassComponentStyle

internal fun glassColors(dark: Boolean): GlassColors = if (dark) GlassColors.Dark else GlassColors.Light

// 自绘内容与组件库共享明暗色板，测速与状态保留各自语义色。
internal fun GlassColors.materialColors(): ColorScheme {
    val base = liteColors(isDark)
    val panel = panelBg
    val selected = accentVibrant.copy(alpha = if (isDark) .22f else .11f).compositeOver(panel)
    val muted = readableInk(textMuted, panel)
    val control = well.compositeOver(panel)
    return base.copy(
        background = pageBg, onBackground = text, surface = panel, onSurface = text,
        onSurfaceVariant = muted, surfaceContainerLow = control,
        surfaceContainer = well.compositeOver(control), surfaceContainerHigh = control,
        outlineVariant = panelBorder, outline = hairline,
        primary = accentVibrant,
        onPrimary = Color.White,
        primaryContainer = selected, onPrimaryContainer = readableInk(accentVibrant, selected),
        error = readableInk(danger, panel), tertiary = readableInk(success, panel)
    )
}

// 仅绑定语义相同的通用图标。应用标志、国旗和需要语义着色的图形仍由原资源提供。
internal fun glassGlyph(id: Int): ImageVector? = when (id) {
    R.drawable.ic_home_01 -> GlassIcons.Home
    R.drawable.ic_profile_card -> GlassIcons.Feed
    R.drawable.ic_rss -> GlassIcons.Radio
    R.drawable.ic_power -> GlassIcons.Power
    R.drawable.ic_sorting_05 -> GlassIcons.Sort
    R.drawable.ic_backup -> GlassIcons.Archive
    R.drawable.ic_storage_card -> GlassIcons.Database
    R.drawable.ic_favorite -> GlassIcons.Star
    R.drawable.ic_arrow_up_line -> GlassIcons.ArrowUp
    R.drawable.ic_arrow_down_line -> GlassIcons.ArrowDown
    R.drawable.ic_search_01 -> GlassIcons.Search
    R.drawable.ic_refresh -> GlassIcons.Refresh
    R.drawable.ic_cancel_01 -> GlassIcons.Close
    R.drawable.ic_arrow_down_01 -> GlassIcons.ChevronDown
    R.drawable.ic_arrow_right_01 -> GlassIcons.ChevronRight
    R.drawable.ic_arrow_up_01 -> GlassIcons.ChevronUp
    R.drawable.ic_arrow_up_right -> GlassIcons.ArrowUpRight
    R.drawable.ic_tick_02 -> GlassIcons.Check
    R.drawable.ic_plus_sign -> GlassIcons.Plus
    R.drawable.ic_delete_02 -> GlassIcons.Trash
    R.drawable.ic_pencil -> GlassIcons.Edit
    R.drawable.ic_list -> GlassIcons.List
    R.drawable.ic_grid -> GlassIcons.Grid
    R.drawable.ic_globe_02 -> GlassIcons.Globe
    R.drawable.ic_qr_code -> GlassIcons.QrCode
    R.drawable.ic_clipboard -> GlassIcons.Clipboard
    R.drawable.ic_copy -> GlassIcons.Copy
    R.drawable.ic_link_01 -> GlassIcons.Link
    R.drawable.ic_filter -> GlassIcons.Filter
    R.drawable.ic_shield -> GlassIcons.Shield
    R.drawable.ic_layers -> GlassIcons.Layers
    R.drawable.ic_more -> GlassIcons.MoreHorizontal
    R.drawable.ic_settings_02 -> GlassIcons.Settings
    R.drawable.ic_sliders_horizontal -> GlassIcons.Sliders
    R.drawable.ic_folder_open -> GlassIcons.FolderOpen
    R.drawable.ic_flash -> GlassIcons.Bolt
    R.drawable.ic_eye -> GlassIcons.Eye
    R.drawable.ic_eye_off -> GlassIcons.EyeOff
    R.drawable.ic_clock -> GlassIcons.Clock
    R.drawable.ic_server_stack_01 -> GlassIcons.Server
    R.drawable.ic_code -> GlassIcons.Code
    R.drawable.ic_device_phone -> GlassIcons.Smartphone
    R.drawable.ic_activity -> GlassIcons.Activity
    else -> null
}

// 卡片只看静态光场，浮层才看其下方的列表。三者不共享含有正文的采样源。
internal enum class SurfaceArea {
    Home, Cards, Dock, Tabs;

    fun accepts(part: ComponentPart) = when (this) {
        Home, Cards -> false // 直接使用 GlassButton / GlassCard，避免重复绘制材质。
        Dock -> part == ComponentPart.Navigation || part == ComponentPart.NavigationIndicator
        Tabs -> part == ComponentPart.SegmentTrack || part == ComponentPart.SegmentIndicator
    }
}

internal class SurfaceLayer(val area: SurfaceArea, val backdrop: LayerBackdrop?, val owner: View? = null) {
    val source = if (backdrop == null) Modifier else Modifier.layerBackdrop(backdrop)
}

private val LocalSurfaceLayer = compositionLocalOf<SurfaceLayer?> { null }

// 共享背景只画中性光。选中颜色由卡片本身绘制，不能透到普通卡片上。
private fun DrawScope.cardReflections(dark: Boolean) {
    if (size.isEmpty()) return
    drawRect(if (dark) Color(0xff222222) else Color.White)
    val radius = size.minDimension * .86f
    val reflection = if (dark) Color.White.copy(alpha = .035f) else Color.Black.copy(alpha = .025f)
    val stops = listOf(reflection, reflection.copy(alpha = 0f))
    drawRect(Brush.radialGradient(stops,
        Offset(size.width * .12f, size.height * .22f), radius))
    drawRect(Brush.radialGradient(stops,
        Offset(size.width * .90f, size.height * .81f), radius))
}

internal fun GlassColors.panelTint(highlighted: Boolean): Color? =
    if (highlighted) liteColors(isDark).selectionTint else null

@Composable
internal fun rememberSurfaceLayer(
    area: SurfaceArea, enabled: Boolean = true, sample: Boolean = true
): SurfaceLayer? {
    if (!enabled || !glassComponents) return null
    // 低版本和软件绘制直接使用库的静态材质，不分配离屏图层。
    val supported = sample && Build.VERSION.SDK_INT >= 31 && LocalView.current.isHardwareAccelerated &&
        GlassTheme.rendering != GlassRendering.Basic
    val cards = area == SurfaceArea.Cards
    val owner = if (supported && (!cards || GlassTheme.rendering == GlassRendering.Refraction))
        LocalView.current else null
    val backdrop = if (owner != null) {
        if (cards) {
            val dark = GlassTheme.colors.isDark
            key(dark) { rememberLayerBackdrop { cardReflections(dark) } }
        } else rememberLayerBackdrop { drawContent() }
    } else null
    return remember(area, backdrop, owner) { SurfaceLayer(area, backdrop, owner) }
}

@Composable
internal fun cardBackdrop(): LayerBackdrop? {
    val layer = LocalSurfaceLayer.current ?: return null
    if (layer.area != SurfaceArea.Cards || layer.backdrop == null) return null
    // Dialog 和 Popup 可以继承组合上下文，但 Android 窗口不同，不能跨窗口采样。
    return layer.backdrop.takeIf { layer.owner === LocalView.current }
}

@Composable
internal fun SurfaceOverlay(layer: SurfaceLayer?, content: @Composable () -> Unit) {
    CompositionLocalProvider(LocalSurfaceLayer provides layer, content = content)
}

@Composable
internal fun pageCanvasColor(): Color = palette.background

// 让控件只读自己所在的背景，避免把其他页面或弹出的列表误当成采样源。
@Composable
internal fun GlassLayer(area: SurfaceArea, content: @Composable () -> Unit) {
    val source = LocalSurfaceLayer.current?.takeIf { it.area == area }?.backdrop
    CompositionLocalProvider(LocalGlassBackdrop provides source, content = content)
}

@Composable
internal fun GlassSegmentRow(labels: List<String>, selected: Int, modifier: Modifier, compact: Boolean,
                             icons: List<Pair<Int, Boolean>>?, choose: (Int) -> Unit) {
    val tabs = remember(labels, icons) {
        labels.mapIndexed { index, label ->
            GlassTabItem(index.toString(), label, icons?.getOrNull(index)?.first?.let(::glassGlyph))
        }
    }
    GlassLayer(SurfaceArea.Tabs) {
        GlassTabs(items = tabs, selectedIndex = selected, onSelectedIndexChange = choose,
            modifier = modifier, size = if (compact) GlassSize.Md else GlassSize.Lg)
    }
}

// 透镜滑动会消耗横向手势。超宽分组交给原滚动条，分行时不能把 -1 强制选为第一个。
internal fun useGlassTabs(selected: Int, enabled: Boolean, unsupportedIcons: Boolean, scrolls: Boolean, fontScale: Float) =
    enabled && selected >= 0 && !unsupportedIcons && !scrolls && fontScale <= 1.2f

// 光晕单独绘制一次。电源和节点条只采样它们下方的画布，避免把自身录入背景。
@Composable
internal fun PageCanvas(
    insets: WindowInsets, isHome: Boolean, modifier: Modifier = Modifier,
    content: @Composable BoxScope.() -> Unit
) {
    val background = rememberSurfaceLayer(if (isHome) SurfaceArea.Home else SurfaceArea.Cards)
    val glass = LocalComponentStyle.current === GlassComponentStyle
    val page = pageCanvasColor()
    if (!glass) {
        Box(Modifier.fillMaxSize().background(page)) {
            if (isHome) Spacer(Modifier.matchParentSize().then(modifier))
            Box(Modifier.fillMaxSize().windowInsetsPadding(insets), content = content)
        }
        return
    }
    // 输入框、按钮和开关沿用轻量纯色宿主，只有页面卡片与首页透镜会读这张背景。
    GlassBackdropHost(backgroundColor = page) {
        if (isHome || background?.backdrop != null) Spacer(Modifier.matchParentSize()
            .then(background?.source ?: Modifier).background(page).then(modifier))
        SurfaceOverlay(background) { Box(Modifier.fillMaxSize().windowInsetsPadding(insets), content = content) }
    }
}

@Composable
internal fun usesSurfaceLayer(part: ComponentPart) =
    LocalSurfaceLayer.current?.area?.accepts(part) == true

internal object GlassComponentStyle : ComponentStyle {
    @Composable
    override fun Modifier.surface(spec: ComponentSurface): Modifier {
        val layer = LocalSurfaceLayer.current
        if (layer == null || !layer.area.accepts(spec.part)) return glassControl(spec)
        val indicator = spec.part == ComponentPart.NavigationIndicator || spec.part == ComponentPart.SegmentIndicator
        val floating = spec.part == ComponentPart.Navigation || spec.part == ComponentPart.SegmentTrack
        val pressed = spec.interactions?.collectIsPressedAsState()?.value == true
        val opacity = when {
            indicator -> .88f
            layer.backdrop == null -> .92f
            palette.isDark -> .58f
            else -> .46f
        }
        // 取样层只包含前景。用画布色垫住透明区域，避免未模糊的原文从玻璃背后穿出。
        val base = if (floating && layer.backdrop != null) background(pageCanvasColor(), spec.shape) else this
        return base.liquidGlass(
            shape = spec.shape,
            surface = if (indicator) GlassSurface.Liquid else GlassSurface.Hybrid,
            material = GlassMaterial.Clear,
            tintColor = spec.fill.copy(alpha = opacity),
            isFloating = spec.part == ComponentPart.Navigation,
            isPressed = spec.enabled && pressed,
            backdrop = layer.backdrop,
            customBlur = if (indicator) 10.dp else 18.dp,
            borderAlphaMultiplier = if (indicator) .60f else if (floating) .72f else 1f
        ).clip(spec.shape)
    }
}
