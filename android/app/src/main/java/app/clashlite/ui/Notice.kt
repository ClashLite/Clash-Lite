package app.clashlite.ui

import android.os.SystemClock
import android.view.View
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.*
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import app.clashlite.R
import app.clashlite.android.Notice
import app.clashlite.android.NoticeKind
import app.clashlite.android.TaskProgress
import app.clashlite.home.bytesLabel
import io.github.ershisiqiaomingyue.liquidglass.components.GlassNotify
import io.github.ershisiqiaomingyue.liquidglass.components.GlassProgress
import io.github.ershisiqiaomingyue.liquidglass.components.GlassToast
import io.github.ershisiqiaomingyue.liquidglass.components.GlassToastKind
import kotlinx.coroutines.delay

// 同一条提示只计时一次。弹窗关闭后，剩余时间由重新获得焦点的窗口接续显示。
internal val LocalNotice = staticCompositionLocalOf<State<Notice?>> { mutableStateOf(null) }
internal val LocalProgress = staticCompositionLocalOf<State<TaskProgress?>> { mutableStateOf(null) }

// 撤销只属于当前页面的一次删除。切页后销毁，不从后台快照或导航保存状态重放。
internal data class UndoWindow(val ticket: Long = 0, val until: Long = 0) {
    fun observe(next: Long, now: Long): UndoWindow =
        if (next <= 0 || ticket == next) this else UndoWindow(next, now + 60_000L)

    fun close(expected: Long) = if (expected == ticket) copy(until = 0) else this
    fun remaining(now: Long) = (until - now).coerceAtLeast(0L)
}

@Composable
internal fun UndoOverlay(ticket: Long, message: String, enabled: Boolean, bottom: Dp,
    onDismiss: () -> Unit, onUndo: () -> Unit) {
    if (ticket <= 0 || message.isBlank()) return
    var window by remember(ticket) { mutableStateOf(UndoWindow().observe(ticket, SystemClock.elapsedRealtime())) }
    val dismiss by rememberUpdatedState(onDismiss)
    LaunchedEffect(window, enabled) {
        if (window.until == 0L) {
            if (enabled) dismiss()
        } else {
            delay(window.remaining(SystemClock.elapsedRealtime()))
            window = window.close(ticket)
        }
    }
    if (window.until == 0L || !LocalWindowInfo.current.isWindowFocused) return
    NoticePopup(bottom, fromBottom = true) {
        val undo: @Composable () -> Unit = {
            val description = stringResource(R.string.editor_undo)
            LiteTool({
                if (window.remaining(SystemClock.elapsedRealtime()) > 0 && enabled) onUndo()
            }, Modifier.semantics { contentDescription = description }, enabled = enabled, tone = Tone.Accent) {
                Text(stringResource(R.string.undo), maxLines = 1)
            }
        }
        // 只复用视觉组件，撤销期限仍归页面的票据管理，弹层失焦后不能重新计时。
        if (glassComponents) {
            GlassToast(title = message, modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                action = undo, dismissLabel = stringResource(R.string.mobile_undo_dismiss),
                onDismiss = { window = window.close(ticket) })
        } else Capsule(Notice(message, NoticeKind.Normal), Modifier) {
            undo()
            IconTool(R.drawable.ic_cancel_01, stringResource(R.string.mobile_undo_dismiss),
                compact = true) { window = window.close(ticket) }
        }
    }
}

@Composable
internal fun NoticeTimeout(notices: MutableState<Notice?>) {
    val current = notices.value ?: return
    LaunchedEffect(current) {
        delay(if (current.message.length > 32) 3500L else 2300L)
        if (notices.value === current) notices.value = null
    }
}

// 页头和浮层共享水平定位。空间不足时先保护安全区和两侧的操作按钮。
internal fun centeredStart(center: Int, size: Int, left: Int, right: Int): Int =
    if (right - left < size) left + (right - left - size) / 2
    else (center - size / 2).coerceIn(left, right - size)

// 弹窗坐标相对当前窗口。普通提示贴近安全区顶部，含动作的胶囊避开键盘和悬浮导航栏。
internal fun noticePosition(safe: IntRect, parent: IntOffset, popup: IntSize, gap: Int,
    fromBottom: Boolean = false, windowCenter: Int = safe.center.x): IntOffset {
    val available = (safe.height - popup.height).coerceAtLeast(0)
    val inset = gap.coerceIn(0, available)
    return IntOffset(centeredStart(windowCenter, popup.width, safe.left, safe.right) - parent.x,
        safe.top + (if (fromBottom) available - inset else inset) - parent.y)
}

