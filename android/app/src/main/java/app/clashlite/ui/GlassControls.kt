package app.clashlite.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.Alignment
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.platform.ViewConfiguration
import androidx.compose.ui.semantics.*
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.*
import io.github.ershisiqiaomingyue.liquidglass.components.*
import io.github.ershisiqiaomingyue.liquidglass.core.*

@Composable
internal fun GlassPanel(
    modifier: Modifier, highlighted: Boolean, padding: PaddingValues, spacing: Dp = 0.dp,
    shape: Shape = panelShape, onClick: (() -> Unit)? = null, content: @Composable ColumnScope.() -> Unit
) {
    val target = if (onClick == null) modifier else modifier.clip(shape).clickable(onClick = onClick)
    val plane = cardBackdrop()
    val tint = GlassTheme.colors.panelTint(highlighted)
    val wash = if (tint == null) Modifier else Modifier.panelWash(tint, shape)
    // 共享页面的静态背景。Clear 不做逐卡高斯模糊，低版本与独立窗口使用静态材质。
    CompositionLocalProvider(
        LocalGlassBackdrop provides plane,
        LocalGlassLighting provides if (plane == null) GlassLighting.Reference else GlassLighting.Studio
    ) {
        GlassCard(modifier = target.fillMaxWidth(), shape = shape, contentPadding = PaddingValues(0.dp),
            surface = if (plane == null) GlassSurface.Hybrid else GlassSurface.Clear) {
            // 内部的按钮、下拉框和嵌套面板不重复折射页面背景。
            CompositionLocalProvider(LocalGlassBackdrop provides null, LocalGlassLighting provides GlassLighting.Reference) {
                SurfaceOverlay(null) {
                    Column(Modifier.fillMaxWidth().then(wash).padding(padding),
                        verticalArrangement = Arrangement.spacedBy(spacing), content = content)
                }
            }
        }
    }
}

@Composable
internal fun Modifier.nodeRowFill(selected: Boolean): Modifier {
    if (!glassComponents) return background(if (selected) palette.primaryContainer else palette.surface)
    val tint = GlassTheme.colors.panelTint(selected) ?: return this
    return panelWash(tint)
}

@Composable
internal fun GlassAction(
    click: () -> Unit, modifier: Modifier, enabled: Boolean, tone: Tone, icon: Int?, compact: Boolean,
    content: @Composable RowScope.() -> Unit
) {
    val size = if (compact) GlassSize.Sm else GlassSize.Md
    val solid = tone == Tone.Primary || tone == Tone.Accent
    val ink = when {
        solid -> palette.onPrimary
        tone == Tone.Danger -> palette.error
        tone == Tone.Link -> palette.onPrimaryContainer
        else -> GlassTheme.colors.text
    }
    GlassButton(onClick = click, enabled = enabled, size = size,
        modifier = modifier.widthIn(min = 48.dp).padding(vertical = (48.dp - size.height) / 2),
        contentPadding = PaddingValues(horizontal = if (compact) 13.dp else 16.dp),
        material = if (solid) GlassMaterial.Tinted else GlassMaterial.Clear,
        contentColor = ink) {
        CompositionLocalProvider(LocalContentColor provides ink) {
            ProvideTextStyle(MaterialTheme.typography.labelLarge.copy(
                fontWeight = if (solid) FontWeight.SemiBold else FontWeight.Medium,
                color = ink, fontSize = size.fontSize, lineHeight = 18.sp, letterSpacing = 0.sp
            )) {
                if (icon != null) Glyph(icon, size = 16.dp, onFill = if (solid) palette.primary else null)
                content()
            }
        }
    }
}

// 页面操作默认裸图标，浮层里的关闭和操作按钮保留可见底面。
private val LocalFramedTools = staticCompositionLocalOf { false }

@Composable
internal fun GlassTool(
    icon: Int, label: String, enabled: Boolean, compact: Boolean, loading: Boolean,
    checked: Boolean? = null, close: Boolean = false, click: () -> Unit
) {
    val framed = close || LocalFramedTools.current
    val size = when {
        framed && (compact || close) -> GlassSize.Sm
        compact || framed -> GlassSize.Md
        else -> GlassSize.Lg
    }
    val padding = if (framed) (if (close) 8.dp else 4.dp) else 0.dp
    val marker = if (checked == null) Modifier else Modifier.semantics {
        role = Role.Checkbox
        toggleableState = ToggleableState(checked)
    }
    var pulse by remember(icon) { mutableIntStateOf(0) }
    GlassIconButton(onClick = { pulse++; click() }, modifier = marker.padding(padding),
        contentDescription = label, enabled = enabled, size = size, framed = framed,
        material = if (checked == true) GlassMaterial.Tinted else GlassMaterial.Clear,
        tintColor = if (checked == true) palette.primaryContainer else null,
        iconContent = {
            if (loading) GlassLoader(Modifier.size(17.dp))
            else Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Glyph(icon, size = if (compact || close) 17.dp else 20.dp,
                    animationKey = pulse.takeIf { it > 0 })
                if (!framed && checked == true) Spacer(Modifier.align(Alignment.BottomCenter).padding(bottom = 6.dp)
                    .size(4.dp).background(palette.primary, CircleShape))
            }
        })
}

