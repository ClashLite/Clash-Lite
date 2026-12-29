package app.clashlite.home

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.platform.LocalConfiguration
import java.time.LocalDate
import java.time.format.TextStyle
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.ServiceClient
import app.clashlite.android.Flow
import app.clashlite.ui.*
import java.util.Locale

internal fun bytesLabel(count: Long): String {
    val units = arrayOf("B", "KB", "MB", "GB", "TB", "PB", "EB")
    var n = count.coerceAtLeast(0).toDouble()
    var i = 0
    while (n >= 1024 && i < units.lastIndex) { n /= 1024; i++ }
    return (if (i == 0) n.toInt().toString() else String.format(Locale.ROOT, "%.2f", n)) + " " + units[i]
}

@Composable
private fun WeeklyTraffic(week: List<Long>, month: Long, history: () -> Unit) {
    val locale = LocalConfiguration.current.locales[0]
    val today = LocalDate.now()
    val peak = week.maxOrNull() ?: 0L
    Panel {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.traffic), Modifier.weight(1f), fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
            LiteTool(history, tone = Tone.Plain) {
                Text(stringResource(R.string.dashboard_month))
                Glyph(R.drawable.ic_arrow_right_01, size = 14.dp)
            }
        }
        Spacer(Modifier.height(6.dp))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            listOf(R.string.today to week.first(), R.string.month to month).forEach { (title, amount) ->
                Column(Modifier.weight(1f).background(if (title == R.string.today) palette.primaryContainer
                    else palette.surfaceContainerLow, RoundedCornerShape(16.dp)).padding(14.dp)) {
                    val ink = if (title == R.string.today) palette.onPrimaryContainer else palette.onSurface
                    Caption(stringResource(title), ink)
                    Spacer(Modifier.height(4.dp))
                    Text(bytesLabel(amount), fontWeight = FontWeight.Bold, fontSize = 21.sp, color = ink,
                        style = LocalTextStyle.current.copy(fontFeatureSettings = "tnum"))
                }
            }
        }
        Spacer(Modifier.height(12.dp))
        if (peak == 0L) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center,
                verticalAlignment = Alignment.CenterVertically) {
                Image(painterResource(if (palette.isDark) R.drawable.home_sleep_dark else R.drawable.home_sleep_light),
                    null, Modifier.width(94.dp).aspectRatio(244f / 106f))
                Spacer(Modifier.width(12.dp))
                Caption(stringResource(R.string.empty_week))
            }
        } else {
            Caption(stringResource(R.string.traffic_week))
            Row(Modifier.fillMaxWidth().padding(top = 10.dp)) {
                for (i in week.indices.reversed()) {
                    val color = if (i == 0) palette.primary else palette.primary.copy(.55f)
                    Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
                        Box(Modifier.height(60.dp).width(15.dp).background(palette.surfaceContainerLow, RoundedCornerShape(8.dp)),
                            contentAlignment = Alignment.BottomCenter) {
                            if (week[i] > 0L) Spacer(Modifier.fillMaxWidth()
                                .height((60f * week[i] / peak).coerceAtLeast(3f).dp).background(color, RoundedCornerShape(8.dp)))
                        }
                        Spacer(Modifier.height(5.dp))
                        Caption(today.minusDays(i.toLong()).dayOfWeek.getDisplayName(TextStyle.SHORT, locale))
                    }
                }
            }
        }
    }
}

