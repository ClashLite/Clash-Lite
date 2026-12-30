package app.clashlite.pages

import app.clashlite.android.Overview
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ConnectionSessionTest {
    private val current = Overview(phase = "running", id = "42", profile = "same", coreGeneration = 9)
    private val shown = current.connectionSession(3)

    @Test fun currentPagesSurviveMetadataChangesButNotARebindOrNewCore() {
        assertTrue(shown.owns("42", 9))
        assertEquals(shown, current.copy(profile = "renamed", results = 18).connectionSession(3))
        assertNotEquals(shown, current.connectionSession(4))
        assertNotEquals(shown, current.copy(coreGeneration = 10).connectionSession(3))
        assertNotEquals(shown, current.copy(id = "43").connectionSession(3))
        assertNotEquals(shown, current.copy(phase = "idle").connectionSession(3))
    }

    @Test fun onlyMemberPickingAndNodeEditsNeedTheRefreshedGroupSnapshot() {
        assertTrue(needsGroupSnapshot("candidates", null))
        assertTrue(needsGroupSnapshot("apply", "group"))
        assertTrue(needsGroupSnapshot("apply", "chain"))
        assertFalse(needsGroupSnapshot("read", null))
        assertFalse(needsGroupSnapshot("apply", "delete"))
        assertFalse(needsGroupSnapshot("apply", "rule"))
        assertFalse(needsGroupSnapshot("match", null))
        assertTrue(current.copy(groupsReady = true, revision = 25).sameGroupSource(current))
        assertFalse(current.copy(coreGeneration = 10).sameGroupSource(current))
        assertFalse(current.copy(id = "43").sameGroupSource(current))
        assertFalse(current.copy(results = 4).sameGroupSource(current))
        assertFalse(current.copy(phase = "idle").sameGroupSource(current))
    }

    @Test fun choosingAFlowMetricStartsWithLargestThenTogglesAndCanBeReset() {
        for (index in 1..4) {
            val first = FlowOrder().choose(index)
            assertEquals(FlowOrder(index, true), first)
            assertEquals(FlowOrder(index, false), first.choose(index))
            assertEquals(first, first.choose(index).choose(index))
            assertEquals(FlowOrder(), first.choose(0))
        }
        assertEquals("—", flowSpeed(null))
        assertNotEquals(flowSpeed(null), flowSpeed(0))
        assertTrue(flowSpeed(128L).endsWith("/s"))
    }

    @Test fun mismatchedOrIncompletePagesCannotSupplyConnectionActions() {
        assertFalse(shown.owns("43", 9))
        assertFalse(shown.owns("42", 10))
        assertFalse(shown.owns("42", 0))
        assertFalse(current.copy(phase = "starting").connectionSession(3).owns("42", 0))
        assertFalse(current.copy(id = "").connectionSession(3).owns("", 9))
    }
}
