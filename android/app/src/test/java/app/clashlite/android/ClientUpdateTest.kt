package app.clashlite.android

import org.junit.Assert.*
import org.junit.Test

class ClientUpdateTest {
    @Test fun foregroundCheckWaitsForBinderAndSurvivesRotation() {
        val entry = UpdateEntry()
        assertFalse(entry.consume(ready = false, automatic = true))
        assertTrue(entry.consume(true, true))
        assertFalse(entry.consume(true, true))
        entry.stopped(changingConfiguration = true)
        assertFalse(entry.consume(true, true))
        entry.stopped(changingConfiguration = false)
        assertTrue(entry.consume(true, true))
        entry.stopped(false)
        assertFalse(entry.consume(true, false))
        assertFalse(entry.consume(true, true))
        assertTrue(UpdateEntry().consume(true, true))
    }

    @Test fun devNeverOffersOfficialUpdates() {
        assertFalse(officialBuild)
    }

    @Test fun progressToleratesMissingLengthResumeAndOvershoot() {
        val fetching = ClientUpdate("downloading", "1.2.3", size = 8192, received = 4096)
        assertEquals(.5f, fetching.progress)
        assertNull(fetching.copy(size = 0).progress)
        assertEquals(0f, fetching.copy(received = -1).progress)
        assertEquals(1f, fetching.copy(received = Long.MAX_VALUE).progress)
        assertNull(fetching.copy(status = "verifying").progress)
        assertNull(fetching.copy(status = "ready").progress)
    }

    @Test fun detailsAndCancelApplyOnlyToTheAppropriatePhases() {
        for (name in listOf("idle", "empty", "missing", "current", "failed", "checking", "available", "downloading", "verifying", "ready")) {
            val phase = ClientUpdate(name)
            assertEquals(name in setOf("checking", "downloading", "verifying"), phase.busy)
            assertEquals(name in setOf("available", "downloading", "verifying", "ready"), phase.details)
        }
    }

    @Test fun estimatesRequireAValidTransferSampleAndRoundUp() {
        val sample = ClientUpdate("downloading", size = 1024, received = 512, speed = 100)
        assertEquals(6L, sample.remainingSeconds)
        assertEquals(1L, sample.copy(received = 1023).remainingSeconds)
        assertEquals(5L, sample.copy(received = 524).remainingSeconds)
        assertNull(sample.copy(received = 1024).remainingSeconds)
        assertNull(sample.copy(size = 0).remainingSeconds)
        assertNull(sample.copy(speed = 0).remainingSeconds)
        assertNull(sample.copy(speed = -1).remainingSeconds)
        assertNull(sample.copy(status = "ready").remainingSeconds)
        assertEquals(Long.MAX_VALUE, sample.copy(size = Long.MAX_VALUE, received = 0, speed = 1).remainingSeconds)
    }

    @Test fun releaseNotesHaveOneMarkerPerLineAndKeepLongText() {
        val end = "长".repeat(360)
        val source = "\n- 升级至 0.6.2\r\n  * **订阅兼容**\n• $end\n\n"
        assertEquals(listOf("升级至 0.6.2", "订阅兼容", end), updateHighlights(source))
        assertTrue(updateHighlights(" \n").isEmpty())
    }
}
