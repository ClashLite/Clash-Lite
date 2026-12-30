package app.clashlite.home

import androidx.compose.foundation.layout.Spacer
import androidx.compose.runtime.Composable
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.ui.isDark
import app.clashlite.ui.palette
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.math.cos
import kotlin.math.sin

// An orthographic horizon splits a coastline instead of connecting it across the back of the globe.
private class StarChart(view: GlobeProjection, data: EarthPoints?, origin: Offset, radius: Float) {
    val shore = Path()
    val grid = Path()
    val stars = List(3) { ArrayList<Offset>() }
    val links = Path()
    val lights = ArrayList<Offset>()

    init {
        fun line(path: Path, n: Int, sample: (Int) -> Offset) {
            var previous = false
            repeat(n) { i ->
                val p = sample(i)
                if (p.isSpecified) {
                    val v = origin + p * radius
                    if (previous) path.lineTo(v.x, v.y) else path.moveTo(v.x, v.y)
                }
                previous = p.isSpecified
            }
        }
        for (lon in -180 until 180 step 30) line(grid, 61) { view.at(lon.toFloat(), it * 3f - 90f) }
        for (lat in -60..60 step 30) line(grid, 121) { view.at(it * 3f - 180f, lat.toFloat()) }

        fun sample(points: FloatArray, i: Int) = view.project(points[i], points[i + 1], points[i + 2])
        data?.coast?.forEach { ring -> line(shore, ring.size / 3) { sample(ring, it * 3) } }
        data?.stars?.let { points ->
            for (i in points.indices step 3) {
                val p = sample(points, i)
                if (!p.isSpecified) continue
                val v = origin + p * radius
                val tier = when {
                    p.getDistanceSquared() > .87f || i % 5 == 0 -> 0
                    i % 7 == 0 -> 2
                    else -> 1
                }
                stars[tier].add(v)
                if (i % 23 != 0 || p.getDistanceSquared() > .92f) continue
                // Short, sparse constellation edges retain the silhouette at small sizes.
                var edges = 0
                for (point in lights) {
                    if ((v - point).getDistanceSquared() < radius * radius * .074f) {
                        links.moveTo(point.x, point.y)
                        links.lineTo(v.x, v.y)
                        if (++edges == 2) break
                    }
                }
                lights.add(v)
            }
        }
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
internal fun StarGlobe(view: GlobeProjection, pin: Offset, label: Rect, modifier: Modifier) {
    val res = LocalContext.current.resources
    val data = produceState<EarthPoints?>(null, res) {
        value = withContext(Dispatchers.Default) { EarthPoints.read(res.openRawResource(R.raw.earth_points)) }
    }.value
    val ink = palette.primary
    val dark = palette.isDark
    val light = if (dark) lerp(ink, Color.White, .55f) else ink
    Spacer(modifier.graphicsLayer().drawWithCache {
        val r = size.height * GlobeRadius
        val origin = size.center
        val chart = StarChart(view, data, origin, r)
        val hair = (r * .0065f).coerceAtLeast(1f)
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
        onDrawBehind {
            sky.forEach { (p, k) ->
                if (k > .01f) spark(p, r * k, ink.copy(.6f))
                else drawCircle(ink.copy(.28f), maxOf(1f, r * k), p)
            }
            drawCircle(halo, r * 1.28f, origin)
            drawCircle(ocean, r, origin)
            drawPath(chart.grid, ink.copy(if (dark) .19f else .14f), style = Stroke(hair))
            drawCircle(ink.copy(if (dark) .46f else .31f), r, origin, style = Stroke(hair * 1.7f))
            drawPath(chart.shore, ink.copy(if (dark) .65f else .50f), style = Stroke(hair * 1.4f, join = StrokeJoin.Round))
            for ((index, points) in chart.stars.withIndex()) {
                drawPoints(points, PointMode.Points, ink.copy((if (dark) .33f else .27f) + index * .16f),
                    strokeWidth = r * (.012f + index * .0065f), cap = StrokeCap.Round)
            }
            drawPath(chart.links, ink.copy(.4f), style = Stroke(hair * 1.2f))
            for ((i, p) in chart.lights.withIndex()) {
                if (i % 6 == 0) spark(p, .047f * r, light)
                else {
                    drawCircle(ink.copy(.15f), .042f * r, p)
                    drawCircle(light, .019f * r, p)
                }
            }
            rotate(-17f, origin) {
                drawArc(arc, 38f, 185f, false, topLeft, orbital, style = Stroke(hair * 1.6f, cap = StrokeCap.Round))
                spark(origin + Offset(-1.78f, 0f) * r, .054f * r, light.copy(.84f))
            }
            if (pin.isSpecified && !label.isEmpty) {
                val start = origin + pin * r + Offset(.16f * r, 0f)
                val end = Offset(label.left - 5.dp.toPx(), start.y)
                if (end.x > start.x) drawLine(ink.copy(.53f), start, end, hair * 1.8f, StrokeCap.Round)
            }
        }
    })
}
