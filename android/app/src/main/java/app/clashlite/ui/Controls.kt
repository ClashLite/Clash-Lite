package app.clashlite.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.interaction.*
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.ui.input.pointer.pointerInput
import io.github.ershisiqiaomingyue.liquidglass.components.glassMenuFeedback
import io.github.ershisiqiaomingyue.liquidglass.components.LocalGlassMenuHighlight
import io.github.ershisiqiaomingyue.liquidglass.components.GlassInput
import io.github.ershisiqiaomingyue.liquidglass.components.GlassSearch
import io.github.ershisiqiaomingyue.liquidglass.components.glassFieldStyle
import io.github.ershisiqiaomingyue.liquidglass.core.GlassSize
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.*
import androidx.compose.foundation.shape.*
import androidx.compose.foundation.text.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.paint
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.painter.BitmapPainter
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.res.imageResource
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.*
import androidx.compose.ui.text.input.*
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import io.github.ershisiqiaomingyue.liquidglass.components.GlassSwitch

val controlShape = RoundedCornerShape(12.dp)
private val fieldShape = RoundedCornerShape(16.dp)
private val compactShape = RoundedCornerShape(10.dp)
enum class Tone { Primary, Secondary, Accent, Danger, Plain, Link }

// 工具栏的文字链接与图标均为透明底，其余按钮在选中卡片和磨砂区域保持不透明。
internal fun ColorScheme.controlColors(tone: Tone, enabled: Boolean): Pair<Color, Color> {
    if (!enabled) return surfaceContainer to onSurfaceVariant.copy(.55f).compositeOver(surfaceContainer)
    return when (tone) {
        Tone.Primary -> primary to onPrimary
        Tone.Accent -> strongTint.let { it to accentText(it) }
        Tone.Secondary -> primaryContainer to onPrimaryContainer
        Tone.Plain -> surfaceContainerLow to onSurface
        Tone.Link -> Color.Transparent to accentText(surface)
        Tone.Danger -> error.copy(.11f).compositeOver(surface) to error
    }
}

@Composable
internal fun Modifier.optionHover(clipContent: Boolean = true): Modifier {
    val source = remember { MutableInteractionSource() }
    val hover by source.collectIsHoveredAsState()
    val shade = LocalGlassMenuHighlight.current
    val tint by animateColorAsState(shade.feedbackTint(pressed = false, hovered = hover),
        tween(110), label = "hover")
    return (if (clipContent) clip(controlShape) else this).hoverable(source).background(tint)
}

// 菜单和抽屉共享按下反馈。触摸只负责着色，点击与滚动仍由原控件处理。
@Composable
internal fun Modifier.menuFeedback(
    source: MutableInteractionSource, enabled: Boolean = true, selected: Boolean = false, danger: Boolean = false
): Modifier {
    if (!enabled) return this
    return glassMenuFeedback(source, selected = selected && glassComponents, destructive = danger)
}

@Composable
private fun Modifier.feedback(
    source: MutableInteractionSource, shape: Shape, outlineFocus: Boolean = true, ink: Color = palette.primary
): Modifier {
    val pressed by source.collectIsPressedAsState()
    val focused by source.collectIsFocusedAsState()
    val hovered by source.collectIsHoveredAsState()
    val tint = LocalGlassMenuHighlight.current.feedbackTint(pressed, hovered || (focused && !outlineFocus))
    val scale by animateFloatAsState(if (pressed) .966f else 1f, spring(.78f, 640f), label = "press")
    return graphicsLayer { scaleX = scale; scaleY = scale }.clip(shape)
        .then(if (focused && outlineFocus) Modifier.border(1.5.dp, ink, shape) else Modifier)
        .then(if (tint.alpha > 0f) Modifier.drawWithContent {
            drawContent()
            drawRect(tint)
        } else Modifier)
}

// 命中区域与可见底片独立计算。全局操作按钮统一全圆角胶囊、无硬描边、40 dp 高度。
@Composable
fun LiteAction(
    onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true,
    tone: Tone = Tone.Primary, icon: Int? = null, compact: Boolean = false, content: @Composable RowScope.() -> Unit
) {
    if (glassComponents) {
        GlassAction(onClick, modifier, enabled, tone, icon, compact, content)
        return
    }
    val c = palette
    val source = remember { MutableInteractionSource() }
    val size = if (compact) GlassSize.Sm else GlassSize.Md
    val (colorBg, rawInk) = c.controlColors(tone, enabled)
    val bg by animateColorAsState(colorBg, tween(130), label = "actionBg")
    val ink by animateColorAsState(rawInk, tween(130), label = "actionInk")
    val weight = if (tone == Tone.Primary || tone == Tone.Accent) FontWeight.SemiBold else FontWeight.Medium
    Row(modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp)
        .clickable(source, null, enabled = enabled, role = Role.Button, onClick = onClick)
        .padding(vertical = (48.dp - size.height) / 2)
        .then(if (tone == Tone.Primary && enabled && !c.isDark) Modifier.shadow(
            6.dp, CircleShape, clip = false, ambientColor = bg.copy(.18f), spotColor = bg.copy(.32f)) else Modifier)
        .feedback(source, CircleShape)
        .componentSurface(ComponentPart.Button, CircleShape, bg, source, enabled) { background(bg) }
        .heightIn(min = size.height)
        .padding(horizontal = if (compact) 13.dp else 16.dp, vertical = if (compact) 5.dp else 6.dp),
        horizontalArrangement = Arrangement.spacedBy(size.contentGap, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically) {
        CompositionLocalProvider(LocalContentColor provides ink) {
            ProvideTextStyle(MaterialTheme.typography.labelLarge.copy(color = ink, fontWeight = weight,
                fontSize = size.fontSize, lineHeight = 18.sp, letterSpacing = 0.sp)) {
                if (icon != null) Glyph(icon, size = 16.dp, enabled = enabled,
                    onFill = if (enabled && tone == Tone.Primary) colorBg else null)
                content()
            }
        }
    }
}

