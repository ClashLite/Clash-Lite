package app.clashlite.ui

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
import kotlinx.coroutines.delay

// 同一条提示只计时一次。弹窗关闭后，剩余时间由重新获得焦点的窗口接续显示。
internal val LocalNotice = staticCompositionLocalOf<State<Notice?>> { mutableStateOf(null) }
internal val LocalProgress = staticCompositionLocalOf<State<TaskProgress?>> { mutableStateOf(null) }

@Composable
internal fun NoticeTimeout(notices: MutableState<Notice?>) {
    val current = notices.value ?: return
    LaunchedEffect(current) {
        delay(if (current.message.length > 32) 3500L else 2300L)
        if (notices.value === current) notices.value = null
    }
}

// Popup 的坐标相对当前窗口。对话框可能只占屏幕中间一小块，提示仍应对齐 Activity 的安全区。
internal fun noticePosition(safe: IntRect, parent: IntOffset, popup: IntSize, gap: Int) = IntOffset(
    safe.left + (safe.width - popup.width) / 2 - parent.x,
    safe.top + gap.coerceIn(0, (safe.height - popup.height).coerceAtLeast(0)) - parent.y
)

private class TopNotice(
    private val activityRoot: View, private val parent: View, private val gap: Int
) : PopupPositionProvider {
    private val xy = IntArray(2)

    override fun calculatePosition(anchorBounds: IntRect, windowSize: IntSize,
        layoutDirection: LayoutDirection, popupContentSize: IntSize): IntOffset {
        // 输入法、旋转和弹窗内容变化都可能移动父窗口，每次定位时重新读取。
        val bars = ViewCompat.getRootWindowInsets(activityRoot)?.getInsets(
            WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
        )
        activityRoot.getLocationOnScreen(xy)
        val safe = IntRect(
            xy[0] + (bars?.left ?: 0), xy[1] + (bars?.top ?: 0),
            xy[0] + activityRoot.width - (bars?.right ?: 0),
            xy[1] + activityRoot.height - (bars?.bottom ?: 0)
        )
        parent.getLocationOnScreen(xy)
        return noticePosition(safe, IntOffset(xy[0], xy[1]), popupContentSize, gap)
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
    val parent = LocalView.current.rootView
    val activityRoot = LocalActivity.current?.window?.decorView ?: parent
    val gap = with(LocalDensity.current) { 8.dp.roundToPx() }
    val position = remember(activityRoot, parent, gap) { TopNotice(activityRoot, parent, gap) }
    Popup(popupPositionProvider = position,
        properties = PopupProperties(focusable = false, dismissOnBackPress = false, dismissOnClickOutside = false)) {
        Column(Modifier.padding(horizontal = 16.dp).widthIn(max = 480.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(6.dp)) {
            if (inline) Spacer(Modifier.height(46.dp))
            else if (progress != null) ProgressCapsule(progress)
            if (notice != null) key(notice) { Capsule(notice, Modifier) }
        }
    }
}

@Composable
private fun ProgressCapsule(task: TaskProgress) {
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
