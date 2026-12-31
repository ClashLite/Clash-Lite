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

    @Test fun nodeActionsOnlyResampleUntilTheCurrentCommandIsVisible() {
        val before = Overview(phase = "idle", id = "7", revision = 4, results = 3)
        for (op in listOf("delay", "delay_node", "select", "unpin")) {
            assertTrue(before.waitingForNodeResult(op, before))
            assertFalse(before.copy(id = "8").waitingForNodeResult(op, before))
            assertFalse(before.copy(phase = "running").waitingForNodeResult(op, before))
            assertFalse(before.copy(revision = 5).waitingForNodeResult(op, before))
            assertFalse(before.copy(results = 4).waitingForNodeResult(op, before))
        }
        val active = before.copy(testing = true)
        assertFalse(active.waitingForNodeResult("delay", before))
        assertTrue(active.waitingForNodeResult("cancel_delay", active))
        assertFalse(before.waitingForNodeResult("cancel_delay", active))
        assertFalse(before.copy(saveFailed = true).waitingForNodeResult("select", before))
        assertFalse(before.waitingForNodeResult("import", before))
    }

    @Test fun idleSamplingSlowsDownAfterTheFirstSnapshot() {
        assertEquals(200L, Overview().sampleInterval)
        assertEquals(300L, Overview(phase = "running", testing = true).sampleInterval)
        assertEquals(1000L, Overview(phase = "idle").sampleInterval)
    }
}
