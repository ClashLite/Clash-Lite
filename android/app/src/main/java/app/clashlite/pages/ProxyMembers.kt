package app.clashlite.pages

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.clashlite.R
import app.clashlite.ui.*

@Composable
internal fun ProxyEditActions(
    draft: OverlayDraft, locked: Boolean, copy: () -> Unit, delete: () -> Unit
) {
    if (draft.index != null) ProxyActions(draft.original, !locked) { close ->
        LiteMenuAction(R.drawable.ic_copy, tr(R.string.overlay_copy)) { close(); copy() }
        LiteMenuDivider()
        LiteMenuAction(R.drawable.ic_delete_02, tr(R.string.remove), danger = true) { close(); delete() }
    }
}

@Composable
internal fun ProxyEditFooter(locked: Boolean, canSave: Boolean, cancel: () -> Unit, save: () -> Unit) {
    SettingDivider()
    Row(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        LiteAction(cancel, Modifier.weight(1f), enabled = !locked, tone = Tone.Secondary) { Text(tr(R.string.cancel)) }
        LiteAction(save, Modifier.weight(1f), enabled = !locked && canSave) { Text(tr(R.string.save)) }
    }
}

@Composable
internal fun ProxyMembers(
    draft: OverlayDraft, group: Boolean, limit: Int, locked: Boolean, choose: () -> Unit,
    update: (OverlayDraft) -> Unit, fields: @Composable () -> Unit
) {
    val members = draft.members
    val listState = rememberLazyListState()
    val count = members.size
    // 路径追加到尾部，长链新增一跳后滚到新增项。首次打开仍从入口开始。
    var previous by remember { mutableIntStateOf(count) }
    LaunchedEffect(count) {
        if (!group && count > previous) listState.scrollToItem(count + 1)
        previous = count
    }
    LazyColumn(Modifier.fillMaxWidth().scrollBar(listState), state = listState) {
        item(key = "fields") { fields() }
        item(key = "actions") {
            Column(Modifier.fillMaxWidth().padding(top = 12.dp, bottom = 6.dp)) {
                SettingDivider()
                Spacer(Modifier.height(6.dp))
                MemberHeader(group, count, limit, locked, choose)
            }
        }
        itemsIndexed(members, key = { i, _ -> i }) { i, name ->
            if (group && i > 0) Box(Modifier.padding(start = 40.dp)) { SettingDivider() }
            ProxyStep(name, i, count, group) {
                ProxyActions(name, !locked) { close ->
                    MoveActions(i, count, close) { destination -> update(draft.move(i, destination)) }
                    if (count > 1) LiteMenuDivider()
                    LiteMenuAction(R.drawable.ic_delete_02, tr(R.string.overlay_remove_member), danger = true) {
                        close()
                        update(draft.copy(members = members.toMutableList().apply { removeAt(i) }))
                    }
                }
            }
        }
    }
}

@Composable
private fun MemberHeader(group: Boolean, count: Int, limit: Int, locked: Boolean, choose: () -> Unit) {
    val full = !group && count >= limit
    val action = tr(memberPickerTitle(group, count))
    val title = tr(if (group) R.string.overlay_members else R.string.overlay_path)
    val amount = when {
        group -> count.toString()
        full -> quantityText(R.plurals.overlay_over_limit, limit)
        else -> "$count / $limit"
    }
    val measurer = rememberTextMeasurer()
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        fun pixels(label: String, size: Float) = measurer.measure(
            label, TextStyle(fontSize = size.sp, fontWeight = FontWeight.SemiBold),
            softWrap = false, maxLines = 1
        ).size.width
        // 标签、图标和按钮有固定内边距。用实际文字宽度决定是否折叠为加号。
        val compact = pixels(title, 14f) + pixels(amount, 11.5f) + pixels(action, 13f) +
            with(LocalDensity.current) { 86.dp.roundToPx() } > constraints.maxWidth
        Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(title, Modifier.weight(1f, fill = false), fontWeight = FontWeight.Medium,
                    fontSize = 14.sp, lineHeight = 19.sp, letterSpacing = 0.sp)
                ValueTag(amount, TagTone.Muted)
            }
            if (!full) {
                if (compact) IconTool(R.drawable.ic_plus_sign, action, enabled = !locked, onClick = choose)
                else LiteTool(choose, enabled = !locked, icon = R.drawable.ic_plus_sign) { Text(action) }
            }
        }
    }
    when {
        group && count == 0 -> Caption(tr(R.string.overlay_member_required))
        !group && count == 0 -> Caption(tr(R.string.overlay_order))
        !group && count == 1 -> Caption(tr(R.string.overlay_need_hop))
    }
    if (count == 0 || !group && count == 1) Spacer(Modifier.height(6.dp))
}

