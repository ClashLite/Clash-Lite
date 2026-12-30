package app.clashlite.ui

import android.view.View
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.*
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import app.clashlite.android.Notice
import kotlinx.coroutines.delay

// 同一条提示只计时一次。弹窗关闭后，剩余时间由重新获得焦点的窗口接续显示。
internal val LocalNotice = staticCompositionLocalOf<State<Notice?>> { mutableStateOf(null) }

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
internal fun NoticeOverlay() {
    val notice = LocalNotice.current.value ?: return
    if (!LocalWindowInfo.current.isWindowFocused) return
    val parent = LocalView.current.rootView
    val activityRoot = LocalActivity.current?.window?.decorView ?: parent
    val gap = with(LocalDensity.current) { 8.dp.roundToPx() }
    val position = remember(activityRoot, parent, gap) { TopNotice(activityRoot, parent, gap) }
    Popup(popupPositionProvider = position,
        properties = PopupProperties(focusable = false, dismissOnBackPress = false, dismissOnClickOutside = false)) {
        key(notice) {
            Capsule(notice, Modifier.padding(horizontal = 16.dp).widthIn(max = 480.dp))
        }
    }
}
