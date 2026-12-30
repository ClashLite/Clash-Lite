package app.clashlite.home

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import java.time.LocalDate
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.ServiceClient
import app.clashlite.android.Flow
import app.clashlite.android.Usage
import app.clashlite.android.UsageReport
import app.clashlite.ui.*
import java.util.Locale

internal fun bytesLabel(count: Long): String = bytesLabel(count.toDouble())

private val shortUnits = arrayOf("B", "KB", "MB", "GB", "TB", "PB", "EB")
private val binaryUnits = arrayOf("B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB")

internal fun bytesLabel(count: Double): String = bytesLabel(count, shortUnits)
internal fun binaryBytesLabel(count: Long): String = bytesLabel(count.toDouble(), binaryUnits)

private fun bytesLabel(count: Double, units: Array<String>): String {
    var n = count.takeIf { it.isFinite() && it > 0 } ?: 0.0
    var i = 0
    while (n >= 1024 && i < units.lastIndex) { n /= 1024; i++ }
    return (if (i == 0) n.toInt().toString() else String.format(Locale.ROOT, "%.2f", n)) + " " + units[i]
}

@Composable
internal fun TrafficDetails(client: ServiceClient, close: () -> Unit) {
    DisposableEffect(client) {
        client.showUsage(true)
        onDispose { client.showUsage(false) }
    }
    val totals = client.speed
    var long by rememberSaveable { mutableStateOf(false) }
    val connected = client.state.connected
    val down = if (connected) totals.down else 0L
    val up = if (connected) totals.up else 0L
    val rate = "↓ " + bytesLabel(down) + "/s  ·  ↑ " + bytesLabel(up) + "/s"
    LiteDialog(stringResource(R.string.traffic), close) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(stringResource(R.string.zen_traffic), fontSize = 14.sp, lineHeight = 20.sp,
                fontWeight = FontWeight.SemiBold)
            BasicText(rate, Modifier.weight(1f), maxLines = 1,
                style = LocalTextStyle.current.copy(color = palette.onSurfaceVariant,
                    fontFeatureSettings = "tnum", textAlign = TextAlign.End),
                autoSize = TextAutoSize.StepBased(9.sp, 12.sp, .5.sp))
        }
        LiteSegments(listOf(stringResource(R.string.minutes1), stringResource(R.string.minutes5)),
            if (long) 1 else 0, compact = true) { long = it == 1 }
        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            val measured = connected && client.flows.isNotEmpty()
            Box(Modifier.fillMaxWidth().height(76.dp), contentAlignment = Alignment.Center) {
                if (measured) Sparkline(client.flows, if (long) 300 else 60)
                else Caption(stringResource(R.string.no_traffic))
            }
            if (measured) Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Caption(stringResource(if (long) R.string.ago5 else R.string.ago))
                Caption(stringResource(R.string.now))
            }
        }
        SettingDivider()
        UsageDetails(client.usage)
    }
}

@Composable
private fun UsageDetails(report: UsageReport?) {
    var week by rememberSaveable { mutableStateOf(false) }
    if (report == null) {
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
            Caption(stringResource(R.string.mobile_loading))
        }
        return
    }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        listOf(R.string.today to report.today.amount, R.string.month to report.month).forEach { (title, amount) ->
            Column(Modifier.weight(1f), horizontalAlignment = if (title == R.string.today) Alignment.Start else Alignment.End) {
                Caption(stringResource(title))
                Text(bytesLabel(amount.total), fontSize = 15.5.sp, lineHeight = 21.sp,
                    fontWeight = FontWeight.SemiBold, style = LocalTextStyle.current.copy(fontFeatureSettings = "tnum"))
            }
        }
    }
    LiteSegments(listOf(stringResource(R.string.traffic_week), stringResource(R.string.dashboard_month)),
        if (week) 0 else 1, compact = true) { week = it == 0 }
    val days = remember(report, week) { report.window(week).filter { it.amount.total > 0L } }
    if (days.isEmpty()) {
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
            Caption(stringResource(R.string.empty_week))
        }
        return
    }
    val total = days.fold(Usage.Zero) { sum, day -> sum + day.amount }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Caption(stringResource(R.string.down) + "  " + bytesLabel(total.down), palette.primary)
        Caption(stringResource(R.string.up) + "  " + bytesLabel(total.up), palette.tertiary)
    }
    val peak = days.maxOf { it.amount.down.toDouble() + it.amount.up }
    val download = palette.primary
    val upload = palette.tertiary
    val track = palette.surfaceContainerLow
    key(week) {
        LazyColumn(Modifier.fillMaxWidth().heightIn(max = 192.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)) {
            items(days, key = { it.day }) { day ->
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Caption(LocalDate.ofEpochDay(day.day).toString())
                    DirectionValue(day.amount.down, true, download)
                    DirectionValue(day.amount.up, false, upload)
                }
                Canvas(Modifier.padding(top = 5.dp).fillMaxWidth().height(4.dp)
                    .clip(androidx.compose.foundation.shape.CircleShape)) {
                    val split = (size.width * (day.amount.down / peak)).toFloat()
                    val upWidth = (size.width * (day.amount.up / peak)).toFloat()
                    drawRect(track)
                    drawRect(download, size = Size(split, size.height))
                    drawRect(upload, topLeft = Offset(split, 0f), size = Size(upWidth, size.height))
                }
            }
        }
    }
}

