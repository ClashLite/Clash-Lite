package app.clashlite.home

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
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

// 按实测字框留白，点阵在文字外缘渐显，避免给地区名加一块不透明底色。
internal fun mapDotVisibility(point: Offset, label: Rect, radius: Float, feather: Float): Float {
    if (label.isEmpty) return 1f
    val dx = maxOf(label.left - point.x, point.x - label.right)
    val dy = maxOf(label.top - point.y, point.y - label.bottom)
    return ((maxOf(dx, dy) - radius) / feather).coerceIn(0f, 1f)
}

@Composable
internal fun RegionMap(code: String, country: String, connected: Boolean) {
    val point = regionCenters[code]
    val ink = palette.primary
    val beacon = if (connected) ink else palette.onSurfaceVariant
    val ring = palette.surface
    BoxWithConstraints(Modifier.widthIn(max = 370.dp).fillMaxWidth().aspectRatio(240f / 108f)) {
        val labelBounds = remember(code, country) { mutableStateOf(Rect.Zero) }
        // 部分地区有旗帜但没有定位点。保留名称，不虚构经纬度。
        if (point == null) {
            Canvas(Modifier.matchParentSize()) {
                val dx = size.width / 48f
                val dy = size.height / 24f
                val label = labelBounds.value
                val radius = dx * .246f
                val feather = 7.dp.toPx()
                for (row in 0 until 24) for (col in 0 until 48) {
                    if (landMask[row * 2][col * 2] != '#') continue
                    val fade = minOf(1f, (row + 1f) / 5f, (24 - row) / 5f, (col + 1f) / 6f, (48 - col) / 6f)
                    val dot = Offset((col + .5f) * dx, (row + .5f) * dy)
                    val visible = mapDotVisibility(dot, label, radius, feather)
                    drawCircle(ink.copy(.36f * fade * visible), radius, dot)
                }
            }
            if (country.isNotBlank()) {
                MapLabel(code, country, maxWidth < 240.dp, Modifier.align(Alignment.Center)
                    .onGloballyPositioned { labelBounds.value = it.boundsInParent() })
            }
            return@BoxWithConstraints
        }
        val (lon, lat) = point
        val top = (lat + 25.2f).coerceIn(-18f, 80f)
        val pin = ((top - lat) / 42f).coerceIn(.17f, .83f)
        Canvas(Modifier.matchParentSize()) {
            val step = size.width / 240f
            val label = labelBounds.value
            val radius = step * 1.45f
            val feather = 7.dp.toPx()
            for (r in 0 until 19) for (c in 0 until 43) {
                val u = (c + .5f) * 5.5f / 240f
                val v = (r + .5f) * 5.5f / 108f
                val x = ((lon + (u - .48f) * 86f + 540f) % 360f * 96 / 360).toInt()
                val y = ((80f - top + v * 42f) * 48 / 140).toInt()
                if (landMask.getOrNull(y)?.getOrNull(x) != '#') continue
                val fade = ((u - .04f) / .34f).coerceIn(0f,1f) * minOf(1f,(1-u)/.08f,v/.14f,(1-v)/.14f)
                if (fade <= .02f) continue
                val dot = Offset(size.width * u, size.height * v)
                val visible = mapDotVisibility(dot, label, radius, feather)
                if (visible > 0f) drawCircle(ink.copy(.46f * fade * visible), radius, dot)
            }
            val center = Offset(size.width*.48f,size.height*pin)
            drawCircle(beacon.copy(.11f), 16 * step, center)
            drawCircle(beacon.copy(.22f), 9.5f * step, center)
            drawCircle(ring,5.2f*step,center)
            drawCircle(beacon, 3.6f * step, center)
        }
        MapLabel(code, country, maxWidth < 240.dp, Modifier.align(Alignment.CenterStart)
            .offset(x = maxWidth * .54f, y = maxHeight * (pin - .5f))
            .widthIn(max = maxWidth * .46f)
            .onGloballyPositioned { labelBounds.value = it.boundsInParent() })
    }
}

@Composable
private fun MapLabel(code: String, country: String, small: Boolean, modifier: Modifier) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(if (small) 4.dp else 6.dp),
        verticalAlignment = Alignment.CenterVertically) {
        RegionBadge(code, if (small) 16.dp else 20.dp, describe = false)
        Text(country, color = palette.onSurface, modifier = Modifier.weight(1f, fill = false),
            fontSize = if (small) 12.sp else 16.sp, lineHeight = if (small) 16.sp else 22.sp,
            fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}
