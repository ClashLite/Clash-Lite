package app.clashlite.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.interaction.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.*
import androidx.compose.foundation.shape.*
import androidx.compose.foundation.text.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.*
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.*
import androidx.compose.ui.text.input.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R

val controlShape = RoundedCornerShape(12.dp)
private val fieldShape = RoundedCornerShape(16.dp)
private val compactShape = RoundedCornerShape(10.dp)
enum class Tone { Primary, Secondary, Accent, Danger, Plain }

// 使用不透明底色，避免按钮叠在选中卡片、弹窗或磨砂区域时与背景混在一起。
internal fun ColorScheme.controlColors(tone: Tone, enabled: Boolean): Pair<Color, Color> {
    if (!enabled) return surfaceContainer to onSurfaceVariant.copy(.55f).compositeOver(surfaceContainer)
    return when (tone) {
        Tone.Primary -> primary to onPrimary
        Tone.Accent -> primaryContainer to onPrimaryContainer
        Tone.Secondary -> primary.copy(.12f).compositeOver(surface) to onPrimaryContainer
        Tone.Plain -> primary.copy(.075f).compositeOver(surface) to onPrimaryContainer
        Tone.Danger -> error.copy(.11f).compositeOver(surface) to error
    }
}

@Composable
internal fun Modifier.optionHover(): Modifier {
    val source = remember { MutableInteractionSource() }
    val hover by source.collectIsHoveredAsState()
    val tint by animateColorAsState(palette.primary.copy(if (hover) .10f else 0f), tween(110), label = "hover")
    return clip(controlShape).hoverable(source).background(tint)
}

@Composable
private fun Modifier.feedback(source: MutableInteractionSource, shape: Shape): Modifier {
    val pressed by source.collectIsPressedAsState()
    val focused by source.collectIsFocusedAsState()
    val hovered by source.collectIsHoveredAsState()
    val scale by animateFloatAsState(if (pressed) .966f else 1f, spring(.78f, 640f), label = "press")
    val ink = palette.primary
    return graphicsLayer { scaleX = scale; scaleY = scale }.clip(shape)
        .then(if (focused) Modifier.border(1.5.dp, ink, shape) else Modifier)
        .then(if (hovered) Modifier.drawWithContent {
            drawContent()
            drawRect(ink.copy(.10f))
        } else Modifier)
}

// 命中区域与可见底片独立计算。全局操作按钮统一全圆角胶囊、无硬描边、40 dp 高度。
@Composable
fun LiteAction(
    onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true,
    tone: Tone = Tone.Primary, icon: Int? = null, content: @Composable RowScope.() -> Unit
) {
    val c = palette
    val source = remember { MutableInteractionSource() }
    val (colorBg, rawInk) = c.controlColors(tone, enabled)
    val bg by animateColorAsState(colorBg, tween(130), label = "actionBg")
    val ink by animateColorAsState(rawInk, tween(130), label = "actionInk")
    val weight = if (tone == Tone.Primary || tone == Tone.Accent) FontWeight.SemiBold else FontWeight.Medium
    Row(modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp)
        .clickable(source, null, enabled = enabled, role = Role.Button, onClick = onClick)
        .padding(horizontal = 2.dp, vertical = 4.dp)
        .feedback(source, CircleShape).background(bg)
        .heightIn(min = 40.dp)
        .padding(horizontal = 16.dp, vertical = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically) {
        CompositionLocalProvider(LocalContentColor provides ink) {
            ProvideTextStyle(MaterialTheme.typography.labelLarge.copy(color = ink, fontWeight = weight,
                fontSize = 14.sp, letterSpacing = 0.sp)) {
                if (icon != null) Glyph(icon, size = 16.dp, tint = ink)
                content()
            }
        }
    }
}

@Composable
fun LiteTool(onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true,
             tone: Tone = Tone.Secondary, icon: Int? = null, content: @Composable RowScope.() -> Unit) {
    LiteAction(onClick, modifier, enabled, tone, icon, content)
}

