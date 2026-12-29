package app.clashlite.ui

import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import app.clashlite.R
import app.clashlite.android.Notice
import app.clashlite.android.NoticeKind
import app.clashlite.android.Overview
import app.clashlite.android.statusNotice
import org.junit.Assert.*
import org.junit.Test

class NoticeTest {
    private val idle = Overview(phase = "idle")
    private val live = Overview(phase = "running", connected = true)

    @Test fun everyNoticeHasItsOwnLegibleForegroundAndBackground() {
        val expected = mapOf(
            NoticeKind.Normal to (0xff000000 to 0xffffffff),
            NoticeKind.Success to (0xffd1fae5 to 0xff065f46),
            NoticeKind.Failure to (0xffc62d40 to 0xffffffff)
        )
        for ((kind, pair) in expected) {
            val colors = noticeColors(kind)
            assertEquals(kind.name, pair.first.toInt(), colors.background.toArgb())
            assertEquals(kind.name, pair.second.toInt(), colors.text.toArgb())
            val ink = colors.text.luminance()
            val fill = colors.background.luminance()
            val ratio = (maxOf(ink, fill) + .05f) / (minOf(ink, fill) + .05f)
            assertTrue(kind.name, ratio >= 4.5f)
        }
    }

    @Test fun severityComesFromTheCoreAndNotTheMessage() {
        for (text in listOf("已更新", "Update failed", "OK")) {
            for ((level, kind) in mapOf(0 to NoticeKind.Normal, 1 to NoticeKind.Normal,
                2 to NoticeKind.Success, 3 to NoticeKind.Failure, 4 to NoticeKind.Failure,
                99 to NoticeKind.Normal)) {
                val result = statusNotice(idle, idle, text, level) { error("unexpected fallback") }
                assertEquals(text, result?.message)
                assertEquals(kind, result?.kind)
            }
        }
    }

    @Test fun failureWinsOverDisconnectAndStaleEventsDoNotRepeat() {
        val failure = idle.copy(error = "test")
        assertEquals(NoticeKind.Failure, statusNotice(live, failure, "", 1) { "" }?.kind)
        assertNull(statusNotice(failure, failure, "", 1) { "" })
        assertNull(statusNotice(Overview(), live, "", 1) { "" })
        assertEquals(R.string.mobile_ready.toString(), statusNotice(idle, live, "", 1) { it.toString() }?.message)
        assertEquals(R.string.mobile_stopped.toString(), statusNotice(live, idle, "", 1) { it.toString() }?.message)
        assertEquals(NoticeKind.Failure, statusNotice(live, idle.copy(saveFailed = true), "saved", 2) { "error" }?.kind)
        assertNotEquals(Notice("repeat", NoticeKind.Success), Notice("repeat", NoticeKind.Success))
    }
}
