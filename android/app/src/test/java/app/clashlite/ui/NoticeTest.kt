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
    @Test fun aLateSwipeCannotCloseANewerNoticeWithTheSameMessage() {
        val old = Notice("Demo", NoticeKind.Success)
        val new = Notice("Demo", NoticeKind.Success)
        val notices = androidx.compose.runtime.mutableStateOf<Notice?>(old)
        notices.value = new
        notices.dismissNotice(old)
        assertSame(new, notices.value)
        notices.dismissNotice(new)
        assertNull(notices.value)
    }

    private val idle = Overview(phase = "idle")
    private val live = Overview(phase = "running", connected = true)

    @Test fun undoHasOneMinutePerDeletionEvenAfterRebindOrSameName() {
        val first = UndoWindow().observe(41, 500L)
        assertEquals(60_000L, first.remaining(500L))
        assertEquals(1L, first.observe(41, 45_000L).remaining(60_499L))
        assertEquals(0L, first.remaining(60_500L))
        val second = first.observe(42, 60_000L)
        assertEquals(60_000L, second.remaining(60_000L))
        assertEquals(second, second.close(41))
        assertEquals(0L, second.close(42).observe(42, 60_001L).remaining(60_001L))
        assertEquals(first, first.observe(0, 18_000L))
    }

    @Test fun actionsFloatAboveTheDockOrTheBottomOfTheActiveSheet() {
        val safe = IntRect(0, 140, 1120, 2376)
        val popup = IntSize(1000, 144)
        assertEquals(IntOffset(60, 1968), noticePosition(safe, IntOffset.Zero, popup, 264, true))
        val sheet = IntOffset(0, 970)
        assertEquals(IntOffset(60, 2196), sheet + noticePosition(safe, sheet, popup, 36, true))
        val short = IntRect(0, 140, 1120, 290)
        assertEquals(IntOffset(60, 140), noticePosition(short, IntOffset.Zero, popup, 264, true))
    }

    @Test fun aSideCutoutAndAnOffsetDialogStillUseTheWindowCenter() {
        val safe = IntRect(180, 42, 1330, 900)
        val dialog = IntOffset(290, 180)
        val top = dialog + noticePosition(safe, dialog, IntSize(236, 42), 8, windowCenter = 690)
        assertEquals(IntOffset(572, 50), top)
        val bottom = dialog + noticePosition(safe, dialog, IntSize(1100, 48), 12, true, 690)
        assertEquals(IntOffset(180, 840), bottom)
    }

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
            assertEquals(NoticeKind.entries.size, variants.distinctBy { it.background }.size)
            assertEquals(NoticeKind.entries.size, variants.distinctBy { it.badge }.size)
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