@Composable
fun IconTool(icon: Int, label: String, enabled: Boolean = true, danger: Boolean = false, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    val tone = if (danger) Tone.Danger else Tone.Secondary
    val (rawFill, rawInk) = palette.controlColors(tone, enabled)
    val fill by animateColorAsState(rawFill, tween(130), label = "iconBg")
    val ink by animateColorAsState(rawInk, tween(130), label = "iconInk")
    Box(Modifier.size(48.dp).clickable(source, null, enabled = enabled, role = Role.Button, onClick = onClick)
        .padding(4.dp).feedback(source, CircleShape).background(fill),
        contentAlignment = Alignment.Center) {
        Glyph(icon, label, 18.dp, ink)
    }
}

@Composable
fun IconToggleTool(checked: Boolean, icon: Int, label: String, change: (Boolean) -> Unit) {
    val source = remember { MutableInteractionSource() }
    val rawFill = if (checked) palette.primaryContainer else Color.Transparent
    val rawInk = if (checked) palette.primary else palette.onSurfaceVariant
    val fill by animateColorAsState(rawFill, tween(130), label = "toggleBg")
    val ink by animateColorAsState(rawInk, tween(130), label = "toggleInk")
    Box(Modifier.size(48.dp).toggleable(checked, source, null, role = Role.Checkbox, onValueChange = change)
        .padding(4.dp).feedback(source, CircleShape).background(fill),
        contentAlignment = Alignment.Center) {
        Glyph(icon, label, 19.dp, ink)
    }
}

