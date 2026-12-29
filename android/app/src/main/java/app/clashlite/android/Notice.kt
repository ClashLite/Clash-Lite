package app.clashlite.android

import app.clashlite.R

internal enum class NoticeKind { Normal, Success, Failure }

// Repeating the same message is a new event and must restart the display timer.
internal class Notice(val message: String, val kind: NoticeKind)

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