@Composable
fun LiteTool(onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true,
             tone: Tone = Tone.Secondary, icon: Int? = null, content: @Composable RowScope.() -> Unit) {
    LiteAction(onClick, modifier, enabled, tone, icon, compact = true, content = content)
}

@Composable
internal fun ModalClose(label: String, close: () -> Unit) {
    if (glassComponents) {
        GlassTool(R.drawable.ic_cancel_01, label, true, compact = true, loading = false, close = true, click = close)
        return
    }
    val source = remember { MutableInteractionSource() }
    val c = palette
    val fill = if (c.isDark) c.surfaceContainer else c.surfaceContainerLow
    Box(Modifier.size(48.dp)
        .clickable(source, null, role = Role.Button, onClick = close)
        .padding(8.dp).feedback(source, CircleShape, ink = c.iconInk)
        .componentSurface(ComponentPart.Button, CircleShape, fill, source) { background(fill) },
        contentAlignment = Alignment.Center) {
        Glyph(R.drawable.ic_cancel_01, label, 18.dp)
    }
}

@Composable
fun IconTool(
    icon: Int, label: String, enabled: Boolean = true, danger: Boolean = false,
    compact: Boolean = false, loading: Boolean = false, onClick: () -> Unit
) {
    if (glassComponents) {
        GlassTool(icon, label, enabled, compact, loading, click = onClick)
        return
    }
    val source = remember { MutableInteractionSource() }
    Box(Modifier.size(if (compact) 40.dp else 48.dp)
        .clickable(source, null, enabled = enabled, role = Role.Button, onClick = onClick)
        .padding(if (compact) 2.dp else 4.dp)
            .feedback(source, CircleShape, ink = if (danger) palette.error else palette.iconInk),
        contentAlignment = Alignment.Center) {
        if (loading) CircularProgressIndicator(Modifier.size(17.dp).semantics { contentDescription = label },
            color = palette.iconInk, strokeWidth = 2.dp)
        else Glyph(icon, label, if (compact) 18.dp else 20.dp, enabled = enabled)
    }
}

@Composable
fun IconToggleTool(checked: Boolean, icon: Int, label: String, change: (Boolean) -> Unit) {
    if (glassComponents) {
        GlassTool(icon, label, true, compact = false, loading = false, checked = checked) { change(!checked) }
        return
    }
    val source = remember { MutableInteractionSource() }
    Box(Modifier.size(48.dp).toggleable(checked, source, null, role = Role.Checkbox, onValueChange = change)
        .padding(4.dp).feedback(source, CircleShape, ink = palette.iconInk),
        contentAlignment = Alignment.Center) {
        Glyph(icon, label, 20.dp)
        if (checked) Spacer(Modifier.align(Alignment.BottomCenter).padding(bottom = 3.dp)
            .size(4.dp).background(palette.primary, CircleShape))
    }
}

internal fun ColorScheme.canvasChoice(selected: Boolean): Color =
    if (selected) primaryContainer else surface