internal fun memberPickerTitle(group: Boolean, count: Int): Int = when {
    group -> R.string.overlay_add_members
    count == 0 -> R.string.overlay_entry
    else -> R.string.overlay_hop
}

@Composable
private fun ProxyStep(name: String, index: Int, count: Int, group: Boolean, controls: @Composable () -> Unit) {
    val line = palette.primaryContainer
    val path = if (group) Modifier else Modifier.drawBehind {
        val x = 15.dp.toPx()
        val top = if (index == 0) center.y else 0f
        val bottom = if (index == count - 1) center.y else size.height
        drawLine(line, Offset(x, top), Offset(x, bottom), 2.dp.toPx())
    }
    Row(Modifier.fillMaxWidth().then(path).heightIn(min = if (group) 52.dp else 62.dp)
        .padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Box(Modifier.size(30.dp).background(if (group) palette.surfaceContainerLow else line, CircleShape),
            contentAlignment = Alignment.Center) {
            Text((index + 1).toString(), color = if (group) palette.onSurfaceVariant else palette.onPrimaryContainer,
                fontSize = 12.sp, fontWeight = FontWeight.Medium, letterSpacing = 0.sp)
        }
        val role = if (group) "" else tr(when (index) {
            0 -> R.string.overlay_start
            count - 1 -> R.string.overlay_end
            else -> R.string.overlay_pass
        })
        NodeLabel(targetLabel(name), role, Modifier.weight(1f), maxLines = 3)
        controls()
    }
}

@Composable
internal fun ProxyCandidate(label: String, multiple: Boolean, checked: Boolean, choose: () -> Unit) {
    val shape = RoundedCornerShape(14.dp)
    val action = if (multiple) Modifier.toggleable(checked, role = Role.Checkbox) { choose() }
        else Modifier.clickable(role = Role.Button, onClick = choose)
    Row(Modifier.fillMaxWidth().clip(shape)
        .then(if (checked) Modifier.background(palette.primaryContainer) else Modifier)
        .optionHover().then(action).heightIn(min = 48.dp).padding(horizontal = 12.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        val ink = if (checked) palette.onPrimaryContainer else palette.onSurface
        Text(label, Modifier.weight(1f), fontSize = 14.sp, lineHeight = 19.sp, letterSpacing = 0.sp, color = ink,
            fontWeight = if (checked) FontWeight.SemiBold else FontWeight.Medium)
        if (multiple) {
            Box(Modifier.size(21.dp).background(if (checked) palette.primary else palette.surfaceContainerLow,
                RoundedCornerShape(7.dp)), contentAlignment = Alignment.Center) {
                if (checked) Glyph(R.drawable.ic_tick_02, size = 15.dp, tint = palette.onPrimary)
            }
        } else Glyph(R.drawable.ic_arrow_right_01, size = 16.dp, tint = palette.onSurfaceVariant)
    }
}

// 保留完整的语义说明，视觉上把三类受影响数量对齐，避免窄屏上长句换行后看错数量。
@Composable
internal fun ProxyImpact(impact: RemovalImpact) {
    if (!impact.valid) return
    if (impact.related) {
        val summary = tr(R.string.overlay_delete_count, impact.rules, impact.groups, impact.chains)
        Row(Modifier.fillMaxWidth().background(palette.surfaceContainerLow, RoundedCornerShape(16.dp))
            .clearAndSetSemantics { contentDescription = summary }.padding(vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically) {
            for ((label, count) in listOf(R.string.rules to impact.rules, R.string.editor_groups to impact.groups,
                R.string.overlay_chains to impact.chains)) {
                Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Text(count.toString(), fontSize = 18.sp, fontWeight = FontWeight.Bold,
                        color = if (count > 0) palette.onSurface else palette.onSurfaceVariant)
                    Caption(tr(label))
                }
            }
        }
    }
    if (impact.blocked) Caption(tr(R.string.overlay_used), palette.error)
    else if (impact.related) Caption(tr(R.string.overlay_delete_related))
}
