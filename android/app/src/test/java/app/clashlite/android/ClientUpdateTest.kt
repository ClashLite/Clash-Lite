package app.clashlite.android

import org.junit.Assert.*
import org.junit.Test

class ClientUpdateTest {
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
}
