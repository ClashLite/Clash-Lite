package app.clashlite.ui

import android.os.SystemClock
import android.view.View
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.progressSemantics
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.style.TextOverflow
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
import app.clashlite.android.TaskIndicator
import app.clashlite.home.bytesLabel
import io.github.ershisiqiaomingyue.liquidglass.components.GlassNotify
import io.github.ershisiqiaomingyue.liquidglass.components.GlassNotifyHost
import io.github.ershisiqiaomingyue.liquidglass.components.GlassNotifyState
import io.github.ershisiqiaomingyue.liquidglass.components.GlassProgress
import io.github.ershisiqiaomingyue.liquidglass.core.GlassSize
import io.github.ershisiqiaomingyue.liquidglass.components.GlassToast
import io.github.ershisiqiaomingyue.liquidglass.components.GlassToastHost
import io.github.ershisiqiaomingyue.liquidglass.components.GlassToastState
import io.github.ershisiqiaomingyue.liquidglass.components.GlassToastKind
import kotlinx.coroutines.delay

// 同一条提示只计时一次。弹窗关闭后，剩余时间由重新获得焦点的窗口接续显示。
internal val LocalNotice = staticCompositionLocalOf<MutableState<Notice?>> { mutableStateOf(null) }
internal val LocalProgress = staticCompositionLocalOf { TaskIndicator() }

internal fun MutableState<Notice?>.dismissNotice(expected: Notice) {
    if (value === expected) value = null
}

// 两种风格都使用库的左右滑动和入场动画。计时由原提示和撤销票据负责，切换窗口不会续期。
@Composable
private fun SwipeMessage(id: Any, title: String, fromBottom: Boolean = false, progress: Boolean = false,
                         close: () -> Unit, body: @Composable () -> Unit) {
    val state = remember(id, fromBottom, progress) {
        if (fromBottom) GlassToastState(1).apply { show(title, durationMs = 0) }
        else GlassNotifyState().apply {
            if (progress) startProgress(title) else show(title, durationMs = 0)
        }
    }
    // 保持弹窗紧贴内容，避免透明区域挡住标题行按钮。滑动期间不能重建 Host。
    val bounds = if (progress) Modifier.width(268.dp) else Modifier.width(IntrinsicSize.Max)
    if (state.messages.isEmpty()) LaunchedEffect(state) { close() }
    when (state) {
        is GlassToastState -> GlassToastHost(state, bounds, maxWidth = 480.dp) { _, _ -> body() }
        is GlassNotifyState -> GlassNotifyHost(state, bounds, maxWidth = 480.dp) { _, _ -> body() }
    }
}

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
    if (window.until == 0L) return
    BottomMessage(ticket, Notice(message, NoticeKind.Normal), bottom, { window = window.close(ticket) }) {
        val description = stringResource(R.string.editor_undo)
        LiteTool({
            if (window.remaining(SystemClock.elapsedRealtime()) > 0 && enabled) onUndo()
        }, Modifier.semantics { contentDescription = description }, enabled = enabled, tone = Tone.Accent) {
            Text(stringResource(R.string.undo), maxLines = 1)
        }
    }
}

@Composable
internal fun BottomMessage(id: Any, notice: Notice, bottom: Dp, close: () -> Unit,
    action: (@Composable () -> Unit)? = null) {
    if (!LocalWindowInfo.current.isWindowFocused) return
    NoticePopup(bottom, fromBottom = true) {
        val label = stringResource(if (action == null) R.string.close_panel else R.string.mobile_undo_dismiss)
        SwipeMessage(id, notice.message, fromBottom = true, close = close) {
            if (glassComponents) {
                GlassToast(title = notice.message, kind = notice.kind.glassKind(), action = action,
                    dismissLabel = label, onDismiss = close)
            } else Capsule(notice, Modifier) {
                action?.invoke()
                ModalClose(label, close)
            }
        }
    }
}

@Composable
internal fun NoticeTimeout(notices: MutableState<Notice?>) {
    val current = notices.value ?: return
    LaunchedEffect(current) {
        delay(if (current.message.length > 32) 3500L else 2300L)
        notices.dismissNotice(current)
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
    return remember(progress) { derivedStateOf { progress.visible != null } }.value
}

@Composable
internal fun HeaderTask() {
    LocalProgress.current.visible?.let { ProgressCapsule(it) } ?: Spacer(Modifier.size(0.dp))
}

@Composable
internal fun NoticeOverlay(inHeader: Boolean = false) {
    val notices = LocalNotice.current
    val notice = notices.value
    val progress = LocalProgress.current.visible
    val inline = inHeader && progress != null && progress.title != R.string.task_migration
    if (notice == null && (progress == null || inline)) return
    if (!LocalWindowInfo.current.isWindowFocused) return
    NoticePopup(8.dp, fromBottom = false) {
        if (inline) Spacer(Modifier.height(46.dp))
        else if (progress != null) ProgressCapsule(progress)
        if (notice != null) SwipeMessage(notice, notice.message, close = { notices.dismissNotice(notice) }) {
            if (glassComponents) {
                GlassNotify(title = notice.message, kind = notice.kind.glassKind(),
                    modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite })
            } else Capsule(notice, Modifier)
        }
    }
}

// 提示在页面根节点绘制，只有胶囊本身接收点击。横拖时不改变系统窗口边界，避免厂商的移窗动画。
private class NoticeLayers {
    val entries = mutableStateListOf<State<@Composable () -> Unit>>()
}

private val LocalNoticeLayers = staticCompositionLocalOf<NoticeLayers?> { null }

