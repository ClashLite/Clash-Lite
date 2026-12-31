package app.clashlite.home

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.*
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.*
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.ui.*

@Composable
internal fun Power(on: Boolean, diameter: Dp, enabled: Boolean, phase: State<Float>?, large: Boolean, toggle: () -> Unit) {
    val label = stringResource(if (on) R.string.stop else R.string.start)
    val colors = palette
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed) .93f else 1f, spring(.78f, 640f), label = "powerScale")
    val top by animateColorAsState(if (on) colors.gradientTop else colors.idlePower, label = "powerTop")
    val mid by animateColorAsState(if (on) colors.primary else colors.idlePower, label = "powerCenter")
    val end by animateColorAsState(if (on) colors.gradientEnd else colors.idlePower, label = "powerEnd")
    val ink by animateColorAsState(if (on) colors.iconOn(colors.primary) else colors.iconInk, label = "powerInk")
    Spacer(Modifier.size(diameter)
        .graphicsLayer { scaleX = scale; scaleY = scale }
        .clip(CircleShape).clickable(source, null, enabled, role = Role.Button, onClick = toggle)
        .semantics { contentDescription = label }
        .drawWithCache {
            val radius = size.minDimension * if (large) (59f / 170f) else .5f
            val offset = Offset(radius * .7f, radius)
            val center = size.center
            val accent = mid
            val fill = Brush.linearGradient(0f to top, .52f to accent, 1f to end,
                start = center - offset, end = center + offset)
            val unit = radius * if (large) 40f / 59f / 24f else 25f / 31f / 24f
            val r = 9f * unit
            val line = (if (large) 1.9f else 2f) * unit
            val stroke = Stroke(line, cap = StrokeCap.Round)
            // 呼吸只改变两个光圈，尺寸、渐变与描边不用逐帧重建。
            onDrawBehind {
                if (large && on) {
                    val t = phase?.value ?: 0f
                    for (ring in 0..1) {
                        val fraction = breathingLight(t - .162f * ring)
                        val opacity = (.72f - .38f * fraction) * if (ring == 0) .13f else .10f
                        val outer = size.minDimension * (if (ring == 0) .5f else 70f / 170f)
                        drawCircle(accent.copy(opacity), outer * (.95f + .11f * fraction))
                    }
                }
                drawCircle(fill, radius)
                drawArc(ink, -45f, 270f, false, center - Offset(r, r), Size(r * 2, r * 2), style = stroke)
                drawLine(ink, center - Offset(0f, 10f * unit), center, line, StrokeCap.Round)
            }
        })
}

@Composable
internal fun Modifier.homeGlow(running: Boolean): Modifier {
    val accent = palette.primary
    val dark = palette.isDark
    val opacity = animateFloatAsState(if (running) 1f else .45f, tween(420), label = "homeGlow")
    return drawWithCache {
        val glow = Brush.radialGradient(
            listOf(accent.copy(if (dark) .23f else .16f), accent.copy(alpha = 0f)),
            center = Offset(size.width * .5f, size.height * .42f),
            radius = minOf(size.minDimension * .61f, 300.dp.toPx()).coerceAtLeast(1f)
        )
        onDrawBehind { drawRect(glow, alpha = opacity.value) }
    }
}
