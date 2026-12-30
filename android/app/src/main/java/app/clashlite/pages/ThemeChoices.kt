package app.clashlite.pages

import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.toArgb
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.clashlite.R
import app.clashlite.ui.*

private fun DrawScope.drawThemeMockup(dark: Boolean, accent: Color) {
    val bg = if (dark) Color(0xff272b33) else Color(0xffe5e9ef)
    val rail = if (dark) Color(0xff191c23) else Color(0xfff6f7fa)
    val card = if (dark) Color(0xff393f4a) else Color.White
    val subCard = if (dark) Color(0xff383e48) else Color.White
    val navStroke = if (dark) Color(0xff969eae) else Color(0xff9ca9ba)
    val textStroke = Color(0xff8492aa).copy(alpha = .48f)
    scale(size.width / 180f, size.height / 84f, pivot = Offset.Zero) {
        drawRect(bg, size = Size(180f, 84f))
        drawRect(rail, size = Size(43f, 84f))
        // Window dots
        drawCircle(Color(0xffed7771), 1.8f, Offset(8f, 8f))
        drawCircle(Color(0xffeabd55), 1.8f, Offset(14f, 8f))
        drawCircle(Color(0xff6aca83), 1.8f, Offset(20f, 8f))
        // Sidebar active item & lines
        drawRoundRect(accent.copy(alpha = .33f), Offset(5f, 19f), Size(33f, 9f), CornerRadius(3f))
        for (y in listOf(23.5f, 36f, 48f, 60f)) {
            drawLine(navStroke, Offset(10f, y), Offset(30f, y), strokeWidth = 2.6f, cap = StrokeCap.Round)
        }
        // Main chart card
        drawRoundRect(card, Offset(51f, 9f), Size(121f, 37f), CornerRadius(4f))
        val wave = Path().apply {
            moveTo(59f, 36f)
            cubicTo(68f, 36f, 69f, 23f, 76f, 26f)
            cubicTo(83f, 29f, 85f, 34f, 92f, 30f)
            cubicTo(99f, 26f, 99f, 13f, 107f, 18f)
            cubicTo(115f, 23f, 112f, 36f, 125f, 33f)
            cubicTo(138f, 30f, 133f, 24f, 140f, 28f)
            cubicTo(147f, 32f, 154f, 31f, 164f, 20f)
        }
        val fill = Path().apply {
            addPath(wave)
            lineTo(164f, 42f)
            lineTo(59f, 42f)
            close()
        }
        drawPath(fill, accent.copy(alpha = .14f))
        drawPath(wave, accent, style = Stroke(width = 1.8f, cap = StrokeCap.Round))
        // Bottom two cards
        drawRoundRect(subCard, Offset(51f, 53f), Size(57f, 23f), CornerRadius(4f))
        drawRoundRect(subCard, Offset(115f, 53f), Size(57f, 23f), CornerRadius(4f))
        drawLine(textStroke, Offset(58f, 61f), Offset(81f, 61f), 2.7f, StrokeCap.Round)
        drawLine(textStroke, Offset(58f, 68f), Offset(96f, 68f), 2.7f, StrokeCap.Round)
        drawLine(textStroke, Offset(141f, 61f), Offset(161f, 61f), 2.7f, StrokeCap.Round)
        drawLine(textStroke, Offset(141f, 68f), Offset(156f, 68f), 2.7f, StrokeCap.Round)
        drawArc(
            accent, startAngle = -90f, sweepAngle = 240f, useCenter = false,
            topLeft = Offset(120f, 58.5f), size = Size(12f, 12f),
            style = Stroke(width = 2.5f, cap = StrokeCap.Round)
        )
    }
}