@Composable
fun LiteFilter(
    label: String, active: Boolean, icon: Int? = null,
    exclusive: Boolean = false, onCanvas: Boolean = false, click: () -> Unit
) {
    if (glassComponents) {
        GlassFilter(label, active, icon, exclusive, click)
        return
    }
    val source = remember { MutableInteractionSource() }
    val rawColor = when {
        onCanvas -> palette.canvasChoice(active)
        active -> palette.strongTint
        else -> palette.surfaceContainerLow
    }
    val rawInk = when {
        active -> palette.accentText(rawColor)
        onCanvas -> palette.onSurface
        else -> palette.onSurfaceVariant
    }
    val color by animateColorAsState(rawColor, tween(130), label = "filterBg")
    val ink by animateColorAsState(rawInk, tween(130), label = "filterInk")
    val behavior = if (exclusive) Modifier.selectable(active, source, null, role = Role.RadioButton, onClick = click)
        else Modifier.toggleable(active, source, null, role = Role.Checkbox) { click() }
    Row(Modifier.heightIn(min = 48.dp).widthIn(min = 48.dp).then(behavior)
        .padding(vertical = (48.dp - GlassSize.Sm.height) / 2).feedback(source, CircleShape, outlineFocus = false)
        .componentSurface(ComponentPart.Filter, CircleShape, color, source, active = active) { background(color) }
        .heightIn(min = GlassSize.Sm.height).padding(horizontal = 13.dp, vertical = 5.dp),
        horizontalArrangement = Arrangement.spacedBy(5.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically) {
        if (icon != null) Glyph(icon, size = 16.dp)
        Text(label, fontSize = 13.sp, lineHeight = 18.sp, fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium, color = ink)
    }
}

internal fun ColorScheme.switchThumb(checked: Boolean) =
    if (checked && Color.White.contrastAgainst(primary) < 3f) Color.Black else Color.White

@Composable
fun LiteSwitch(checked: Boolean, enabled: Boolean = true, change: ((Boolean) -> Unit)? = null) {
    if (glassComponents && change != null) {
        // 整行已提供可访问性与键盘切换。开关接收拖动，和整行使用同一回调。
        Box(Modifier.clearAndSetSemantics { }) {
            GlassSwitch(checked = checked, onCheckedChange = change, enabled = enabled,
                accentColor = palette.primary, modifier = Modifier.focusProperties { canFocus = false })
        }
        return
    }
    val track by animateColorAsState(
        if (checked) palette.primary else if (palette.isDark) Color(0xff3a3e44) else Color(0xffd5dce6),
        tween(180), label = "switch")
    val thumb = palette.switchThumb(checked)
    val position by animateFloatAsState(if (checked) 1f else 0f,
        tween(200, easing = CubicBezierEasing(.22f, 1f, .36f, 1f)), label = "thumb")
    Box(Modifier.size(46.dp, 27.dp)
        .componentSurface(ComponentPart.SwitchTrack, CircleShape, track, active = checked) {
            background(track, CircleShape)
        }.padding(3.dp)) {
        Spacer(Modifier.offset { IntOffset((19.dp.toPx() * position).toInt(), 0) }
            .size(21.dp).shadow(3.dp, CircleShape, spotColor = Color.Black.copy(.18f))
            .componentSurface(ComponentPart.SwitchThumb, CircleShape, thumb, active = checked) {
                background(thumb, CircleShape)
            })
    }
}

// 复用输入框自己的点击事件，不拦截光标、长按选择、清空或右侧按钮。
@Composable
private fun Modifier.searchKeyboard(source: MutableInteractionSource): Modifier {
    val requester = remember { FocusRequester() }
    val ime = LocalSoftwareKeyboardController.current
    LaunchedEffect(source, ime) {
        source.interactions.collect { event ->
            if (event is PressInteraction.Release) {
                requester.requestFocus()
                // 焦点不变时（例如刚用返回键隐藏键盘）也允许再次点按唤起。
                withFrameNanos { }
                ime?.show()
            }
        }
    }
    return focusRequester(requester)
}

@Composable
fun LiteField(
    value: String, label: String, error: Boolean = false, search: Boolean = false,
    minLines: Int = 1, maxLines: Int = 1, secret: Boolean = false, icon: Int? = null,
    keyboard: KeyboardType = KeyboardType.Text,
    onCanvas: Boolean = false,
    trailing: (@Composable RowScope.() -> Unit)? = null,
    inlineHint: Boolean = false,
    update: (String) -> Unit
) {
    FieldBody(value, label, error, search, minLines, maxLines, secret, icon, keyboard,
        onCanvas, trailing, inlineHint = inlineHint, update = update)
}

// The same input skin with an explicit UTF-16 selection for document search.
// Ordinary fields keep BasicTextField's built-in cursor and IME handling.
@Composable
internal fun LiteCodeField(value: TextFieldValue, label: String, readOnly: Boolean,
                           onChange: (TextFieldValue) -> Unit) {
    FieldBody(value.text, label, minLines = 5, maxLines = 12,
        editor = CodeCursor(value, readOnly, onChange), update = {})
}

private class CodeCursor(val value: TextFieldValue, val readOnly: Boolean, val update: (TextFieldValue) -> Unit)

@Composable
private fun FieldBody(
    value: String, label: String, error: Boolean = false, search: Boolean = false,
    minLines: Int = 1, maxLines: Int = 1, secret: Boolean = false, icon: Int? = null,
    keyboard: KeyboardType = KeyboardType.Text,
    onCanvas: Boolean = false,
    trailing: (@Composable RowScope.() -> Unit)? = null,
    editor: CodeCursor? = null,
    inlineHint: Boolean = false,
    update: (String) -> Unit
) {
    val source = remember { MutableInteractionSource() }
    val focused by source.collectIsFocusedAsState()
    val focus = LocalFocusManager.current
    val c = palette
    val accent = when {
        error -> c.error
        glassComponents -> glassFieldStyle().cursor
        else -> c.primary
    }
    val shape = if (search) CircleShape else fieldShape
    val edge by animateColorAsState(when {
        error -> c.error
        focused -> c.primary.copy(.80f)
        search -> Color.Transparent
        else -> c.outlineVariant
    }, tween(140), label = "fieldEdge")
    val fill by animateColorAsState(
        if (error) c.error.copy(.06f).compositeOver(c.fieldFill(onCanvas))
        else c.fieldFill(onCanvas, focused), tween(140), label = "field"
    )
    val multi = maxLines > 1
    val hint = if (error) stringResource(R.string.invalid) else ""
    val style = MaterialTheme.typography.bodyLarge.copy(color = c.onSurface, letterSpacing = 0.sp,
            fontSize = when { search -> 14.sp; multi -> 14.sp; else -> 15.sp },
            lineHeight = if (search) 20.sp else 21.sp,
            fontFamily = if (multi) FontFamily.Monospace else FontFamily.Default)
    val options = KeyboardOptions(
            keyboardType = if (secret && keyboard != KeyboardType.NumberPassword) KeyboardType.Password else keyboard,
            autoCorrectEnabled = false,
            imeAction = when { multi -> ImeAction.Default; search -> ImeAction.Search; else -> ImeAction.Done })
    val actions = KeyboardActions(onDone = { focus.clearFocus() }, onSearch = { focus.clearFocus() })
    val transformation = if (secret) PasswordVisualTransformation() else VisualTransformation.None
    // 搜索、普通表单复用原生组件。多行与代码编辑器需要原有光标、只读及行高控制。
    if (glassComponents && editor == null && minLines == 1 && (!multi || inlineHint)) {
        if (search) {
            val requester = remember { FocusRequester() }
            val keyboardController = LocalSoftwareKeyboardController.current
            GlassSearch(value, update, modifier = Modifier.focusRequester(requester).pointerInput(requester) {
                detectTapGestures {
                    requester.requestFocus()
                    keyboardController?.show()
                }
            }, placeholder = label, clearable = false, trailingContent = {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    if (value.isNotEmpty()) IconTool(R.drawable.ic_cancel_01, stringResource(R.string.clear_filter),
                        compact = true) { update("") }
                    trailing?.invoke(this)
                }
            })
        } else {
            val leading: (@Composable () -> Unit)? = if (icon != null) ({
                Box(Modifier.padding(start = 8.dp)) { Glyph(icon, size = 18.dp) }
            }) else null
            val end: (@Composable () -> Unit)? = if (trailing == null) null else ({
                Row(verticalAlignment = Alignment.CenterVertically, content = trailing)
            })
            GlassInput(value, update, modifier = Modifier.semantics {
                if (error) this.error(hint)
                if (inlineHint && value.isNotEmpty()) contentDescription = label
            }, label = label.takeUnless { inlineHint }, placeholder = if (inlineHint) label else "",
                size = GlassSize.Lg, leadingContent = leading, trailingContent = end, clearable = false,
                singleLine = !multi, maxLines = maxLines, keyboardOptions = options, keyboardActions = actions,
                visualTransformation = transformation, errorText = hint.takeIf { error })
        }
        return
    }
    val modifier = Modifier.fillMaxWidth()
            .then(if (search) Modifier.searchKeyboard(source) else Modifier)
            .componentSurface(if (search) ComponentPart.Search else ComponentPart.Input, shape, fill,
                source, active = focused, error = error) {
                clip(shape).background(fill).border(1.25.dp, edge, shape)
            }
            .semantics {
                if (error) this.error(hint)
                if (inlineHint && value.isNotEmpty()) contentDescription = label
            }
    val decoration: @Composable (@Composable () -> Unit) -> Unit = { input ->
        if (search) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 48.dp)
                    .padding(start = 15.dp, end = if (trailing != null) 4.dp else 6.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Glyph(R.drawable.ic_search_01, size = 18.dp)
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
                        Glyph(R.drawable.ic_cancel_01, clearLabel, 16.dp)
                    }
                }
                trailing?.invoke(this)
            }
        } else {
            // Give the leading symbol the same space as the trailing icon action.
            val paired = inlineHint && icon != null && trailing != null
            Row(
                Modifier.fillMaxWidth().heightIn(min = if (multi) 52.dp else GlassSize.Lg.height)
                    .padding(horizontal = if (paired) 4.dp else 14.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                if (icon != null) {
                    if (paired) Box(Modifier.width(48.dp), contentAlignment = Alignment.Center) {
                        Glyph(icon, size = 18.dp)
                    } else {
                        Glyph(icon, size = 18.dp)
                        Spacer(Modifier.width(10.dp))
                    }
                }
                Column(Modifier.weight(1f).padding(vertical = 7.dp)) {
                    val floating = !inlineHint && (focused || value.isNotEmpty())
                    if (floating) Text(
                        label, color = when {
                            error -> readableInk(c.error, fill)
                            focused -> c.accentText(fill)
                            else -> c.onSurfaceVariant
                        },
                        fontSize = 12.sp, lineHeight = 16.sp, fontWeight = FontWeight.Medium
                    )
                    Box(if (inlineHint) Modifier.fillMaxWidth() else Modifier) {
                        if (inlineHint && value.isEmpty()) {
                            // Share the first line's origin with the editor, including while focused.
                            BasicText(label,
                                style = style.copy(color = c.onSurfaceVariant, fontFamily = FontFamily.Default,
                                    textAlign = androidx.compose.ui.text.style.TextAlign.Start),
                                maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis,
                                autoSize = TextAutoSize.StepBased(12.sp, style.fontSize, .5.sp))
                        } else if (!floating && value.isEmpty()) Text(
                            label, color = c.onSurfaceVariant, fontSize = 15.sp, lineHeight = 21.sp
                        )
                        input()
                    }
                }
                trailing?.invoke(this)
            }
        }
    }
    if (editor == null) {
        BasicTextField(value, update, interactionSource = source, minLines = minLines, maxLines = maxLines,
            singleLine = !multi, cursorBrush = SolidColor(accent), textStyle = style, keyboardOptions = options,
            keyboardActions = actions, visualTransformation = transformation, modifier = modifier, decorationBox = decoration)
    } else {
        BasicTextField(editor.value, editor.update, readOnly = editor.readOnly, interactionSource = source,
            minLines = minLines, maxLines = maxLines, cursorBrush = SolidColor(accent), textStyle = style,
            keyboardOptions = options, keyboardActions = actions, modifier = modifier, decorationBox = decoration)
    }
}