@Composable
fun LiteFilter(
    label: String, active: Boolean, icon: Int? = null,
    exclusive: Boolean = false, onCanvas: Boolean = false, click: () -> Unit
) {
    val source = remember { MutableInteractionSource() }
    val rawColor = when {
        active -> palette.primaryContainer
        onCanvas -> palette.surface
        else -> palette.surfaceContainerLow
    }
    val rawInk = if (active) palette.onPrimaryContainer else palette.onSurfaceVariant
    val color by animateColorAsState(rawColor, tween(130), label = "filterBg")
    val ink by animateColorAsState(rawInk, tween(130), label = "filterInk")
    val behavior = if (exclusive) Modifier.selectable(active, source, null, role = Role.RadioButton, onClick = click)
        else Modifier.toggleable(active, source, null, role = Role.Checkbox) { click() }
    Row(Modifier.heightIn(min = 48.dp).widthIn(min = 48.dp).then(behavior)
        .padding(vertical = 7.dp).feedback(source, CircleShape).background(color)
        .heightIn(min = 34.dp).padding(horizontal = 13.dp, vertical = 5.dp),
        horizontalArrangement = Arrangement.spacedBy(5.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically) {
        if (icon != null) Glyph(icon, size = 16.dp, tint = ink)
        Text(label, fontSize = 14.sp, lineHeight = 19.sp, fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium, color = ink)
    }
}

@Composable
fun LiteSwitch(checked: Boolean) {
    val dark = palette.isDark
    val trackShape = RoundedCornerShape(8.dp)
    val thumbShape = RoundedCornerShape(6.dp)
    val bg by animateColorAsState(
        if (checked) palette.primary else if (dark) Color(0xff3a3e44) else Color(0xffd4d9e0),
        tween(160), label = "switch"
    )
    val border by animateColorAsState(
        if (checked) palette.primary else if (dark) Color(0xff4a4f57) else Color(0xffc3c9d1),
        tween(160), label = "switchEdge"
    )
    val x by animateFloatAsState(if (checked) 1f else 0f, spring(.82f, 570f), label = "thumb")
    val gripColor = if (dark) Color(0xffadb4be) else Color(0xffbbc1c9)
    Box(
        Modifier.size(44.dp, 26.dp)
            .background(bg, trackShape)
            .border(1.dp, border, trackShape)
            .padding(2.dp)
    ) {
        if (checked) {
            Spacer(
                Modifier.align(Alignment.CenterStart)
                    .padding(start = 6.dp)
                    .size(1.8.dp, 8.dp)
                    .background(palette.onPrimary, RoundedCornerShape(1.dp))
            )
        } else {
            Spacer(
                Modifier.align(Alignment.CenterEnd)
                    .padding(end = 5.dp)
                    .size(8.dp)
                    .border(1.4.dp, Color(0xff8b94a1), CircleShape)
            )
        }
        Row(
            Modifier.align(Alignment.CenterStart)
                .size(20.dp)
                .graphicsLayer { translationX = 20.dp.toPx() * x }
                .shadow(1.5.dp, thumbShape, spotColor = Color.Black.copy(.22f))
                .background(Color.White, thumbShape),
            horizontalArrangement = Arrangement.spacedBy(2.dp, Alignment.CenterHorizontally),
            verticalAlignment = Alignment.CenterVertically
        ) {
            repeat(3) {
                Spacer(Modifier.size(1.2.dp, 7.dp).background(gripColor, CircleShape))
            }
        }
    }
}

@Composable
fun LiteField(
    value: String, label: String, error: Boolean = false, search: Boolean = false,
    minLines: Int = 1, maxLines: Int = 1, secret: Boolean = false, icon: Int? = null,
    keyboard: KeyboardType = KeyboardType.Text,
    onCanvas: Boolean = false,
    trailing: (@Composable RowScope.() -> Unit)? = null,
    update: (String) -> Unit
) {
    val source = remember { MutableInteractionSource() }
    val focused by source.collectIsFocusedAsState()
    val focus = LocalFocusManager.current
    val c = palette
    val dark = c.isDark
    val accent = if (error) c.error else c.primary
    val shape = if (search) CircleShape else fieldShape
    val edge by animateColorAsState(when {
        error -> c.error
        focused -> c.primary.copy(.80f)
        search -> Color.Transparent
        else -> c.outlineVariant
    }, tween(140), label = "fieldEdge")
    val baseFill = if (onCanvas) c.surface else c.surfaceContainerLow
    val fill by animateColorAsState(when {
        error -> c.error.copy(.06f).compositeOver(baseFill)
        focused && !onCanvas -> if (dark) c.surfaceContainer else c.surface
        else -> baseFill
    }, tween(140), label = "field")
    val multi = maxLines > 1
    val hint = if (error) stringResource(R.string.invalid) else ""
    BasicTextField(value, update, interactionSource = source, minLines = minLines, maxLines = maxLines,
        singleLine = !multi, cursorBrush = SolidColor(accent),
        textStyle = MaterialTheme.typography.bodyLarge.copy(color = c.onSurface, letterSpacing = 0.sp,
            fontSize = when { search -> 14.sp; multi -> 14.sp; else -> 15.sp },
            lineHeight = if (search) 20.sp else 21.sp,
            fontFamily = if (multi) FontFamily.Monospace else FontFamily.Default),
        keyboardOptions = KeyboardOptions(
            keyboardType = if (secret) KeyboardType.Password else keyboard,
            autoCorrectEnabled = false,
            imeAction = when { multi -> ImeAction.Default; search -> ImeAction.Search; else -> ImeAction.Done }),
        keyboardActions = KeyboardActions(onDone = { focus.clearFocus() }, onSearch = { focus.clearFocus() }),
        visualTransformation = if (secret) PasswordVisualTransformation() else VisualTransformation.None,
        modifier = Modifier.fillMaxWidth().clip(shape).background(fill).border(1.25.dp, edge, shape)
            .semantics { if (error) this.error(hint) },
        decorationBox = { input ->
            if (search) {
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 48.dp)
                        .padding(start = 15.dp, end = if (trailing != null) 4.dp else 6.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Glyph(R.drawable.ic_search_01, size = 18.dp,
                        tint = if (focused) c.primary else c.onSurfaceVariant)
                    Spacer(Modifier.width(9.dp))
                    Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
                        if (value.isEmpty()) Text(
                            label, color = c.onSurfaceVariant, fontSize = 14.sp, lineHeight = 20.sp,
                            maxLines = 1, overflow = TextOverflow.Ellipsis
                        )
                        input()
                    }
                    if (value.isNotEmpty()) {
                        val clearLabel = stringResource(R.string.clear_filter)
                        Box(
                            Modifier.size(38.dp).clip(CircleShape)
                                .clickable(role = Role.Button) { update("") },
                            contentAlignment = Alignment.Center
                        ) {
                            Glyph(R.drawable.ic_cancel_01, clearLabel, 16.dp, c.onSurfaceVariant)
                        }
                    }
                    trailing?.invoke(this)
                }
            } else {
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 14.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    if (icon != null) {
                        Glyph(icon, size = 18.dp, tint = if (focused || error) accent else c.onSurfaceVariant)
                        Spacer(Modifier.width(10.dp))
                    }
                    Column(Modifier.weight(1f).padding(vertical = 7.dp)) {
                        val floating = focused || value.isNotEmpty()
                        if (floating) Text(
                            label, color = if (error || focused) accent else c.onSurfaceVariant,
                            fontSize = 12.sp, lineHeight = 16.sp, fontWeight = FontWeight.Medium
                        )
                        Box {
                            if (!floating && value.isEmpty()) Text(
                                label, color = c.onSurfaceVariant, fontSize = 15.sp, lineHeight = 21.sp
                            )
                            input()
                        }
                    }
                    trailing?.invoke(this)
                }
            }
        })
}