@Composable
internal fun Traffic(client: ServiceClient) {
    val totals = client.speed
    var history by rememberSaveable { mutableStateOf(false) }
    if (history) {
        androidx.activity.compose.BackHandler { history = false }
        Panel {
            app.clashlite.pages.Heading(stringResource(R.string.dashboard_month), stringResource(R.string.done)) { history = false }
            val today = java.time.LocalDate.now()
            val peak = totals.days.maxOrNull()?.coerceAtLeast(1L) ?: 1L
            LazyColumn(Modifier.fillMaxWidth().height(265.dp)) {
                itemsIndexed(totals.days, key = { i, _ -> today.toEpochDay() - i }) { i, amount ->
                    Row(Modifier.fillMaxWidth().padding(vertical = 9.dp), horizontalArrangement = Arrangement.SpaceBetween) {
                        Text(today.minusDays(i.toLong()).toString(),
                            style = LocalTextStyle.current.copy(fontFeatureSettings = "tnum"))
                        Text(bytesLabel(amount),
                            style = LocalTextStyle.current.copy(fontFeatureSettings = "tnum"))
                    }
                    Meter(amount.toFloat() / peak, Modifier.fillMaxWidth())
                }
            }
        }
        return
    }
    if (!client.state.connected) {
        WeeklyTraffic(totals.days.take(7), totals.month) { history = true }
        return
    }
    val flows = client.flows
    val current = flows.lastOrNull()
    val down = palette.primary
    val up = palette.tertiary
    var long by rememberSaveable { mutableStateOf(false) }
    val window = if (long) 300 else 60
    val peak = flows.asSequence().filter { (current?.second ?: 0L) - it.second <= window }
        .maxOfOrNull { maxOf(it.up, it.down) }?.coerceAtLeast(1L)?.toFloat() ?: 1f
    val grid = palette.outlineVariant
    val dark = palette.isDark
    val ring = palette.surface
    Panel {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                LiteTool({ history = true }, tone = Tone.Plain) {
                    Text(stringResource(R.string.traffic))
                    Glyph(R.drawable.ic_arrow_right_01, size = 14.dp)
                }
            }
            Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                LiteSegments(
                    labels = listOf(stringResource(R.string.minutes1), stringResource(R.string.minutes5)),
                    selected = if (long) 1 else 0,
                    modifier = Modifier.widthIn(max = 156.dp),
                    compact = true
                ) { long = it == 1 }
            }
        }
        SpeedReadout(current)
        val chart = Modifier.fillMaxWidth().padding(top = 12.dp).height(96.dp)
        if (current == null) {
            EmptyHint(stringResource(R.string.no_traffic), chart)
        } else Canvas(chart) {
            val dash = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 4.dp.toPx()))
            for (i in 0..3) {
                val y = size.height * i / 3
                drawLine(grid.copy(.75f), Offset(0f, y), Offset(size.width, y), .8.dp.toPx(), pathEffect = dash)
            }
            for (download in listOf(true, false)) {
                val color = if (download) down else up
                val strokePath = Path()
                val fillPath = Path()
                var last = -1L
                var segStartX = 0f
                var lastX = 0f
                var lastY = size.height
                var hasSegment = false
                for (point in flows) {
                    val age = current.second - point.second
                    if (age > window) continue
                    val x = size.width * (1f - age.toFloat() / window)
                    val y = size.height * (1f - (if (download) point.down else point.up) / peak)
                    if (last < 0 || point.second - last > 2) {
                        if (hasSegment) {
                            fillPath.lineTo(lastX, size.height)
                            fillPath.lineTo(segStartX, size.height)
                            fillPath.close()
                        }
                        strokePath.moveTo(x, y)
                        fillPath.moveTo(x, y)
                        segStartX = x
                        hasSegment = true
                    } else {
                        strokePath.lineTo(x, y)
                        fillPath.lineTo(x, y)
                    }
                    last = point.second
                    lastX = x
                    lastY = y
                }
                if (hasSegment) {
                    fillPath.lineTo(lastX, size.height)
                    fillPath.lineTo(segStartX, size.height)
                    fillPath.close()
                    drawPath(
                        fillPath,
                        Brush.verticalGradient(listOf(color.copy(if (dark) .26f else .16f), Color.Transparent))
                    )
                    drawPath(
                        strokePath,
                        color,
                        style = Stroke(2.2.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round)
                    )
                    val dotCenter = Offset(lastX, lastY)
                    drawCircle(color.copy(.22f), 6.5.dp.toPx(), dotCenter)
                    drawCircle(ring, 4.dp.toPx(), dotCenter)
                    drawCircle(color, 2.8.dp.toPx(), dotCenter)
                }
            }
        }
        Row(Modifier.fillMaxWidth().padding(top = 6.dp, bottom = 12.dp), horizontalArrangement = Arrangement.SpaceBetween) {
            Caption(stringResource(if (long) R.string.ago5 else R.string.ago))
            Caption(stringResource(R.string.now))
        }
        HorizontalDivider(Modifier.padding(bottom = 12.dp), color = palette.outlineVariant)
        Row {
            listOf(R.string.today to bytesLabel(totals.today), R.string.month to bytesLabel(totals.month)).forEach { (name, value) ->
                Column(Modifier.weight(1f)) {
                    Caption(stringResource(name))
                    Text(
                        value,
                        fontSize = 18.sp,
                        fontWeight = FontWeight.SemiBold,
                        style = LocalTextStyle.current.copy(fontFeatureSettings = "tnum")
                    )
                }
            }
        }
    }
}

@Composable
internal fun SpeedReadout(current: Flow?, minimal: Boolean = false) {
    val down = palette.primary
    val up = palette.tertiary
    Row(Modifier.fillMaxWidth()) {
        listOf(true, false).forEach { download ->
            val color = if (download) down else up
            val value = bytesLabel((if (download) current?.down else current?.up) ?: 0L)
            Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
                Caption(if (download) "↓  " + stringResource(R.string.down) else "↑  " + stringResource(R.string.up), color)
                if (minimal) {
                    androidx.compose.foundation.text.BasicText(
                        value.substringBefore(" "),
                        style = MaterialTheme.typography.headlineLarge.copy(
                            color = palette.onSurface,
                            fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace,
                            fontWeight = FontWeight.Bold),
                        autoSize = androidx.compose.foundation.text.TextAutoSize.StepBased(12.sp, 34.sp),
                        maxLines = 1
                    )
                    Caption(value.substringAfter(" ") + "/s", palette.onSurfaceVariant)
                } else Row(verticalAlignment = Alignment.Bottom) {
                    Text(
                        value.substringBefore(" "),
                        fontWeight = FontWeight.Bold,
                        fontSize = 26.sp,
                        letterSpacing = (-0.5).sp,
                        style = LocalTextStyle.current.copy(fontFeatureSettings = "tnum")
                    )
                    Text(" " + value.substringAfter(" ") + "/s", Modifier.padding(bottom = 3.dp), fontSize = 12.sp, color = palette.onSurfaceVariant)
                }
            }
        }
    }
}
