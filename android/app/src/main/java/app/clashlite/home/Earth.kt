package app.clashlite.home

import androidx.compose.foundation.layout.Spacer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.geometry.center
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.ui.isDark
import app.clashlite.ui.liteColors
import app.clashlite.ui.palette
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.math.cos
import kotlin.math.sin

// 大量每帧重建的曲线会迫使 HWUI 反复栅格化整张星图。按投影结果批量画
// 独立线段，坐标缓冲区只在地图数据或绘制尺寸变化时分配。
internal class GlobeLines(capacity: Int) {
    val coordinates = FloatArray(4 * capacity)
    var size = 0
        private set

    fun reset() { size = 0 }

    fun add(a: Offset, b: Offset) {
        coordinates[size++] = a.x
        coordinates[size++] = a.y
        coordinates[size++] = b.x
        coordinates[size++] = b.y
    }

    fun project(vertices: FloatArray, view: GlobeProjection, origin: Offset, radius: Float) {
        var previous = Offset.Unspecified
        for (i in vertices.indices step 3) {
            val p = view.project(vertices[i], vertices[i + 1], vertices[i + 2])
            if (p.isSpecified) {
                val point = origin + p * radius
                if (previous.isSpecified) add(previous, point)
                previous = point
            } else {
                // 地平线两侧不可跨越背面连线。
                previous = Offset.Unspecified
            }
        }
    }
}

private class StarChart(private val data: EarthPoints?, val origin: Offset, val radius: Float) {
    val shore = GlobeLines(data?.coast?.sumOf { it.size / 3 } ?: 0)
    val grid = GlobeLines(data?.grid?.sumOf { it.size / 3 } ?: 0)
    private val starCount = (data?.stars?.size ?: 0) / 3
    private val points = Array(3) { FloatArray(starCount * 2) }
    private val stride = 23
    private val lights = FloatArray(((starCount + stride - 1) / stride) * 2)
    val links = GlobeLines(lights.size) // Each light reaches at most two earlier points.
    var lightCount = 0
        private set

    fun light(index: Int) = Offset(lights[2 * index], lights[2 * index + 1])

    private val sizes = IntArray(3)
    private var last = Offset.Unspecified

    fun turn(angles: Offset) {
        if (data == null || last == angles) return
        last = angles
        val view = GlobeProjection(angles.x, angles.y)
        shore.reset()
        grid.reset()
        links.reset()
        lightCount = 0
        sizes.fill(0)
        for (vertices in data.grid) grid.project(vertices, view, origin, radius)
        for (vertices in data.coast) shore.project(vertices, view, origin, radius)
        val stars = data.stars
        for (i in stars.indices step 3) {
            val p = view.project(stars[i], stars[i + 1], stars[i + 2])
            if (!p.isSpecified) continue
            val v = origin + p * radius
            val distance = p.getDistanceSquared()
            val tier = when {
                distance > .87f || i % 5 == 0 -> 0
                i % 7 == 0 -> 2
                else -> 1
            }
            points[tier][sizes[tier]++] = v.x
            points[tier][sizes[tier]++] = v.y
            if (i % (3 * stride) != 0 || distance > .92f) continue
            var edges = 0
            for (index in 0 until lightCount) {
                val point = light(index)
                if ((v - point).getDistanceSquared() < radius * radius * .074f) {
                    links.add(point, v)
                    if (++edges == 2) break
                }
            }
            lights[2 * lightCount] = v.x
            lights[2 * lightCount + 1] = v.y
            lightCount++
        }
    }

    fun drawStars(canvas: android.graphics.Canvas, batch: GlobeBatch, paints: Array<GlobeBrush>) {
        for (tier in points.indices) batch.draw(canvas, points[tier], sizes[tier], paints[tier])
    }
}

private fun DrawScope.spark(p: Offset, radius: Float, color: Color) {
    drawCircle(color.copy(alpha = color.alpha * .18f), radius * 1.45f, p)
    drawCircle(color, radius * .42f, p)
    val u = Offset(radius, 0f)
    val v = Offset(0f, radius)
    drawLine(color, p - u, p + u, radius * .16f, StrokeCap.Round)
    drawLine(color, p - v, p + v, radius * .16f, StrokeCap.Round)
}

@Composable
internal fun StarGlobe(angles: State<Offset>, pin: Offset, label: Rect, modifier: Modifier) {
    val res = LocalResources.current
    val data = produceState<EarthPoints?>(null, res) {
        value = withContext(Dispatchers.Default) { EarthPoints.read(res.openRawResource(R.raw.earth_points)) }
    }.value
    val ink = palette.primary
    val dark = palette.isDark
    Spacer(modifier.graphicsLayer().drawWithCache {
        val chart = StarChart(data, size.center, size.height * GlobeRadius)
        val drawGlobe = chart.artwork(size, ink, dark, pin, label)
        onDrawBehind {
            chart.turn(angles.value)
            drawGlobe()
        }
    })
}