@Composable
fun Meter(value: Float, modifier: Modifier = Modifier) {
    val amount by animateFloatAsState(value.coerceIn(0f, 1f), tween(240), label = "usage")
    val track = palette.surfaceContainer
    val ink = palette.primary
    val endInk = lerp(ink, palette.secondary, .28f)
    Canvas(modifier.height(6.dp).semantics { progressBarRangeInfo = ProgressBarRangeInfo(value, 0f..1f) }) {
        val corner = androidx.compose.ui.geometry.CornerRadius(size.height / 2)
        drawRoundRect(track, cornerRadius = corner)
        val w = size.width * amount
        if (w > 0f) {
            drawRoundRect(
                Brush.horizontalGradient(listOf(ink, endInk), startX = 0f, endX = w),
                size = size.copy(width = w),
                cornerRadius = corner
            )
        }
    }
}

// 与桌面端滑动分段控件共用等宽布局，选中底片无描边。
@Composable
fun LiteSegments(
    labels: List<String>,
    selected: Int,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    compact: Boolean = false,
    onCanvas: Boolean = false,
    icons: List<Pair<Int, Boolean>>? = null,
    choose: (Int) -> Unit
) {
    // 多行选择器中，未选中的行不绘制滑块。
    require(labels.isNotEmpty() && (selected == -1 || selected in labels.indices))
    val position by animateFloatAsState(selected.coerceAtLeast(0).toFloat(), spring(.86f, 510f), label = "segment")
    val trackFill = if (onCanvas) palette.surface else palette.surfaceContainerLow
    val selectedFill = if (enabled) palette.primaryContainer else palette.surface
    val selectedInk = if (enabled) palette.onPrimaryContainer else palette.onSurfaceVariant
    val outerMin = if (compact) 40.dp else 48.dp
    val outerPad = if (compact) 3.dp else 4.dp
    val cellMin = if (compact) 34.dp else 40.dp
    val cellVPad = if (compact) 6.dp else 8.dp
    val fontSize = if (compact) 13.sp else 14.sp
    BoxWithConstraints(modifier.fillMaxWidth().heightIn(min = outerMin).clip(CircleShape)
        .background(trackFill)
        .padding(outerPad)) {
        val cell = maxWidth / labels.size
        if (selected >= 0) Box(Modifier.matchParentSize()) {
            Spacer(Modifier.offset { IntOffset((cell.toPx() * position).toInt(), 0) }
                .width(cell).fillMaxHeight().background(selectedFill, CircleShape))
        }
        Row(Modifier.fillMaxWidth().selectableGroup().height(IntrinsicSize.Min)) {
            labels.forEachIndexed { index, text ->
                val active = selected == index
                val interaction = Modifier.selectable(active, enabled = enabled, role = Role.Tab) {
                    if (!active) choose(index)
                }
                val ink by animateColorAsState(if (!enabled) palette.onSurfaceVariant.copy(.48f)
                    else if (active) selectedInk else palette.onSurfaceVariant,
                    tween(145), label = "segment-ink")
                val iconSpec = icons?.getOrNull(index)
                Box(Modifier.weight(1f).fillMaxHeight().heightIn(min = cellMin).clip(CircleShape)
                    .then(interaction)
                    .padding(horizontal = 6.dp, vertical = cellVPad), contentAlignment = Alignment.Center) {
                    if (iconSpec != null) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(5.dp)
                        ) {
                            if (iconSpec.second) {
                                Glyph(iconSpec.first, size = 15.dp, tint = ink)
                            } else {
                                Image(painterResource(iconSpec.first), null, Modifier.size(15.dp))
                            }
                            Text(text, color = ink, fontSize = fontSize, lineHeight = 18.sp,
                                maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis,
                                fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium)
                        }
                    } else {
                        Text(text, color = ink, fontSize = fontSize, lineHeight = 18.sp,
                            maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis,
                            textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                            fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium)
                    }
                }
            }
        }
    }
}

