package app.clashlite.android

import org.junit.Assert.*
import org.junit.Test

class QuickControlsTest {
    @Test fun tileButtonIsSingleUseAndAnOrdinaryAppLaunchNeverConnects() {
        val pending = TileRequest()
        assertEquals(0L, pending.take(1L))
        pending.arm(10L)
        assertEquals(10L, pending.take(11L))
        assertEquals(0L, pending.take(11L))
        pending.arm(20L)
        assertEquals(0L, pending.take(10_021L))
        pending.arm(30L)
        pending.cancel()
        assertEquals(0L, pending.take(31L))
        pending.arm(1_000L)
        assertEquals(0L, pending.take(30L))
    }

    @Test fun duplicateLauncherDeliveryKeepsOnlyThePendingTileTap() {
        val request = TileRequest()
        request.arm(42)
        val pending = TileRequest.merge(0, request.take(43), true)
        assertEquals(42L, TileRequest.merge(pending, request.take(44), true))
        assertEquals(0L, TileRequest.merge(0, request.take(45), true))
        assertEquals(0L, TileRequest.merge(pending, 42, false))
        assertEquals(0L, TileRequest.merge(0, 0, true))
        assertFalse(Overview(phase = "idle", id = "qa").canStartFromTile(pending, 30_043))
    }

    @Test fun lateConsentOrAnActiveServiceNeverInvertsTheTileAction() {
        val idle = Overview(phase = "idle", id = "qa")
        assertTrue(idle.canStartFromTile(100, 101))
        assertTrue(idle.copy(phase = "running").canStartFromTile(100, 101))
        assertFalse(idle.copy(connected = true).canStartFromTile(100, 101))
        assertFalse(idle.copy(authorizing = true).canStartFromTile(100, 101))
        assertFalse(idle.copy(busy = true).canStartFromTile(100, 101))
        assertFalse(idle.copy(phase = "starting").canStartFromTile(100, 101))
        assertFalse(idle.canStartFromTile(0, 101))
        assertFalse(idle.canStartFromTile(100, 30_101))
    }

    @Test fun bootNotificationNeedsOptInConsentIdleAndNotificationAccess() {
        for (flags in 0..15) {
            assertEquals(flags == 11, NoticePolicy.mayRemind(flags and 1 != 0, flags and 2 != 0,
                flags and 4 != 0, flags and 8 != 0))
        }
        assertTrue(NoticePolicy.useChinese(0, "zh"))
        assertFalse(NoticePolicy.useChinese(0, "en"))
        assertTrue(NoticePolicy.useChinese(1, "en"))
        assertFalse(NoticePolicy.useChinese(2, "zh"))
    }
}