// 设置的三张缩略图共用一次静态投影。只读内置地图，不启动首页的定位、转动和采样。
internal class GlobePreviews(data: EarthPoints) {
    val frame = Size(344f, 200f)
    private val globe = StarChart(data, frame.center, frame.height * .395f).apply { turn(Offset(104f, 26f)) }
    private val day = globe.artwork(frame, liteColors(false).primary, dark = false)
    private val night = globe.artwork(frame, liteColors(true).primary, dark = true)

    fun draw(scope: DrawScope, dark: Boolean) = with(scope) {
        scale(size.width / frame.width, size.height / frame.height, pivot = Offset.Zero) {
            if (dark) night() else day()
        }
    }
}

@Composable
internal fun rememberGlobePreviews(): GlobePreviews? {
    val res = LocalResources.current
    return produceState<GlobePreviews?>(null, res) {
        value = withContext(Dispatchers.Default) {
            GlobePreviews(EarthPoints.read(res.openRawResource(R.raw.earth_points)))
        }
    }.value
}

private fun StarChart.artwork(
    size: Size, ink: Color, dark: Boolean, pin: Offset = Offset.Unspecified, label: Rect = Rect.Zero
): DrawScope.() -> Unit {
    val chart = this
    val r = radius
    val light = if (dark) lerp(ink, Color.White, .55f) else ink
    val batch = GlobeBatch()
    val paints = Array(3) { index ->
        GlobeBrush(ink.copy((if (dark) .33f else .27f) + index * .16f).toArgb(),
            r * (.012f + index * .0065f), points = true)
    }
    val hair = (r * .0065f).coerceAtLeast(1f)
    val gridPaint = GlobeBrush(ink.copy(if (dark) .19f else .14f).toArgb(), hair)
    val shorePaint = GlobeBrush(ink.copy(if (dark) .65f else .50f).toArgb(), hair * 1.4f)
    val linkPaint = GlobeBrush(ink.copy(.4f).toArgb(), hair * 1.2f)
    val rimStroke = Stroke(hair * 1.7f)
    val arcStroke = Stroke(hair * 1.6f, cap = StrokeCap.Round)
    val halo = Brush.radialGradient(
        0f to Color.Transparent, .76f to ink.copy(if (dark) .14f else .08f),
        1f to ink.copy(0f), center = origin, radius = r * 1.28f
    )
    val ocean = Brush.radialGradient(
        0f to ink.copy(if (dark) .035f else .018f),
        .78f to ink.copy(if (dark) .09f else .045f),
        1f to ink.copy(if (dark) .23f else .12f),
        center = origin - Offset(.16f, .25f) * r, radius = r * 1.29f
    )
    val orbital = Size(r * 3.56f, r * .68f)
    val topLeft = origin - Offset(orbital.width, orbital.height) * .5f
    val arc = Brush.horizontalGradient(
        0f to ink.copy(.44f), .36f to ink.copy(.17f), .7f to ink.copy(.22f), 1f to ink.copy(.02f),
        startX = topLeft.x, endX = topLeft.x + orbital.width
    )
    val sky = ArrayList<Pair<Offset, Float>>()
    for (i in 1..59) {
        val t = i * 2.3999632f
        val p = origin + Offset(cos(t) * (1.22f + (i % 11) * .133f), sin(t) * 1.06f) * r
        if (p.x in 0f..size.width && p.y in 0f..size.height &&
            (p - origin).getDistanceSquared() > r * r * 1.13f &&
            mapDotVisibility(p, label, hair * 3, hair * 7) > .9f) sky.add(p to (if (i % 9 == 0) .034f else .009f))
    }
    return {
        sky.forEach { (p, k) ->
            if (k > .01f) spark(p, r * k, ink.copy(.6f))
            else drawCircle(ink.copy(.28f), maxOf(1f, r * k), p)
        }
        drawCircle(halo, r * 1.28f, origin)
        drawCircle(ocean, r, origin)
        val canvas = drawContext.canvas.nativeCanvas
        batch.draw(canvas, chart.grid.coordinates, chart.grid.size, gridPaint)
        drawCircle(ink.copy(if (dark) .46f else .31f), r, origin, style = rimStroke)
        batch.draw(canvas, chart.shore.coordinates, chart.shore.size, shorePaint)
        chart.drawStars(canvas, batch, paints)
        batch.draw(canvas, chart.links.coordinates, chart.links.size, linkPaint)
        for (i in 0 until chart.lightCount) {
            val p = chart.light(i)
            if (i % 6 == 0) spark(p, .047f * r, light)
            else {
                drawCircle(ink.copy(.15f), .042f * r, p)
                drawCircle(light, .019f * r, p)
            }
        }
        rotate(-17f, origin) {
            drawArc(arc, 38f, 185f, false, topLeft, orbital, style = arcStroke)
            spark(origin + Offset(-1.78f, 0f) * r, .054f * r, light.copy(.84f))
        }
        if (pin.isSpecified && !label.isEmpty) {
            val start = origin + pin * r + Offset(.16f * r, 0f)
            val end = Offset(label.left - 5.dp.toPx(), start.y)
            if (end.x > start.x) drawLine(ink.copy(.53f), start, end, hair * 1.8f, StrokeCap.Round)
        }
    }
}
