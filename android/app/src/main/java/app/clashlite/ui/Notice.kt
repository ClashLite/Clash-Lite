package app.clashlite.ui

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.*
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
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

private class TopNotice(val margin: Int) : PopupPositionProvider {
    override fun calculatePosition(anchorBounds: IntRect, windowSize: IntSize,
        layoutDirection: LayoutDirection, popupContentSize: IntSize) = IntOffset(
        (windowSize.width - popupContentSize.width) / 2,
        margin.coerceIn(0, (windowSize.height - popupContentSize.height).coerceAtLeast(0))
    )
}

@Composable
internal fun NoticeOverlay(modal: Boolean = false) {
    val notice = LocalNotice.current.value ?: return
    if (!LocalWindowInfo.current.isWindowFocused) return
    // 提示停留在安全区内的标题行，不遮挡下方的分组和输入框。
    val density = LocalDensity.current
    val margin = WindowInsets.safeDrawing.getTop(density) + with(density) {
        (if (modal) 12.dp else 8.dp).roundToPx()
    }
    Popup(popupPositionProvider = remember(margin) { TopNotice(margin) },
        properties = PopupProperties(focusable = false, dismissOnBackPress = false, dismissOnClickOutside = false)) {
        key(notice) {
            Capsule(notice, Modifier.padding(horizontal = 16.dp).widthIn(max = 480.dp))
        }
    }
}