@Composable
private fun RowScope.DirectionValue(value: Long, down: Boolean, color: Color) {
    val description = stringResource(if (down) R.string.down else R.string.up) + " " + bytesLabel(value)
    BasicText((if (down) "↓ " else "↑ ") + bytesLabel(value),
        Modifier.weight(1f).clearAndSetSemantics { contentDescription = description },
        maxLines = 1, style = LocalTextStyle.current.copy(color = color,
            fontFeatureSettings = "tnum", textAlign = TextAlign.End),
        autoSize = TextAutoSize.StepBased(9.sp, 12.sp, .5.sp))
}

// 恢复前台后不连接缺失的采样点，也不把未收到数据的时间段补成流量。
@Composable
private fun Sparkline(flows: List<Flow>, window: Int) {
    val down = palette.primary
    val up = palette.tertiary
    val dark = palette.isDark
    Canvas(Modifier.fillMaxSize()) {
        val now = flows.lastOrNull()?.second ?: return@Canvas
        val peak = flows.asSequence().filter { now - it.second <= window }
            .maxOfOrNull { maxOf(it.up, it.down) }?.coerceAtLeast(1L)?.toFloat() ?: return@Canvas
        val base = size.height - 5.dp.toPx()
        for (download in listOf(true, false)) {
            val color = if (download) down else up
            val line = Path()
            val fill = Path()
            var last = -1L
            var left = 0f
            var end = Offset.Zero
            for (point in flows) {
                val age = now - point.second
                if (age > window) continue
                val x = size.width * (1f - age.toFloat() / window)
                val y = base - (base - 5.dp.toPx()) * (if (download) point.down else point.up) / peak
                if (last < 0 || point.second - last > 2) {
                    if (last >= 0) {
                        fill.lineTo(end.x, base)
                        fill.lineTo(left, base)
                        fill.close()
                    }
                    line.moveTo(x, y)
                    fill.moveTo(x, y)
                    left = x
                } else {
                    line.lineTo(x, y)
                    fill.lineTo(x, y)
                }
                last = point.second
                end = Offset(x, y)
            }
            if (download) {
                fill.lineTo(end.x, base)
                fill.lineTo(left, base)
                fill.close()
                drawPath(fill, Brush.verticalGradient(listOf(color.copy(if (dark) .26f else .16f), color.copy(0f))))
            }
            drawPath(line, color, style = Stroke((if (download) 2.dp else 1.6.dp).toPx(),
                cap = StrokeCap.Round, join = StrokeJoin.Round))
            if (flows.size == 1) drawCircle(color, 2.dp.toPx(), end)
        }
    }
}

@Composable
internal fun SpeedReadout(client: ServiceClient, compact: Boolean, details: () -> Unit) {
    val rate = client.speed
    val connected = client.state.connected
    Row(Modifier.widthIn(max = 282.dp).fillMaxWidth()
        .clip(controlShape).clickable(role = Role.Button,
            onClickLabel = stringResource(R.string.traffic), onClick = details),
        horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        for (download in listOf(true, false)) {
            val color = if (download) palette.primary else palette.tertiary
            val value = bytesLabel(if (!connected) 0L else if (download) rate.down else rate.up)
            Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
                Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(3.dp)) {
                    BasicText(value.substringBefore(" "), Modifier.weight(1f, fill = false), maxLines = 1,
                        style = LocalTextStyle.current.copy(color = palette.onSurface, fontFeatureSettings = "tnum",
                            lineHeight = if (compact) 24.sp else 32.sp, fontWeight = FontWeight.Bold, letterSpacing = (-.8).sp),
                        autoSize = TextAutoSize.StepBased(13.sp, if (compact) 21.sp else 29.sp, .5.sp))
                    Text(value.substringAfter(" ") + "/s", Modifier.padding(bottom = 3.dp), fontSize = 12.sp,
                        lineHeight = 16.sp, fontWeight = FontWeight.Medium, color = palette.onSurfaceVariant)
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(if (download) "↓" else "↑", color = color, fontWeight = FontWeight.Bold,
                        fontSize = 13.sp, lineHeight = 17.sp)
                    Caption(stringResource(if (download) R.string.down else R.string.up))
                }
            }
        }
    }
}