@Composable
internal fun GlassFilter(
    label: String, active: Boolean, icon: Int?, exclusive: Boolean, click: () -> Unit
) {
    val state = Modifier.semantics {
        if (exclusive) {
            role = Role.RadioButton
            selected = active
        } else {
            role = Role.Checkbox
            toggleableState = ToggleableState(active)
        }
    }
    GlassButton(onClick = click, modifier = state.widthIn(min = 48.dp).padding(vertical = 8.dp),
        size = GlassSize.Sm, material = if (active) GlassMaterial.Tinted else GlassMaterial.Clear,
        text = label, icon = icon?.let(::glassGlyph), contentColor = if (active) palette.onPrimary else null)
}

internal fun TagTone.glassTone() = when (this) {
    TagTone.Accent -> GlassTagTone.Accent
    TagTone.Muted -> GlassTagTone.Neutral
    TagTone.Positive -> GlassTagTone.Success
    TagTone.Pending -> GlassTagTone.Warning
}

@Composable
internal fun GlassStatus(label: String, tone: TagTone, showDot: Boolean) {
    GlassTag(label, tone = tone.glassTone(), showDot = showDot,
        size = if (showDot) GlassBadgeSize.Lg else GlassBadgeSize.Md, maxLines = if (showDot) 1 else 2)
}

@Composable
internal fun GlassStatus(label: String, ink: Color, fill: Color, modifier: Modifier = Modifier, maxLines: Int = 2) {
    GlassTag(label, modifier, containerColor = fill,
        contentColor = readableInk(ink, fill.compositeOver(palette.surface)), maxLines = maxLines)
}

@Composable
internal fun LiteLoader(modifier: Modifier, strokeWidth: Dp = 2.dp) {
    if (glassComponents) GlassLoader(modifier)
    else CircularProgressIndicator(modifier, strokeWidth = strokeWidth)
}

@Composable
internal fun BusyIndicator() {
    Box(Modifier.fillMaxWidth().heightIn(min = 24.dp), contentAlignment = Alignment.Center) {
        LiteLoader(Modifier.size(18.dp))
    }
}

@Composable
internal fun BatchCheck(checked: Boolean, enabled: Boolean, toggle: () -> Unit) {
    if (glassComponents) {
        Box(Modifier.clearAndSetSemantics { }) {
            GlassCheckbox(checked, { if (it != checked) toggle() }, enabled = enabled,
                variant = GlassCheckboxVariant.Circle)
        }
    } else LiteSwitch(checked, enabled)
}

@Composable
internal fun LitePill(
    label: String, ink: Color, fill: Color, modifier: Modifier = Modifier
) {
    if (glassComponents) GlassStatus(label, ink, fill, modifier, maxLines = 1)
    else Surface(modifier, shape = androidx.compose.foundation.shape.CircleShape, color = fill) {
        Text(label, Modifier.padding(horizontal = 9.dp, vertical = 3.dp), maxLines = 1,
            overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
            lineHeight = 16.sp, fontSize = 11.5.sp, fontWeight = FontWeight.SemiBold, color = ink)
    }
}

// 首页的流量面板和节点入口共用现有点击逻辑，保持数据与延迟语义色。
// 与底部导航共用主题材质。文字和图标留在采样层外，三个控件只采样首页光晕。
@Composable
private fun HomeLens(
    click: () -> Unit, modifier: Modifier, enabled: Boolean = true, inset: Dp = 0.dp,
    content: @Composable RowScope.() -> Unit
) {
    GlassLayer(SurfaceArea.Home) {
        GlassButton(click, modifier, size = GlassSize.Xl, surface = GlassTheme.surface,
            material = GlassMaterial.Clear, contentPadding = PaddingValues(horizontal = inset),
            enabled = enabled, content = content)
    }
}

@Composable
internal fun HomePowerButton(
    target: Dp, disc: Dp, label: String, enabled: Boolean, click: () -> Unit
) {
    // 视觉圆盘小于外侧呼吸光，点击范围仍覆盖整个电源区域。
    val config = LocalViewConfiguration.current
    val touch = remember(config, target) {
        object : ViewConfiguration by config {
            override val minimumTouchTargetSize = DpSize(target, target)
        }
    }
    CompositionLocalProvider(LocalViewConfiguration provides touch) {
        HomeLens(click, Modifier.size(disc).semantics { contentDescription = label }, enabled) {
            GlassIcon(GlassIcons.Power, modifier = Modifier.size((disc * .38f).coerceIn(21.dp, 44.dp)))
        }
    }
}