@Composable
internal fun NoticeHost(notices: MutableState<Notice?>, progress: TaskIndicator, content: @Composable () -> Unit) {
    val layers = remember { NoticeLayers() }
    CompositionLocalProvider(LocalNoticeLayers provides layers,
        LocalNotice provides notices, LocalProgress provides progress) {
        Box(Modifier.fillMaxSize()) {
            content()
            layers.entries.forEach { entry -> key(entry) { entry.value() } }
        }
    }
}

@Composable
private fun NoticePopup(inset: Dp, fromBottom: Boolean, content: @Composable ColumnScope.() -> Unit) {
    val parent = LocalView.current.rootView
    val activityRoot = LocalActivity.current?.window?.decorView ?: parent
    val layers = LocalNoticeLayers.current
    val gap = with(LocalDensity.current) { inset.roundToPx() }
    val stack: @Composable () -> Unit = {
        Column(Modifier.widthIn(max = 512.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(6.dp), content = content)
    }
    if (layers != null && activityRoot === parent) {
        val notices = LocalNotice.current
        val progress = LocalProgress.current
        val entry = rememberUpdatedState<@Composable () -> Unit> {
            CompositionLocalProvider(LocalNotice provides notices, LocalProgress provides progress) {
                val insets = if (fromBottom) WindowInsets.safeDrawing
                    else WindowInsets.systemBars.union(WindowInsets.displayCutout)
                Layout(content = stack, modifier = Modifier.fillMaxSize()) { children, constraints ->
                    val width = constraints.maxWidth
                    val height = constraints.maxHeight
                    val safe = IntRect(insets.getLeft(this, layoutDirection), insets.getTop(this),
                        width - insets.getRight(this, layoutDirection), height - insets.getBottom(this))
                    val child = children.single().measure(Constraints(maxWidth = safe.width.coerceAtLeast(0),
                        maxHeight = safe.height.coerceAtLeast(0)))
                    val position = noticePosition(safe, IntOffset.Zero, IntSize(child.width, child.height),
                        gap, fromBottom, width / 2)
                    layout(width, height) { child.place(position.x, position.y) }
                }
            }
        }
        DisposableEffect(layers, entry) {
            layers.entries.add(entry)
            onDispose { layers.entries.remove(entry) }
        }
        return
    }

    // 对话框在独立窗口，提示需在该窗口之上。固定横向视口，不在手势中扩缩。
    val position = remember(activityRoot, parent, gap, fromBottom) {
        NoticePosition(activityRoot, parent, gap, fromBottom)
    }
    Popup(popupPositionProvider = position,
        properties = PopupProperties(focusable = false, dismissOnBackPress = false, dismissOnClickOutside = false)) {
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) { stack() }
    }
}

internal fun NoticeKind.glassKind() = when (this) {
    NoticeKind.Normal -> GlassToastKind.Info
    NoticeKind.Success -> GlassToastKind.Success
    NoticeKind.Failure -> GlassToastKind.Error
    NoticeKind.Warning -> GlassToastKind.Warning
    NoticeKind.Danger -> GlassToastKind.Danger
    NoticeKind.Confirm -> GlassToastKind.Confirm
}

internal fun TaskProgress.glassProgress() = GlassProgress(
    done = done, total = total.takeIf { fraction != null }, completed = completed,
    showCompletedPercent = false,
    detail = if (!completed && download && fraction == null && done > 0) bytesLabel(done) else null
)

@Composable
private fun ProgressCapsule(task: TaskProgress) {
    val indicator = LocalProgress.current
    val ticket = indicator.ticket
    SwipeMessage(ticket, stringResource(task.title), progress = true, close = { indicator.hide(ticket) }) {
        ProgressContent(task)
    }
}

@Composable
private fun ProgressContent(task: TaskProgress) {
    val progress = task.glassProgress()
    val title = stringResource(task.title)
    if (glassComponents) {
        GlassNotify(title = title, progress = progress)
        return
    }
    val colors = noticeColors(NoticeKind.Normal, palette.isDark)
    Surface(Modifier.widthIn(max = 320.dp), shape = CircleShape,
        color = colors.background, contentColor = colors.text,
        border = BorderStroke(1.dp, colors.badge.copy(.14f)), shadowElevation = 5.dp) {
        TransferStatus(title, progress, Modifier.padding(horizontal = 16.dp)
            .animateContentSize(tween(210), alignment = Alignment.Center)
            .heightIn(min = GlassSize.Md.height), colors.text)
    }
}

internal fun GlassProgress.valueLabel(): String? = when {
    completed && !showCompletedPercent -> null
    percent != null -> "${percent}%"
    else -> detail
}

// 普通提示和更新弹窗共用一行。数字用等宽字形，避免从 9% 变到 10% 时挤动标题。
@Composable
internal fun TransferStatus(
    title: String, progress: GlassProgress, modifier: Modifier = Modifier, ink: Color = palette.onSurface
) {
    val size = GlassSize.Md
    val tint = palette.progressInk
    val diameter = size.iconSize + 2.dp
    val range = progress.fraction?.let { Modifier.progressSemantics(it) } ?: Modifier.progressSemantics()
    Row(modifier.then(range).padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Crossfade(progress.completed, animationSpec = tween(180), label = "taskResult") { done ->
            if (done) DrawGlyph(R.drawable.ic_tick_02, null, diameter, tint)
            else LiteLoader(Modifier.size(diameter).clearAndSetSemantics { })
        }
        progress.valueLabel()?.let { value ->
            val width = with(LocalDensity.current) { size.fontSize.toDp() * 2.65f }
            Text(value, Modifier.widthIn(min = width, max = width * 2), color = tint,
                style = LocalTextStyle.current.copy(fontFeatureSettings = "tnum"), fontSize = size.fontSize,
                lineHeight = 19.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Text(title, Modifier.weight(1f, fill = false), color = ink, fontSize = size.fontSize,
            lineHeight = 19.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}