private class NoticePosition(
    private val activityRoot: View, private val parent: View, private val gap: Int, private val fromBottom: Boolean
) : PopupPositionProvider {
    private val xy = IntArray(2)

    override fun calculatePosition(anchorBounds: IntRect, windowSize: IntSize,
        layoutDirection: LayoutDirection, popupContentSize: IntSize): IntOffset {
        // 输入法、旋转和弹窗内容变化都可能移动父窗口，每次定位时重新读取。
        val bars = ViewCompat.getRootWindowInsets(activityRoot)?.getInsets(
            WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
        )
        val ime = if (fromBottom) ViewCompat.getRootWindowInsets(parent)
            ?.getInsets(WindowInsetsCompat.Type.ime())?.bottom ?: 0 else 0
        activityRoot.getLocationOnScreen(xy)
        val windowCenter = xy[0] + activityRoot.width / 2
        val safe = IntRect(
            xy[0] + (bars?.left ?: 0), xy[1] + (bars?.top ?: 0),
            xy[0] + activityRoot.width - (bars?.right ?: 0),
            xy[1] + activityRoot.height - maxOf(ime, bars?.bottom ?: 0)
        )
        parent.getLocationOnScreen(xy)
        return noticePosition(safe, IntOffset(xy[0], xy[1]), popupContentSize, gap, fromBottom, windowCenter)
    }
}

@Composable
internal fun headerTaskVisible(): Boolean {
    val progress = LocalProgress.current
    return remember(progress) { derivedStateOf { progress.value != null } }.value
}

@Composable
internal fun HeaderTask() {
    LocalProgress.current.value?.let { ProgressCapsule(it) } ?: Spacer(Modifier.size(0.dp))
}

@Composable
internal fun NoticeOverlay(inHeader: Boolean = false) {
    val notice = LocalNotice.current.value
    val progress = LocalProgress.current.value
    val inline = inHeader && progress != null && progress.title != R.string.task_migration
    if (notice == null && (progress == null || inline)) return
    if (!LocalWindowInfo.current.isWindowFocused) return
    NoticePopup(8.dp, fromBottom = false) {
        if (inline) Spacer(Modifier.height(46.dp))
        else if (progress != null) ProgressCapsule(progress)
        if (notice != null) key(notice) {
            if (glassComponents) {
                GlassNotify(title = notice.message, kind = notice.kind.glassKind(),
                    modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite })
            } else Capsule(notice, Modifier)
        }
    }
}

@Composable
private fun NoticePopup(inset: Dp, fromBottom: Boolean, content: @Composable ColumnScope.() -> Unit) {
    val parent = LocalView.current.rootView
    val activityRoot = LocalActivity.current?.window?.decorView ?: parent
    val gap = with(LocalDensity.current) { inset.roundToPx() }
    val position = remember(activityRoot, parent, gap, fromBottom) {
        NoticePosition(activityRoot, parent, gap, fromBottom)
    }
    Popup(popupPositionProvider = position,
        properties = PopupProperties(focusable = false, dismissOnBackPress = false, dismissOnClickOutside = false)) {
        Column(Modifier.padding(horizontal = 16.dp).widthIn(max = 480.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(6.dp), content = content)
    }
}

internal fun NoticeKind.glassKind() = when (this) {
    NoticeKind.Normal -> GlassToastKind.Info
    NoticeKind.Success -> GlassToastKind.Success
    NoticeKind.Failure -> GlassToastKind.Error
}

internal fun TaskProgress.glassProgress() = GlassProgress(
    done = done, total = total.takeIf { fraction != null }, completed = completed,
    detail = if (!completed && download && fraction == null && done > 0) bytesLabel(done) else null
)

@Composable
private fun ProgressCapsule(task: TaskProgress) {
    if (glassComponents) {
        GlassNotify(title = stringResource(task.title), modifier = Modifier.width(236.dp),
            progress = task.glassProgress())
        return
    }
    val colors = noticeColors(NoticeKind.Normal, palette.isDark)
    val tint = palette.progressInk
    val fraction = task.fraction
    val detail = task.percent?.let { "$it%" }
        ?: if (task.download && task.done > 0) bytesLabel(task.done) else null
    Surface(Modifier.width(236.dp), shape = RoundedCornerShape(21.dp),
        color = colors.background, contentColor = colors.text,
        border = BorderStroke(1.dp, colors.badge.copy(.14f)), shadowElevation = 5.dp) {
        Row(Modifier.padding(horizontal = 15.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(11.dp)) {
            Crossfade(task.completed, animationSpec = tween(180), label = "taskResult") { done ->
                if (done) DrawGlyph(R.drawable.ic_tick_02, null, 18.dp, tint)
                else CircularProgressIndicator(Modifier.size(18.dp), color = tint, strokeWidth = 2.dp)
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(stringResource(task.title), Modifier.weight(1f), fontSize = 13.sp,
                        lineHeight = 17.sp, fontWeight = FontWeight.Medium)
                    if (detail != null) Text(detail, fontSize = 13.sp, lineHeight = 17.sp,
                        fontWeight = FontWeight.SemiBold, maxLines = 1)
                }
                val bar = Modifier.fillMaxWidth().height(3.dp)
                val track = tint.copy(alpha = .16f)
                if (fraction != null) {
                    val fill by animateFloatAsState(fraction, tween(180), label = "taskFill")
                    LinearProgressIndicator(progress = { fill }, modifier = bar, color = tint,
                        trackColor = track, gapSize = 0.dp, drawStopIndicator = {})
                } else {
                    LinearProgressIndicator(modifier = bar, color = tint, trackColor = track)
                }
            }
        }
    }
}
