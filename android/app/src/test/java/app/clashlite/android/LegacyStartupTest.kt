package app.clashlite.android

import org.junit.Assert.*
import org.junit.Test

class LegacyStartupTest {
    @Test fun aSlowImportIsNotAStartupTimeoutOrAnEmptyLibrary() {
        val reading = Overview(phase = "legacy")
        assertFalse(reading.available)
        assertFalse(reading.startupPending)
        assertFalse(reading.needsLegacyRetry)
        assertTrue(reading.migrating)
        val failure = reading.copy(legacyRetry = 1)
        assertFalse(failure.available)
        assertFalse(failure.startupPending)
        assertTrue(failure.needsLegacyRetry)
        assertFalse(failure.canResumeGrant("stale-id"))
        assertTrue(failure.sampleInterval >= 1000)
    }

    @Test fun onlyTheFailedArchiveCanBeSkipped() {
        val current = Overview(phase = "legacy", legacyRetry = 2L)
        assertFalse(current.maySkipHistory)
        val history = current.copy(legacyHistoryFailed = true)
        assertTrue(history.maySkipHistory)
        assertFalse(history.copy(phase = "idle").maySkipHistory)
        assertFalse(history.copy(legacyRetry = 0L).maySkipHistory)
    }

    @Test fun staleRetryNeverEnablesOrdinaryStartup() {
        val connecting = Overview(legacyRetry = 2L)
        assertTrue(connecting.startupPending)
        assertFalse(connecting.needsLegacyRetry)
        for (phase in listOf("idle", "starting", "running")) {
            val status = connecting.copy(phase = phase)
            assertFalse(status.startupPending)
            assertFalse(status.migrating)
            assertFalse(status.needsLegacyRetry)
            assertTrue(status.available)
        }
    }
}
