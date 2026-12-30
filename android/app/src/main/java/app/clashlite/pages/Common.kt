package app.clashlite.pages

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.foundation.shape.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.*
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.ui.*

@Composable
fun Feed(bottom: Dp, body: LazyListScope.() -> Unit) {
    LazyColumn(contentPadding = PaddingValues(top = 2.dp, bottom = bottom),
        verticalArrangement = Arrangement.spacedBy(14.dp), content = body)
}

@Composable
internal fun SectionPanel(
    icon: Int, title: String, action: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit
) {
    Panel(contentPadding = SettingInsets) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = SettingHeight).padding(vertical = 3.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            Glyph(icon, size = 18.dp, tint = palette.onSurfaceVariant)
            Text(title, Modifier.weight(1f).semantics { heading() }, fontWeight = FontWeight.SemiBold,
                fontSize = 16.sp, lineHeight = 22.sp, letterSpacing = (-0.1).sp)
            action?.invoke()
        }
        SettingDivider()
        content()
    }
}

@Composable
fun Toggle(
    label: String, checked: Boolean, subtitle: String? = null, enabled: Boolean = true,
    icon: Int? = null, onChange: (Boolean) -> Unit
) {
    val interaction = if (enabled) Modifier.optionHover() else Modifier.graphicsLayer { alpha = .55f }
    Row(Modifier.fillMaxWidth().then(interaction).toggleable(checked, enabled = enabled, role = Role.Switch, onValueChange = onChange)
        .heightIn(min = SettingHeight), verticalAlignment = Alignment.CenterVertically) {
        if (icon != null) {
            Glyph(icon, size = 17.dp, tint = if (checked) palette.onPrimaryContainer else palette.onSurfaceVariant)
            Spacer(Modifier.width(8.dp))
        }
        Column(Modifier.weight(1f).padding(end = 12.dp, top = 6.dp, bottom = 6.dp)) {
            Text(label, fontSize = 14.5.sp, fontWeight = FontWeight.Medium)
            if (!subtitle.isNullOrBlank()) Caption(subtitle)
        }
        LiteSwitch(checked)
    }
}

@Composable
fun Options(labels: List<String>, selected: Int, onCanvas: Boolean = false, choose: (Int) -> Unit) {
    if (labels.isEmpty()) return
    ScrollableSegments(
        labels = labels,
        selected = selected.coerceIn(labels.indices),
        compact = true,
        onCanvas = onCanvas,
        choose = choose
    )
}

@Composable
internal fun ResultPaging(page: ResultWindow, shown: Int, total: Int, set: (ResultWindow) -> Unit) {
    if (page.offset == 0 && total <= shown) return
    DialogFooter {
        DialogAction({ set(page.previous()) }, enabled = page.offset > 0, tone = Tone.Secondary) { Text(tr(R.string.mobile_prev_page)) }
        DialogAction({ set(page.next(shown, total)) }, enabled = shown > 0 && page.offset + shown < total, tone = Tone.Secondary) {
            Text(tr(R.string.mobile_next_page))
        }
    }
}

@Composable
fun Entry(value: String, titleId: Int, error: Boolean = false, update: (String) -> Unit) {
    val search = titleId == R.string.search_nodes || titleId == R.string.search
    val numeric = titleId == R.string.test_interval || titleId == R.string.interval
    LiteField(value, tr(titleId), error, search, keyboard = if (numeric) KeyboardType.Number else KeyboardType.Text) {
        if (it.length <= 255) update(it)
    }
}

@Composable
internal fun quantityText(@androidx.annotation.PluralsRes id: Int, count: Int): String =
    androidx.compose.ui.res.pluralStringResource(id, count, count)