@Composable
fun ScrollableSegments(
    labels: List<String>,
    selected: Int,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    compact: Boolean = true,
    onCanvas: Boolean = false,
    icons: List<Pair<Int, Boolean>>? = null,
    choose: (Int) -> Unit
) {
    if (labels.isEmpty()) return
    val safeSelected = selected.coerceIn(labels.indices)
    BoxWithConstraints(modifier.fillMaxWidth()) {
        val available = maxWidth
        val scale = LocalDensity.current.fontScale.coerceAtLeast(1f)
        val maxCell = labels.indices.maxOf { idx ->
            val s = labels[idx]
            val textW = s.fold(0f) { acc, ch -> acc + if (ch.code < 128) 8f else 14f }
            val iconW = if (icons?.getOrNull(idx) != null) 22f else 0f
            (textW + iconW + 28f) * scale
        }.dp
        val width = maxOf(available, maxCell * labels.size + 8.dp)
        val scroll = rememberScrollState()
        val density = LocalDensity.current
        LaunchedEffect(safeSelected, width, available) {
            val x = with(density) { ((width / labels.size) * (safeSelected + .5f) - available / 2).roundToPx() }
            scroll.animateScrollTo(x.coerceAtLeast(0))
        }
        Row(Modifier.fillMaxWidth().horizontalScroll(scroll)) {
            LiteSegments(
                labels = labels,
                selected = safeSelected,
                modifier = Modifier.width(width),
                enabled = enabled,
                compact = compact,
                onCanvas = onCanvas,
                icons = icons,
                choose = choose
            )
        }
    }
}

@Composable
internal fun NetworkTag(label: String) {
    Surface(shape = RoundedCornerShape(6.dp), color = palette.primaryContainer, contentColor = palette.onPrimaryContainer) {
        Text(label, Modifier.padding(horizontal = 7.dp, vertical = 2.dp), fontSize = 11.sp,
            lineHeight = 15.sp, fontWeight = FontWeight.SemiBold)
    }
}