internal fun Density.speedPanelHeight(compact: Boolean): Dp {
    // Android 大字号会分别缩放标题和说明。先算两行各自的高度，再加留白。
    val number = if (compact) 24.sp else 32.sp
    val text = number.toDp() + 18.sp.toDp()
    return if (compact) maxOf(52.dp, text + 10.dp) else maxOf(72.dp, text + 22.dp)
}

@Composable
internal fun SpeedPanel(
    modifier: Modifier, title: String, compact: Boolean, details: () -> Unit, content: @Composable RowScope.() -> Unit
) {
    val spacing = Arrangement.spacedBy(10.dp)
    if (glassComponents) {
        val height = LocalDensity.current.speedPanelHeight(compact)
        HomeLens(details, modifier.height(height).semantics { onClick(label = title, action = null) },
            inset = if (compact) 8.dp else 12.dp) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = spacing, content = content)
        }
    } else Row(modifier.clip(controlShape).clickable(role = Role.Button, onClickLabel = title, onClick = details),
        horizontalArrangement = spacing, content = content)
}

@Composable
internal fun DirectionMark(download: Boolean) {
    if (glassComponents) {
        GlassIcon(if (download) GlassIcons.ArrowDown else GlassIcons.ArrowUp, modifier = Modifier.size(14.dp))
    } else Text(if (download) "↓" else "↑", color = palette.iconInk, fontWeight = FontWeight.Bold,
        fontSize = 13.sp, lineHeight = 17.sp)
}

@Composable
internal fun HomeNodeButton(
    expanded: Boolean, height: Dp, click: () -> Unit, content: @Composable RowScope.() -> Unit
) {
    val target = Modifier.fillMaxWidth().height(height).semantics {
        if (expanded) collapse { click(); true } else expand { click(); true }
    }
    HomeLens(click, target, inset = 16.dp) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(9.dp, Alignment.CenterHorizontally), content = content)
    }
}

// 宿主继续处理 FLAG_SECURE、系统返回、键盘和拖动。这里只切换窗口里的面板。
@Composable
internal fun LiteOverlay(
    modifier: Modifier, shape: Shape, elevation: Dp = 0.dp, fill: Color = palette.surface,
    content: @Composable () -> Unit
) {
    if (glassComponents) {
        GlassCard(modifier, shape = shape, surface = GlassSurface.Frosted,
            tintColor = fill.copy(alpha = .97f), isFloating = true, frostAmount = .84f,
            contentPadding = PaddingValues(0.dp)) {
            content()
        }
    } else Surface(modifier, shape = shape, color = fill, shadowElevation = elevation,
        tonalElevation = 0.dp, content = content)
}

@Composable
internal fun SheetBody(modifier: Modifier, shape: Shape, content: @Composable ColumnScope.() -> Unit) {
    if (glassComponents) GlassCard(modifier, shape = shape, contentPadding = PaddingValues(0.dp),
        tintColor = palette.surface) {
        CompositionLocalProvider(LocalFramedTools provides true) { content() }
    } else Column(modifier, content = content)
}

@Composable
internal fun GlassModal(
    title: String, dismiss: String, close: () -> Unit, properties: DialogProperties,
    wide: Boolean = false, actions: (@Composable RowScope.() -> Unit)? = null,
    body: @Composable ColumnScope.() -> Unit
) {
    CompositionLocalProvider(LocalFramedTools provides true) {
        GlassDialog(visible = true, onDismissRequest = close, title = title,
            modifier = Modifier.semantics { paneTitle = title },
            maxWidth = if (wide) 800.dp else 440.dp,
            maxHeight = if (wide) Dp.Infinity else 620.dp,
            properties = properties, titleTrailing = {
                NoticeOverlay()
                ModalClose(dismiss, close)
            }, actions = actions, content = body)
    }
}

@Composable
internal fun RowScope.GlassModalAction(
    click: () -> Unit, tone: Tone, enabled: Boolean, content: @Composable RowScope.() -> Unit
) {
    val primary = tone == Tone.Primary || tone == Tone.Accent
    GlassDialogButton(onClick = click, modifier = Modifier.weight(1f), primary = primary,
        destructive = tone == Tone.Danger, enabled = enabled) { ink ->
        val color = if (primary) palette.onPrimary else ink
        CompositionLocalProvider(LocalContentColor provides color) {
            ProvideTextStyle(MaterialTheme.typography.labelLarge.copy(color = color, fontSize = 14.sp,
                lineHeight = 19.sp, letterSpacing = 0.sp, fontWeight = FontWeight.SemiBold,
                textAlign = TextAlign.Center)) { content() }
        }
    }
}
