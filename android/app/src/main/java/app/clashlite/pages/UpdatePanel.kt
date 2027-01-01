package app.clashlite.pages

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import app.clashlite.BuildConfig
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.home.bytesLabel
import app.clashlite.ui.*

/** One sheet for the offer, transfer, verification, installation and error states. */
@Composable
internal fun UpdatePanel(
    client: ServiceClient, update: ClientUpdate, permission: Boolean, installing: Boolean,
    secondary: () -> Unit, primary: () -> Unit
) {
    val verifying = update.status == "verifying" || installing
    val loading = update.status == "downloading"
    val ready = update.status == "ready" && !verifying
    val failed = update.status == "failed"
    val title = tr(when {
        permission -> R.string.upgrade_allow
        failed -> R.string.upgrade_error
        ready -> R.string.upgrade_ready_title
        loading || verifying -> R.string.upgrade_progress_title
        else -> R.string.upgrade_title
    })
    val tone = when {
        failed -> palette.error
        ready && !permission -> palette.tertiary
        else -> palette.primary
    }
    val symbol = when {
        permission -> R.drawable.ic_shield
        failed -> R.drawable.ic_refresh
        ready -> R.drawable.ic_tick_02
        else -> R.drawable.ic_arrow_up_line
    }
    val surface = palette.surface
    UpdateSurface(title, tone, secondary) {
        Box(Modifier.size(74.dp).background(tone.copy(.065f), CircleShape), contentAlignment = Alignment.Center) {
            Box(Modifier.size(56.dp).background(Brush.linearGradient(listOf(tone.copy(.12f), tone.copy(.23f))), CircleShape)
                .border(1.dp, Color.White.copy(if (palette.isDark) .12f else .7f), CircleShape),
                contentAlignment = Alignment.Center) { Glyph(symbol, size = 32.dp) }
        }
        if (!glassComponents) Text(title, Modifier.padding(top = 10.dp).semantics { heading() }, color = palette.onSurface,
            fontSize = 21.sp, lineHeight = 29.sp, fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
        if (update.version.isNotBlank()) VersionLine(update, palette.accentText(surface))
        if (!permission && !failed) ReleaseNotes(client, update.version, tone, !verifying)
        when {
            permission -> StatusText(tr(R.string.upgrade_why))
            failed -> StatusText(update.message.ifBlank { tr(R.string.upgrade_invalid) }, readableInk(palette.error, surface))
            verifying -> {
                StatusText(tr(R.string.upgrade_verify))
                LinearProgressIndicator(Modifier.padding(top = 9.dp).fillMaxWidth().height(6.dp).clip(CircleShape),
                    color = tone, trackColor = tone.copy(.11f))
            }
            loading -> TransferDetails(update, tone)
            ready -> StatusText(tr(R.string.upgrade_ready), readableInk(tone, surface))
        }
        Row(Modifier.fillMaxWidth().padding(top = 21.dp).height(IntrinsicSize.Min),
            horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            ActionButton(Modifier.weight(1f), when {
                permission -> R.string.cancel
                ready -> R.string.upgrade_later_install
                loading || verifying -> R.string.upgrade_hide
                else -> R.string.upgrade_later
            }, null, false, !installing, secondary)
            val action = when {
                permission -> R.string.upgrade_settings
                failed -> R.string.retry_ip
                verifying -> R.string.upgrade_busy
                ready -> R.string.upgrade_install
                loading -> R.string.upgrade_cancel
                else -> R.string.upgrade_fetch
            }
            val icon = when {
                verifying -> null
                permission -> R.drawable.ic_arrow_up_right
                failed -> R.drawable.ic_refresh
                ready -> R.drawable.ic_tick_02
                loading -> R.drawable.ic_cancel_01
                else -> R.drawable.ic_arrow_down_line
            }
            ActionButton(Modifier.weight(1.55f), action, icon, true, !verifying, primary)
        }
    }
}

@Composable
private fun UpdateSurface(title: String, tone: Color, secondary: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    if (glassComponents) {
        LiteDialog(title, secondary) {
            Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, content = content)
        }
        return
    }
    Dialog(onDismissRequest = secondary, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        val scroll = rememberScrollState()
        Column(Modifier.padding(horizontal = 22.dp, vertical = 12.dp).widthIn(max = 380.dp).fillMaxWidth()
            .semantics { paneTitle = title }.clip(RoundedCornerShape(30.dp))
            .background(palette.surface).background(Brush.verticalGradient(listOf(tone.copy(.075f), Color.Transparent),
                endY = with(androidx.compose.ui.platform.LocalDensity.current) { 160.dp.toPx() }))
            .verticalScroll(scroll).padding(20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            content()
        }
    }
}

@Composable
private fun ActionButton(modifier: Modifier, label: Int, icon: Int?, filled: Boolean, enabled: Boolean, click: () -> Unit) {
    if (glassComponents) {
        LiteAction(click, modifier, enabled, if (filled) Tone.Primary else Tone.Plain, icon) {
            Text(tr(label), textAlign = TextAlign.Center)
        }
        return
    }
    val bg = if (filled) palette.primary else palette.primaryContainer
    val ink = if (filled) palette.onPrimary else palette.accentText(bg)
    Row(modifier.fillMaxHeight().heightIn(min = 48.dp).clip(RoundedCornerShape(16.dp)).background(bg)
        .clickable(enabled = enabled, role = Role.Button, onClick = click).padding(horizontal = 9.dp, vertical = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(7.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically) {
        if (icon != null) Glyph(icon, size = 18.dp, enabled = enabled, onFill = if (filled) bg else null)
        Text(tr(label), color = ink, fontWeight = if (filled) FontWeight.SemiBold else FontWeight.Medium,
            fontSize = if (filled) 15.sp else 14.sp, lineHeight = 20.sp, textAlign = TextAlign.Center)
    }
}

@Composable
private fun StatusText(text: String, ink: Color = palette.onSurfaceVariant) {
    Text(text, Modifier.padding(top = 16.dp), color = ink, fontSize = 13.sp,
        lineHeight = 19.sp, textAlign = TextAlign.Center)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun VersionLine(update: ClientUpdate, tone: Color) {
    val muted = palette.onSurfaceVariant
    FlowRow(Modifier.fillMaxWidth().padding(top = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
        Text("v" + BuildConfig.VERSION_NAME.removePrefix("v") + "  →", fontSize = 13.sp, color = muted)
        Text("v" + update.version.removePrefix("v"), color = tone, fontSize = 13.sp, fontWeight = FontWeight.Bold)
        if (update.size > 0) Text("·  " + bytesLabel(update.size), color = muted, fontSize = 13.sp)
    }
}

@Composable
private fun ReleaseNotes(client: ServiceClient, version: String, tone: Color, readable: Boolean) {
    if (version.isBlank()) return
    var lines by remember(client.generation, version) { mutableStateOf<List<String>?>(null) }
    var truncated by remember(client.generation, version) { mutableStateOf(false) }
    LaunchedEffect(client.generation, version, readable) {
        if (readable && lines == null) client.updateRequest("notes", "version" to version)?.let {
            lines = updateHighlights(it.text("notes"))
            truncated = it.optBoolean("truncated")
        }
    }
    val items = lines?.takeIf { it.isNotEmpty() } ?: return
    val scroll = rememberScrollState()
    Column(Modifier.padding(top = 18.dp).fillMaxWidth()
        .background(tone.copy(.055f), RoundedCornerShape(18.dp)).padding(15.dp)) {
        Text(tr(R.string.upgrade_notes), color = palette.onSurface, fontSize = 14.sp,
            lineHeight = 20.sp, fontWeight = FontWeight.SemiBold)
        Column(Modifier.padding(top = 7.dp).fillMaxWidth().heightIn(max = 180.dp)
            .scrollBar(scroll).verticalScroll(scroll).padding(end = 5.dp),
            verticalArrangement = Arrangement.spacedBy(7.dp)) {
            items.forEach { line ->
                Row {
                    Box(Modifier.padding(top = 8.dp, end = 9.dp).size(4.dp).background(tone.copy(.65f), CircleShape))
                    Text(line, color = palette.onSurfaceVariant, fontSize = 13.sp, lineHeight = 20.sp)
                }
            }
            if (truncated) Caption(tr(R.string.upgrade_more))
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun TransferDetails(update: ClientUpdate, tone: Color) {
    val progress = update.progress
    val muted = palette.onSurfaceVariant
    Row(Modifier.fillMaxWidth().padding(top = 18.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(tr(R.string.upgrade_fetching), Modifier.weight(1f), color = muted, fontSize = 13.sp)
        if (progress != null) Text("${(progress * 100).toInt()}%", color = palette.accentText(palette.surface),
            fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
    }
    val track = Modifier.fillMaxWidth().padding(vertical = 7.dp).height(6.dp).clip(CircleShape)
    if (progress == null) LinearProgressIndicator(track, color = tone, trackColor = tone.copy(.11f))
    else {
        val fraction by animateFloatAsState(progress, label = "update-progress")
        Box(track.semantics { progressBarRangeInfo = ProgressBarRangeInfo(progress, 0f..1f) }
            .background(tone.copy(.11f))) {
            Box(Modifier.fillMaxWidth(fraction.coerceIn(0f, 1f)).fillMaxHeight().background(tone, CircleShape))
        }
    }
    val total = if (update.size > 0) " / " + bytesLabel(update.size) else ""
    FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(bytesLabel(update.received.coerceAtLeast(0)) + total, color = muted, fontSize = 11.sp, lineHeight = 16.sp)
        if (update.speed > 0 && (update.size <= 0 || update.received < update.size)) {
            val eta = update.remainingSeconds?.let {
                if (it < 60) tr(R.string.upgrade_seconds, it) else tr(R.string.upgrade_minutes, (it - 1) / 60 + 1)
            }
            Text(bytesLabel(update.speed) + "/s" + (eta?.let { " · $it" } ?: ""),
                color = muted, fontSize = 11.sp, lineHeight = 16.sp)
        }
    }
    if (update.retries > 0) Caption(tr(R.string.upgrade_retries, update.retries))
}