@Composable
internal fun ThemeChoices(theme: Int, accent: Int, change: (Int) -> Unit, tint: (Int) -> Unit) {
    val accentColor = palette.primary
    val options = listOf(1 to tr(R.string.light), 2 to tr(R.string.dark), 0 to tr(R.string.system))
    Row(Modifier.fillMaxWidth().padding(vertical = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        options.forEach { (value, name) ->
            val active = theme == value
            val outerShape = RoundedCornerShape(12.dp)
            val innerShape = RoundedCornerShape(9.dp)
            Column(
                Modifier.weight(1f).clip(outerShape)
                    .selectable(active, role = Role.RadioButton) { change(value) },
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(7.dp)
            ) {
                Box(
                    Modifier.fillMaxWidth()
                        .border(2.dp, if (active) palette.primary else Color.Transparent, outerShape)
                        .padding(3.dp)
                ) {
                    Canvas(Modifier.fillMaxWidth().aspectRatio(180f / 84f).clip(innerShape)) {
                        when (value) {
                            1 -> drawThemeMockup(false, accentColor)
                            2 -> drawThemeMockup(true, accentColor)
                            else -> {
                                drawThemeMockup(false, accentColor)
                                val split = Path().apply {
                                    moveTo(size.width * (110f / 180f), 0f)
                                    lineTo(size.width, 0f)
                                    lineTo(size.width, size.height)
                                    lineTo(size.width * (70f / 180f), size.height)
                                    close()
                                }
                                clipPath(split) { drawThemeMockup(true, accentColor) }
                            }
                        }
                    }
                }
                androidx.compose.material3.Text(
                    name,
                    fontSize = 13.sp,
                    lineHeight = 18.sp,
                    fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium,
                    color = if (active) palette.onSurface else palette.onSurfaceVariant
                )
            }
        }
    }
    var custom by remember { mutableStateOf(false) }
    SettingDivider()
    Row(Modifier.fillMaxWidth().optionHover().clickable { custom = true }.heightIn(min = SettingHeight),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(tr(R.string.pref_accent), Modifier.weight(1f))
        Spacer(Modifier.size(22.dp).background(palette.primary, CircleShape))
        Caption(tr(R.string.pick_color), palette.onPrimaryContainer)
        Glyph(R.drawable.ic_arrow_right_01, size = 16.dp, tint = palette.onPrimaryContainer)
    }
    val colors = listOf(
        0,
        0xff00bcdf.toInt(),
        0xff6366f1.toInt(),
        0xff8b5cf6.toInt(),
        0xffec4899.toInt(),
        0xfff97316.toInt(),
        0xff10b981.toInt(),
        0xff64748b.toInt()
    )
    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        (if (accent in colors) colors else colors + accent).forEach { color ->
            val selected = accent == color
            val fill = if (color == 0) liteColors(palette.isDark, 0).primary else Color(color)
            val label = if (color == 0) tr(R.string.pref_default) else tr(R.string.pref_color, "#%06X".format(color and 0xffffff))
            Box(
                Modifier.size(48.dp).clip(CircleShape)
                    .selectable(selected, role = Role.RadioButton) { tint(color) }
                    .semantics { contentDescription = label }
                    .padding(4.dp),
                contentAlignment = Alignment.Center
            ) {
                Box(
                    Modifier.size(36.dp)
                        .then(if (selected) Modifier.border(2.dp, fill, CircleShape) else Modifier)
                        .padding(3.5.dp)
                        .background(fill, CircleShape),
                    contentAlignment = Alignment.Center
                ) {
                    if (selected) Glyph(R.drawable.ic_tick_02, size = 16.dp, tint = if (fill.luminance() > .18f) Color.Black else Color.White)
                }
            }
        }
        val pickColorLabel = tr(R.string.pick_color)
        Box(
            Modifier.size(48.dp).clip(CircleShape)
                .clickable(role = Role.Button) { custom = true }
                .semantics { contentDescription = pickColorLabel },
            contentAlignment = Alignment.Center
        ) {
            Box(
                Modifier.size(26.dp)
                    .border(2.5.dp, palette.primary, CircleShape)
                    .padding(2.5.dp)
                    .background(palette.surface, CircleShape)
            )
        }
    }
    if (custom) ColorCard(accent, { custom = false }) { tint(it); custom = false }
}

