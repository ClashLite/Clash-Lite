package app.clashlite.android

import androidx.compose.runtime.*
import app.clashlite.R

internal enum class NoticeKind { Normal, Success, Failure, Warning, Danger, Confirm }

// Repeating the same message is a new event and must restart the display timer.
internal class Notice(val message: String, val kind: NoticeKind)

// 滑动只收起进度显示。服务仍保留最新读数来核对任务完成、失败及下一次下载。
internal class TaskIndicator {
    var visible by mutableStateOf<TaskProgress?>(null)
        private set
    var ticket by mutableLongStateOf(0)
        private set
    var value: TaskProgress? = null
        set(next) {
            val last = field
            field = next
            val fresh = next != null && (last == null || !next.completed &&
                (last.completed || next.operation() != last.operation()))
            if (fresh) ticket++
            if (fresh || visible != null) visible = next
        }

    fun hide(expected: Long) {
        if (expected == ticket) visible = null
    }

    private fun TaskProgress.operation() = when (title) {
        R.string.task_geo_site, R.string.task_geo_ip -> R.string.task_geo
        R.string.task_refresh, R.string.task_subscription, R.string.task_smart -> R.string.task_catalog
        else -> title
    }
}

internal data class TaskProgress(val title: Int, val done: Long = 0, val total: Long = 0,
    val download: Boolean = false, val completed: Boolean = false) {
    // Unknown length, compressed streams and invalid readings stay indeterminate.
    val fraction: Float? get() = if (total > 0 && done in 0..total)
        (done.toDouble() / total).toFloat() else null
    val percent: Int? get() = fraction?.let { (100.0 * done / total).toInt() }
}

internal fun Overview.currentTask(kind: String, done: Long, total: Long): TaskProgress? = when {
    needsLegacyRetry -> null
    migrating -> TaskProgress(R.string.task_migration, done, total)
    phase == "starting" || authorizing -> TaskProgress(R.string.mobile_connecting)
    geo.busy && kind == "geo_site" -> TaskProgress(R.string.task_geo_site, done, total, true)
    geo.busy && kind == "geo_ip" -> TaskProgress(R.string.task_geo_ip, done, total, true)
    busy && kind == "smart" -> TaskProgress(R.string.task_smart, done, total, true)
    busy && kind == "profile" -> TaskProgress(R.string.task_subscription, done, total, true)
    geo.busy -> TaskProgress(R.string.task_geo)
    busy -> TaskProgress(if (automatic) R.string.task_refresh else R.string.task_catalog)
    else -> null
}

internal fun TaskProgress.finish(task: String): TaskProgress? {
    if (completed) return null
    if ((task == "geo" || task == "geo_next") && title != R.string.task_geo &&
        title != R.string.task_geo_site && title != R.string.task_geo_ip) return null
    val label = when (task) {
        "geo_next" -> R.string.task_geo_next
        "geo" -> R.string.task_geo_done
        "catalog" -> when (title) {
            R.string.task_smart -> R.string.task_smart_done
            R.string.task_subscription, R.string.task_refresh -> R.string.task_profile_done
            else -> return null
        }
        else -> return null
    }
    return TaskProgress(label, 1, 1, completed = true)
}

/** A single sample can report a failed operation and a VPN disconnect together.
 * Keep the actionable error visible instead of replacing it with a success message. */
internal fun statusNotice(
    previous: Overview, current: Overview, message: String, level: Int, text: (Int) -> String
): Notice? {
    // Matches clashlite::session::ToastLevel, also used for desktop IPC.
    val kind = when (level) {
        2 -> NoticeKind.Success
        3, 4 -> NoticeKind.Failure // Partial update failures and errors.
        else -> NoticeKind.Normal
    }
    return when {
        kind == NoticeKind.Failure && message.isNotBlank() -> Notice(message, kind)
        current.saveFailed && !previous.saveFailed ->
            Notice(text(R.string.mobile_storage), NoticeKind.Failure)
        current.error.isNotBlank() && current.error != previous.error ->
            Notice(current.error, NoticeKind.Failure)
        message.isNotBlank() -> Notice(message, kind)
        previous.available && current.available && previous.connected != current.connected ->
            Notice(text(if (current.connected) R.string.mobile_ready else R.string.mobile_stopped), NoticeKind.Success)
        else -> null
    }
}
