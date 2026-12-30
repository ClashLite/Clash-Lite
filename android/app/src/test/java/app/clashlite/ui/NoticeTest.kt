package app.clashlite.ui

import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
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

    @Test fun dialogSheetAndActivityShareTheSameSafeTop() {
        val safe = IntRect(0, 140, 1120, 2376)
        val popup = IntSize(920, 162)
        for (host in listOf(IntOffset.Zero, IntOffset(0, 689), IntOffset(0, 1250))) {
            assertEquals(IntOffset(100, 164), host + noticePosition(safe, host, popup, 24))
        }
        val split = IntRect(160, 50, 960, 225)
        assertEquals(IntOffset(210, 63), noticePosition(split, IntOffset.Zero, IntSize(700,162), 24))
        assertEquals(IntOffset(210, 50), noticePosition(split, IntOffset.Zero, IntSize(700,300), 24))
    }

    @Test fun noticeBadgesAreDistinctOnALegibleFloatingSurface() {
        for (dark in listOf(false, true)) {
            val variants = NoticeKind.entries.map { noticeColors(it, dark) }
            assertEquals(3, variants.distinctBy { it.background }.size)
            assertEquals(3, variants.distinctBy { it.badge }.size)
            for (colors in variants) {
                val ink = colors.text.luminance()
                val fill = colors.background.luminance()
                assertTrue(if (dark) fill < .12f else fill > .80f)
                assertTrue((maxOf(ink, fill) + .05f) / (minOf(ink, fill) + .05f) >= 4.5f)
                assertTrue(1.05f / (colors.badge.luminance() + .05f) >= 3f)
            }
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
