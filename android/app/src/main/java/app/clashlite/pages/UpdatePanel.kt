package app.clashlite.pages

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.clashlite.BuildConfig
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.home.bytesLabel
import app.clashlite.ui.*
import io.github.ershisiqiaomingyue.liquidglass.components.GlassProgress

/** One sheet for the offer, transfer, verification, installation and error states. */
@Composable
internal fun UpdatePanel(
    client: ServiceClient, update: ClientUpdate, permission: Boolean, installing: Boolean,
    secondary: () -> Unit, primary: () -> Unit
) {
    UpdatePanel(update, permission, installing, secondary, primary) { tone, readable ->
        ReleaseNotes(client, update.version, tone, readable)
    }
}

// 预览复用同一面板，只传本地文案与动作，不持有服务、下载器或安装器。
@Composable
internal fun UpdatePanel(
    update: ClientUpdate, permission: Boolean, installing: Boolean, secondary: () -> Unit,
    primary: () -> Unit, notes: @Composable (Color, Boolean) -> Unit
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
        update.toStable -> R.string.upgrade_switch_stable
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
    LiteDialog(title, secondary, actions = {
        val other = when {
            permission -> R.string.cancel
            ready -> R.string.upgrade_later_install
            loading || verifying -> R.string.upgrade_hide
            else -> R.string.upgrade_later
        }
        DialogAction(secondary, enabled = !installing, tone = Tone.Plain) { Text(tr(other)) }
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
        DialogAction(primary, enabled = !verifying) {
            if (icon != null) Glyph(icon, size = 16.dp, onFill = palette.primary)
            Text(tr(action))
        }
    }) {
        Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
            Box(Modifier.size(74.dp).background(tone.copy(.065f), CircleShape), contentAlignment = Alignment.Center) {
                Box(Modifier.size(56.dp).background(Brush.linearGradient(listOf(tone.copy(.12f), tone.copy(.23f))), CircleShape)
                    .border(1.dp, Color.White.copy(if (palette.isDark) .12f else .7f), CircleShape),
                    contentAlignment = Alignment.Center) { Glyph(symbol, size = 32.dp) }
            }
            if (update.version.isNotBlank()) VersionLine(update, palette.accentText(surface))
            if (!permission && !failed) notes(tone, !verifying)
            when {
                permission -> StatusText(tr(R.string.upgrade_why))
                failed -> StatusText(update.message.ifBlank { tr(R.string.upgrade_invalid) }, readableInk(palette.error, surface))
                verifying -> TransferStatus(tr(R.string.upgrade_verify), GlassProgress(), Modifier.padding(top = 12.dp))
                loading -> TransferDetails(update)
                ready -> StatusText(tr(R.string.upgrade_ready), readableInk(tone, surface))
            }
        }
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
    UpdateNoteList(items, tone, truncated)
}

@Composable
internal fun UpdateNoteList(items: List<String>, tone: Color, truncated: Boolean = false) {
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

internal fun ClientUpdate.downloadIndicator() = GlassProgress(
    done = received.coerceAtLeast(0), total = size.takeIf { progress != null }
)

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun TransferDetails(update: ClientUpdate) {
    val muted = palette.onSurfaceVariant
    TransferStatus(tr(R.string.upgrade_fetching), update.downloadIndicator(), Modifier.padding(top = 10.dp))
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
