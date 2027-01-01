package app.clashlite.ui

import android.os.Build
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.material3.ColorScheme
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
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

internal fun glassColors(dark: Boolean, accent: Int): GlassColors {
    val colors = if (dark) GlassColors.Dark else GlassColors.Light
    if (accent == 0) return colors
    val custom = Color(accent).copy(alpha = 1f)
    return colors.copy(accent = custom, accentVibrant = custom)
}

// 同一页里的自绘内容、系统容器和库组件共享一套中性色。测速与状态色不跟随用户强调色。
internal fun GlassColors.materialColors(): ColorScheme {
    val base = liteColors(isDark, 0)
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
        onPrimary = if (accentVibrant == GlassColors.Light.accentVibrant ||
            accentVibrant == GlassColors.Dark.accentVibrant) Color.White else contrastInk(accentVibrant),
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

// 只有这些浮层需要实时取样。普通控件透出底下的颜色，不录入列表或其他窗口。
internal enum class SurfaceArea {
    Home, Dock, Tabs;

    fun accepts(part: ComponentPart) = when (this) {
        Home -> false // 首页直接使用 GlassButton，避免给同一透镜重复绘制材质。
        Dock -> part == ComponentPart.Navigation || part == ComponentPart.NavigationIndicator
        Tabs -> part == ComponentPart.SegmentTrack || part == ComponentPart.SegmentIndicator
    }
}

internal class SurfaceLayer(val area: SurfaceArea, val backdrop: LayerBackdrop?) {
    val source = if (backdrop == null) Modifier else Modifier.layerBackdrop(backdrop)
}

private val LocalSurfaceLayer = compositionLocalOf<SurfaceLayer?> { null }

@Composable
internal fun rememberSurfaceLayer(
    area: SurfaceArea, enabled: Boolean = true, sample: Boolean = true
): SurfaceLayer? {
    if (!enabled || !glassComponents) return null
    // 低版本和软件绘制直接使用库的静态材质，不分配离屏图层。
    val backdrop = if (sample && Build.VERSION.SDK_INT >= 31 && LocalView.current.isHardwareAccelerated &&
        GlassTheme.rendering != GlassRendering.Basic) {
        rememberLayerBackdrop { drawContent() }
    } else null
    return remember(area, backdrop) { SurfaceLayer(area, backdrop) }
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
    val home = rememberSurfaceLayer(SurfaceArea.Home, enabled = isHome)
    val glass = LocalComponentStyle.current === GlassComponentStyle
    val page = pageCanvasColor()
    if (!glass) {
        Box(Modifier.fillMaxSize().background(page)) {
            if (isHome) Spacer(Modifier.matchParentSize().then(modifier))
            Box(Modifier.fillMaxSize().windowInsetsPadding(insets), content = content)
        }
        return
    }
    // 纯色宿主只提供画布颜色。首页光晕单独供电源和节点选择器取样。
    GlassBackdropHost(backgroundColor = page) {
        if (isHome) Spacer(Modifier.matchParentSize().then(home?.source ?: Modifier)
            .background(page).then(modifier))
        SurfaceOverlay(home) { Box(Modifier.fillMaxSize().windowInsetsPadding(insets), content = content) }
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