private fun Modifier.pick(change: (Float,Float) -> Unit) = pointerInput(Unit) {
    awaitEachGesture {
        val down = awaitFirstDown()
        down.consume()
        fun update(pos: Offset) = change((pos.x / size.width).coerceIn(0f,1f), (pos.y / size.height).coerceIn(0f,1f))
        update(down.position)
        while (true) {
            val next = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
            next.consume()
            if (!next.pressed) break
            update(next.position)
        }
    }
}

@Composable
private fun ColorCard(accent: Int, close: () -> Unit, apply: (Int) -> Unit) {
    val initial = if (accent == 0) 0xff2f63d0.toInt() else accent
    fun hsv(rgb: Int) = FloatArray(3).also { android.graphics.Color.colorToHSV(rgb,it) }
    fun label(rgb: Int) = "#%06X".format(rgb and 0xffffff)
    val start = remember { hsv(initial) }
    var hue by remember { mutableFloatStateOf(start[0]) }
    var saturation by remember { mutableFloatStateOf(start[1]) }
    var brightness by remember { mutableFloatStateOf(start[2]) }
    var input by remember { mutableStateOf(label(initial)) }
    fun current() = Color.hsv(hue,saturation,brightness)
    val hex = input.removePrefix("#")
    val valid = hex.matches(Regex("[a-fA-F0-9]{6}"))
    val spectrum = remember { Brush.horizontalGradient((0..6).map { Color.hsv(it*60f,1f,1f) }) }
    LiteDialog(tr(R.string.pref_accent),close,tr(R.string.cancel)) {
        Canvas(Modifier.fillMaxWidth().height(160.dp).clip(controlShape).pick { x,y ->
            saturation = x
            brightness = 1-y
            input = label(current().toArgb())
        }) {
            drawRect(Brush.horizontalGradient(listOf(Color.White, Color.hsv(hue,1f,1f))))
            drawRect(Brush.verticalGradient(listOf(Color.Transparent,Color.Black)))
            val point = Offset(size.width*saturation, size.height*(1-brightness))
            drawCircle(Color.Black.copy(.45f), 9.dp.toPx(),point,style = Stroke(3.dp.toPx()))
            drawCircle(Color.White, 8.dp.toPx(),point,style = Stroke(2.dp.toPx()))
        }
        Canvas(Modifier.fillMaxWidth().height(42.dp).pick { x,_ ->
            hue = x*360f
            input = label(current().toArgb())
        }) {
            val radius = 9.dp.toPx()
            drawRoundRect(spectrum, Offset(0f,center.y-radius), androidx.compose.ui.geometry.Size(size.width,2*radius),
                androidx.compose.ui.geometry.CornerRadius(radius))
            val point = Offset((size.width*hue/360).coerceIn(radius,size.width-radius),center.y)
            drawCircle(Color.White,11.dp.toPx(),point)
            drawCircle(Color.hsv(hue,1f,1f),8.dp.toPx(),point)
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Spacer(Modifier.size(44.dp).background(current(),controlShape).border(1.dp,palette.outlineVariant,controlShape))
            Box(Modifier.weight(1f)) {
                LiteField(input,tr(R.string.pref_hex),error = !valid) {
                    input = it.trim().take(7)
                    val raw = input.removePrefix("#")
                    if (raw.matches(Regex("[a-fA-F0-9]{6}"))) {
                        val next = hsv(raw.toInt(16) or 0xff000000.toInt())
                        hue = next[0]; saturation = next[1]; brightness = next[2]
                    }
                }
            }
        }
        DialogFooter(divided = true) {
            DialogAction({ apply(0) }, tone = Tone.Secondary) { Text(tr(R.string.restore_defaults)) }
            DialogAction({ apply(hex.toInt(16) or 0xff000000.toInt()) }, enabled = valid) { Text(tr(R.string.pref_apply)) }
        }
    }
}