@Composable
fun Meter(value: Float, modifier: Modifier = Modifier, warning: Boolean = false) {
    val fraction = value.takeIf { it.isFinite() }?.coerceIn(0f, 1f) ?: 0f
    val amount by animateFloatAsState(fraction, tween(240), label = "usage")
    val track = palette.surfaceContainerLow
    val ink = if (warning) palette.amber else palette.primary
    val endInk = if (warning) ink else palette.gradientTop
    Canvas(modifier.height(6.dp).semantics { progressBarRangeInfo = ProgressBarRangeInfo(fraction, 0f..1f) }) {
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

// 模式和设置用等宽布局，动态代理组按各自的实测宽度滑动。
@Composable
fun LiteSegments(
    labels: List<String>,
    selected: Int,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    compact: Boolean = false,
    onCanvas: Boolean = false,
    icons: List<Pair<Int, Boolean>>? = null,
    widths: List<Dp>? = null,
    windowed: Boolean = false,
    scrolls: Boolean = false,
    choose: (Int) -> Unit
) {
    // 多行选择器中，未选中的行不绘制滑块。
    require(labels.isNotEmpty() && (selected == -1 || selected in labels.indices))
    if (glassComponents && useGlassTabs(selected, enabled,
            icons?.any { !it.second || glassGlyph(it.first) == null } == true,
            windowed || scrolls, LocalDensity.current.fontScale)) {
        GlassSegmentRow(labels, selected, modifier, compact, icons, choose)
        return
    }
    val trackFill = if (onCanvas) palette.surface else palette.surfaceContainerLow
    val soft = onCanvas || palette.isDark
    val selectedFill = palette.canvasChoice(enabled && soft)
    val selectedInk = if (!enabled) palette.onSurfaceVariant else if (soft) palette.onPrimaryContainer else palette.onSurface
    val outerMin = if (compact) 40.dp else 48.dp
    val outerPad = if (compact) 3.dp else 4.dp
    BoxWithConstraints(modifier.fillMaxWidth().heightIn(min = outerMin)
        .then(if (onCanvas && !usesSurfaceLayer(ComponentPart.SegmentTrack)) Modifier.panelShadow(CircleShape) else Modifier)
        .componentSurface(ComponentPart.SegmentTrack, CircleShape, trackFill, enabled = enabled) {
            clip(CircleShape).background(trackFill)
        }
        .padding(outerPad)) {
        if (windowed) {
            // Large profiles can exceed Compose's finite width constraint if
            // every label is laid out in a single horizontalScroll row.
            val strip = rememberLazyListState(initialFirstVisibleItemIndex = selected.coerceAtLeast(0))
            val (minimum, maximum) = groupCellBounds(maxWidth)
            val edge = with(LocalDensity.current) { 18.dp.roundToPx() }
            LaunchedEffect(selected, labels.size, edge) {
                if (selected >= 0) strip.animateScrollToItem(selected, -edge)
            }
            LazyRow(Modifier.fillMaxWidth().clip(CircleShape).selectableGroup(), state = strip,
                verticalAlignment = Alignment.CenterVertically) {
                items(labels.size) { index ->
                    val active = index == selected
                    val cell = Modifier.widthIn(min = minimum, max = maximum)
                    val mark = if (!active) cell else cell.shadow(if (soft) 0.dp else 2.dp, CircleShape)
                        .componentSurface(ComponentPart.SegmentIndicator, CircleShape, selectedFill, enabled = enabled) {
                            background(selectedFill, CircleShape)
                        }
                    SegmentText(labels[index], icons?.getOrNull(index), active, enabled, compact, selectedInk,
                        mark.padding(horizontal = 3.dp)) { choose(index) }
                }
            }
            return@BoxWithConstraints
        }
        val cell = maxWidth / labels.size
        val index = selected.coerceAtLeast(0)
        val start by animateDpAsState(widths?.segmentStart(index) ?: cell * index,
            spring(.86f, 510f), label = "segment-start")
        val span by animateDpAsState(widths?.get(index) ?: cell, spring(.86f, 510f), label = "segment-width")
        if (selected >= 0) Box(Modifier.matchParentSize()) {
            Spacer(Modifier.offset { IntOffset(start.roundToPx(), 0) }
                .width(span).fillMaxHeight().shadow(if (soft) 0.dp else 2.dp, CircleShape)
                .componentSurface(ComponentPart.SegmentIndicator, CircleShape, selectedFill, enabled = enabled) {
                    background(selectedFill, CircleShape)
                })
        }
        Row(Modifier.fillMaxWidth().selectableGroup().height(IntrinsicSize.Min)) {
            labels.forEachIndexed { index, text ->
                SegmentText(text, icons?.getOrNull(index), selected == index, enabled, compact, selectedInk,
                    Modifier.weight(widths?.get(index)?.value ?: 1f).fillMaxHeight()) { choose(index) }
            }
        }
    }
}

@Composable
private fun SegmentText(
    label: String, icon: Pair<Int, Boolean>?, active: Boolean, enabled: Boolean,
    compact: Boolean, selectedInk: Color, modifier: Modifier, choose: () -> Unit
) {
    val ink by animateColorAsState(if (!enabled) palette.onSurfaceVariant.copy(.48f)
        else if (active) selectedInk else palette.onSurfaceVariant, tween(145), label = "segment-ink")
    Row(modifier.heightIn(min = if (compact) 34.dp else 40.dp).clip(CircleShape)
        .selectable(active, enabled = enabled, role = Role.Tab) { if (!active) choose() }
        .padding(horizontal = 6.dp, vertical = if (compact) 6.dp else 8.dp),
        horizontalArrangement = Arrangement.spacedBy(5.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically) {
        if (icon != null) {
            if (icon.second) Glyph(icon.first, size = 15.dp, enabled = enabled)
            else Image(painterResource(icon.first), null, Modifier.size(15.dp))
        }
        Text(label, color = ink, fontSize = if (compact) 13.sp else 14.sp, lineHeight = 18.sp,
            maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis,
            textAlign = androidx.compose.ui.text.style.TextAlign.Center,
            fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium)
    }
}

internal fun groupCellBounds(available: Dp): Pair<Dp, Dp> {
    // A visible neighbour signals that additional groups can be scrolled into view.
    val maximum = (available - 18.dp).coerceAtLeast(1.dp)
    return minOf(48.dp, maximum) to maximum
}

internal fun List<Dp>.segmentStart(index: Int): Dp {
    var start = 0.dp
    for (i in 0 until index) start += this[i]
    return start
}

internal fun segmentWidth(text: Dp, icon: Boolean, available: Dp): Dp =
    (text + 18.dp + if (icon) 20.dp else 0.dp).coerceIn(48.dp, available.coerceAtLeast(48.dp))

// 优先与页面两侧对齐。长名称先按实测字宽保留空间，放不下时再启用横滑。
internal fun groupWidths(minimum: List<Dp>, available: Dp): List<Dp> {
    if (minimum.isEmpty()) return emptyList()
    val even = available / minimum.size
    if (minimum.all { it <= even }) return List(minimum.size) { even }
    val spare = available - minimum.segmentStart(minimum.size)
    if (spare <= 0.dp) return minimum
    return minimum.map { it + spare / minimum.size }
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
    fitLabels: Boolean = false,
    choose: (Int) -> Unit
) {
    if (labels.isEmpty()) return
    val safeSelected = selected.coerceIn(labels.indices)
    if (labels.size > 16) {
        LiteSegments(labels, safeSelected, modifier, enabled, compact, onCanvas, icons,
            windowed = true, choose = choose)
        return
    }
    val measure = rememberTextMeasurer()
    val density = LocalDensity.current
    val style = LocalTextStyle.current.copy(fontSize = if (compact) 13.sp else 14.sp, fontWeight = FontWeight.SemiBold)
    BoxWithConstraints(modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        val available = maxWidth
        val edges = if (compact) 6.dp else 8.dp
        val widths = remember(labels, icons, measure, style, available, fitLabels) {
            val limit = if (labels.size > 1 && fitLabels) groupCellBounds(available - edges).second else available - edges
            val sizes = labels.mapIndexed { index, text ->
                val px = measure.measure(text, style, softWrap = false, maxLines = 1).size.width
                segmentWidth(with(density) { px.toDp() }, icons?.getOrNull(index) != null, limit)
            }
            if (fitLabels) groupWidths(sizes, available - edges) else {
                val cell = maxOf(sizes.max(), (available - edges) / labels.size)
                List(labels.size) { cell }
            }
        }
        val width = widths.segmentStart(widths.size) + edges
        val scroll = rememberScrollState()
        LaunchedEffect(safeSelected, widths, available) {
            val center = edges / 2 + widths.segmentStart(safeSelected) + widths[safeSelected] / 2
            val x = with(density) { (center - available / 2).roundToPx() }
            scroll.animateScrollTo(x.coerceAtLeast(0))
        }
        // 圆角属于固定的可见区域。长分组滚到中段时，轨道的两端仍为半圆。
        Row(Modifier.width(minOf(width, available))
            .then(if (width > available) Modifier.clip(CircleShape) else Modifier)
            .horizontalScroll(scroll, enabled = width > available)) {
            LiteSegments(
                labels = labels,
                selected = safeSelected,
                modifier = Modifier.width(width),
                enabled = enabled,
                compact = compact,
                onCanvas = onCanvas,
                icons = icons,
                widths = widths,
                scrolls = width > available,
                choose = choose
            )
        }
    }
}

@Composable
internal fun StatusTag(label: String, color: Color = palette.onPrimaryContainer, fill: Color = palette.primaryContainer) {
    if (glassComponents) {
        GlassStatus(label, color, fill)
        return
    }
    val shape = RoundedCornerShape(7.dp)
    Box(Modifier.heightIn(min = 24.dp)
        .componentSurface(ComponentPart.Tag, shape, fill) { background(fill, shape) }
        .padding(horizontal = 9.dp, vertical = 3.dp), contentAlignment = Alignment.Center) {
        Text(label, fontSize = 11.5.sp, lineHeight = 16.sp, color = color, fontWeight = FontWeight.SemiBold,
            maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
internal fun NetworkTag(label: String) = StatusTag(label)

internal enum class TagTone { Accent, Muted, Positive, Pending }

internal fun ColorScheme.tagColors(tone: TagTone): Pair<Color, Color> {
    val (ink, fill) = when (tone) {
        TagTone.Accent -> return accentText(primaryContainer) to primaryContainer
        TagTone.Muted -> onSurfaceVariant to surfaceContainerLow
        TagTone.Positive -> (if (isDark) tertiary else lerp(tertiary, onSurface, .3f)) to
            tertiary.copy(.11f).compositeOver(surface)
        TagTone.Pending -> amber to amber.copy(.13f).compositeOver(surface)
    }
    return readableInk(ink, fill) to fill
}

@Composable
internal fun ValueTag(label: String, tone: TagTone = TagTone.Accent, arrow: Int? = null, showDot: Boolean = false) {
    val tag: @Composable () -> Unit = {
        if (glassComponents) GlassStatus(label, tone, showDot)
        else {
            val colors = palette
            val (ink, fill) = remember(colors, tone) { colors.tagColors(tone) }
            StatusTag(label, ink, fill)
        }
    }
    if (arrow == null) tag()
    else Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
        Box(Modifier.weight(1f, fill = false)) { tag() }
        Glyph(arrow, size = 16.dp)
    }
}

internal fun flaggedNodeLabel(name: String, code: String): String {
    if (name.length < 4 || !name.first().isHighSurrogate() || flagResource(code) == null) return name
    val first = 0x1f1e6 + (code[0] - 'A')
    val second = 0x1f1e6 + (code[1] - 'A')
    if (name.codePointAt(0) != first || name.codePointAt(2) != second) return name
    return name.substring(4).trimStart().ifBlank { name }
}

// 每张旗帜是 96 × 72 的 nodpi 位图。按资源 ID 复用像素，同一窗口最多约 432 KiB。
internal class RegionImages<T : Any> {
    private val images = object : LinkedHashMap<Int, T>(16, .75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Int, T>) = size > 16
    }

    fun get(resource: Int, decode: () -> T): T = images.getOrPut(resource, decode)
}

internal val LocalRegionImages = staticCompositionLocalOf<RegionImages<ImageBitmap>> {
    error("Missing LiteTheme")
}

@Composable
internal fun RegionBadge(code: String, width: Dp = 24.dp, describe: Boolean = true) {
    val flag = flagResource(code)
    if (flag == null) {
        Glyph(R.drawable.ic_globe_02, size = 18.dp)
        return
    }
    val locale = androidx.compose.ui.platform.LocalConfiguration.current.locales[0]
    val name = if (describe) remember(code, locale) {
        java.util.Locale.Builder().setRegion(code).build().getDisplayCountry(locale)
    } else null
    val shape = RoundedCornerShape(width / 6)
    val cache = LocalRegionImages.current
    val resources = androidx.compose.ui.platform.LocalResources.current
    val painter = remember(cache, flag) {
        BitmapPainter(cache.get(flag) { ImageBitmap.imageResource(resources, flag) })
    }
    val label = if (name == null) Modifier else Modifier.semantics {
        contentDescription = name
        role = Role.Image
    }
    // 在卡片的画布上直接裁剪图片，省去每面国旗的圆角层和 Image 自带的矩形裁剪层。
    Spacer(Modifier.size(width, width * .75f).then(label)
        .drawWithCache {
            val outline = shape.createOutline(size, layoutDirection, this)
            val path = Path().apply { addOutline(outline) }
            onDrawWithContent { clipPath(path) { this@onDrawWithContent.drawContent() } }
        }
        .border(Dp.Hairline, palette.onSurface.copy(alpha = .12f), shape)
        .paint(painter, sizeToIntrinsics = false, contentScale = ContentScale.Fit))
}

sealed interface ChoiceMark {
    data class Icon(val id: Int, val monochrome: Boolean = false) : ChoiceMark
    data class Region(val code: String) : ChoiceMark
}

@Composable
internal fun SelectMark(mark: ChoiceMark, iconSize: Dp = 16.dp, enabled: Boolean = true) {
    when (mark) {
        is ChoiceMark.Region -> RegionBadge(mark.code, 18.dp, describe = false)
        is ChoiceMark.Icon -> if (mark.monochrome) Glyph(mark.id, size = iconSize, enabled = enabled)
            else Image(painterResource(mark.id), null, Modifier.size(iconSize))
    }
}

// 仅用于固定语义色或中性底。主题主色由 accentText 处理。
internal fun readableInk(ink: Color, background: Color, minimum: Float = 4.5f): Color {
    var result = ink
    val target = contrastInk(background)
    repeat(20) {
        if (result.contrastAgainst(background) >= minimum) return result
        result = lerp(result, target, .12f)
    }
    return target
}

// 页面上的输入与选择共用卡片色，卡片内则共用浅一层的表单色。
internal fun ColorScheme.fieldFill(onCanvas: Boolean, focused: Boolean = false): Color = when {
    onCanvas -> surface
    focused -> if (isDark) surfaceContainer else surface
    else -> surfaceContainerLow
}

internal fun ColorScheme.selectColors(
    enabled: Boolean, highlighted: Boolean, onCanvas: Boolean = false, pressed: Boolean = false
): Pair<Color, Color> {
    val base = fieldFill(onCanvas)
    val fill = when {
        !enabled || !highlighted -> base
        // 直接放在页面上的选择器没有卡片衬底，向正文色靠近以保留与背景的对比。
        onCanvas -> lerp(base, onSurface, if (isDark) .08f else .06f)
        else -> navigationHighlight(isDark).feedbackTint(pressed, hovered = true).compositeOver(base)
    }
    return readableInk(if (enabled) onSurface else onSurfaceVariant, fill) to fill
}

@Composable
internal fun SelectTrigger(
    label: String, expanded: Boolean, modifier: Modifier = Modifier, enabled: Boolean = true,
    fill: Boolean = false, mark: ChoiceMark? = null, onCanvas: Boolean = false,
    maxLines: Int = 2, onClick: () -> Unit
) {
    if (glassComponents) {
        GlassChoiceTrigger(label, expanded, modifier, enabled, fill, mark, onClick)
        return
    }
    val angle by animateFloatAsState(if (expanded) 180f else 0f, label = "select")
    val source = remember { MutableInteractionSource() }
    val hovered by source.collectIsHoveredAsState()
    val focused by source.collectIsFocusedAsState()
    val pressed by source.collectIsPressedAsState()
    val colors = palette
    val active = expanded || hovered || focused || pressed
    val (ink, tint) = remember(colors, enabled, active, onCanvas, pressed) {
        colors.selectColors(enabled, active, onCanvas, pressed)
    }
    val surface by animateColorAsState(tint, tween(130), label = "select-fill")
    val shape = if (fill) controlShape else RoundedCornerShape(18.dp)
    // 保留 48 dp 触控区。包含键盘焦点在内，所有状态均用底色反馈，不画外框。
    Row(modifier.heightIn(min = 48.dp)
        .clickable(source, null, enabled = enabled, role = Role.Button, onClick = onClick)
        .padding(vertical = (48.dp - GlassSize.Md.height) / 2)
        .componentSurface(ComponentPart.Select, shape, surface, source, enabled, active) {
            clip(shape).background(surface)
        }
        .padding(horizontal = 12.dp, vertical = 5.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        if (mark != null) SelectMark(mark, enabled = enabled)
        Text(label, Modifier.weight(1f, fill = fill), fontSize = 13.sp, lineHeight = 18.sp,
            color = ink, maxLines = maxLines, overflow = TextOverflow.Ellipsis, fontWeight = FontWeight.Medium)
        Box(Modifier.graphicsLayer { rotationZ = angle }) {
            Glyph(R.drawable.ic_arrow_down_01, size = 14.dp, enabled = enabled)
        }
    }
}
