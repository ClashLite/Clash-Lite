package app.clashlite.home

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.LocalTextStyle
import androidx.compose.ui.AbsoluteAlignment
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.layout.boundsInParent
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.ui.RegionBadge
import app.clashlite.ui.palette

// 星光避开实测旗帜和地区文字范围，保留透明背景。
internal fun mapDotVisibility(point: Offset, label: Rect, radius: Float, feather: Float): Float {
    if (label.isEmpty) return 1f
    val dx = maxOf(label.left - point.x, point.x - label.right)
    val dy = maxOf(label.top - point.y, point.y - label.bottom)
    return ((maxOf(dx, dy) - radius) / feather).coerceIn(0f, 1f)
}

internal const val GlobeRadius = .442f
internal const val GlobeLabelWidth = .278f

@Composable
internal fun RegionMap(code: String, country: String, point: Pair<Float, Float>?, hint: String,
                       connected: Boolean, lookup: Boolean, active: Boolean, phase: State<Float>?) {
    val target = GlobeProjection.direction(point ?: regionCenters[hint])
    val motion = rememberGlobeMotion(target, lookup, point != null, active)
    val arrived = !lookup && motion.settled == target
    val pin = remember(point, arrived) {
        if (arrived && point != null) GlobeProjection.facing(point).at(point.first, point.second)
        else Offset.Unspecified
    }
    val ink = palette.primary
    val ring = palette.surface
    val beacon = if (connected) ink else palette.onSurfaceVariant
    BoxWithConstraints(Modifier.widthIn(max = 370.dp).fillMaxWidth().aspectRatio(240f / 108f)) {
        val labelBounds = remember(code, country, arrived) { mutableStateOf(Rect.Zero) }
        val radius = maxHeight * GlobeRadius
        val delta = if (pin.isSpecified) radius * pin.y else 0.dp
        StarGlobe(motion.angles, pin, labelBounds.value, Modifier.matchParentSize())
        if (pin.isSpecified) {
            val extent = radius * .42f
            val x = radius * pin.x
            // Once the projection is stationary, only the beacon needs to redraw.
            Canvas(Modifier.align(Alignment.Center).absoluteOffset(x, delta)
                .size(extent * 2f).graphicsLayer()) {
                val r = size.minDimension * .5f
                val step = if (connected) breathingLight(phase?.value ?: .25f) else 0f
                if (connected) {
                    drawCircle(ink.copy(.07f + .08f * step), r * (.58f + .4f * step))
                    drawCircle(ink.copy(.25f + .36f * step), r * (.46f + .21f * step),
                        style = Stroke(r * .034f))
                }
                drawCircle(beacon.copy(.19f + .15f * step), r * (.36f + .11f * step))
                drawCircle(ring, r * .258f)
                drawCircle(beacon, r * (.15f + .036f * step))
            }
        }
        if (arrived && country.isNotBlank()) {
            MapLabel(code, country, maxWidth < 260.dp, Modifier.align(AbsoluteAlignment.CenterRight)
                .absoluteOffset(y = delta)
                .width(maxWidth * GlobeLabelWidth)
                .onGloballyPositioned { labelBounds.value = it.boundsInParent() })
        }
    }
}

@Composable
private fun MapLabel(code: String, country: String, small: Boolean, modifier: Modifier) {
    val name: @Composable (Modifier) -> Unit = { textModifier ->
        BasicText(country, textModifier, style = LocalTextStyle.current.copy(color = palette.onSurface,
            lineHeight = if (small) 14.sp else 19.sp, fontWeight = FontWeight.Bold),
            autoSize = if (small) TextAutoSize.StepBased(10.sp, 12.sp, .5.sp)
                else TextAutoSize.StepBased(12.sp, 16.sp, .5.sp),
            maxLines = if (small || country.length > 10) 2 else 1, overflow = TextOverflow.Ellipsis)
    }
    if (small) {
        Column(modifier, verticalArrangement = Arrangement.spacedBy(2.dp)) {
            RegionBadge(code, 15.dp, describe = false)
            name(Modifier)
        }
    } else Row(modifier, horizontalArrangement = Arrangement.spacedBy(5.dp),
        verticalAlignment = Alignment.CenterVertically) {
        RegionBadge(code, 18.dp, describe = false)
        name(Modifier.weight(1f, fill = false))
    }
}
