package app.clashlite.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OverviewTest {
    @Test fun aRuleReloadMustNeverReplayChanges() {
        listOf("rules", "targets", "smart_target", "profile_rules", "rule_for_connection").forEach {
            assertTrue(canRepeatRuleQuery(it))
        }
        assertTrue(canRepeatRuleQuery("overlay", "match"))
        assertFalse(canRepeatRuleQuery("overlay", "apply"))
        assertFalse(canRepeatRuleQuery("overlay"))
        listOf("smart", "route", "retarget", "close_connection", "connect", "import").forEach {
            assertFalse(canRepeatRuleQuery(it, "match"))
        }
    }

    @Test fun connectingIsNotAnEmptyLibrary() {
        assertFalse(Overview().available)
        assertFalse(Overview(phase = "unknown").available)
        assertTrue(Overview(phase = "idle").available)
        assertTrue(Overview(phase = "starting", id = "1").available)
        assertTrue(Overview(phase = "running", id = "1").available)
    }

    @Test fun grantBelongsToTheRequestedProfile() {
        val ready = Overview(phase = "running", id = "1")
        assertFalse(Overview().canResumeGrant(""))
        assertFalse(ready.canResumeGrant("2"))
        assertFalse(ready.copy(connected = true).canResumeGrant("1"))
        assertFalse(ready.copy(busy = true).canResumeGrant("1"))
        assertFalse(ready.copy(authorizing = true).canResumeGrant("1"))
        assertTrue(ready.canResumeGrant("1"))
    }

    @Test fun idleSamplingSlowsDownAfterTheFirstSnapshot() {
        assertEquals(200L, Overview().sampleInterval)
        assertEquals(300L, Overview(phase = "running", testing = true).sampleInterval)
        assertEquals(1000L, Overview(phase = "idle").sampleInterval)
    }
}
