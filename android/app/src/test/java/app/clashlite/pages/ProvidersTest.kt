package app.clashlite.pages

import org.junit.Assert.assertEquals
import org.junit.Test

class ProvidersTest {
    private val key = "Proxy:same-name"
    private val update = FeedRequest(key, 51L)

    @Test fun onlyTheMatchingFinalReceiptCanReportSuccess() {
        assertEquals(FeedOutcome.Waiting, FeedRequest(key).outcome(0, "", ""))
        assertEquals(FeedOutcome.Waiting, update.outcome(51, key, ""))
        assertEquals(FeedOutcome.Success, update.outcome(51, "", ""))
        assertEquals(FeedOutcome.Failure, update.outcome(51, "", "Source failed"))
    }

    @Test fun stoppingSwitchingProfilesOrUpdatingAnotherKindDoesNotAcknowledgeAnOldRequest() {
        assertEquals(FeedOutcome.Stale, update.outcome(0, "", ""))
        assertEquals(FeedOutcome.Stale, update.outcome(50, "", ""))
        assertEquals(FeedOutcome.Stale, update.outcome(52, key, ""))
        assertEquals(FeedOutcome.Stale, update.outcome(51, "Rule:same-name", ""))
    }

    private val set = FeedRow("Rule", "sample", 0, "", true, setIndex = 3, inUse = false)
    private val removal = FeedRemoval(set, 17)

    @Test fun onlyOwnedRemoteRuleSetsAreRemovable() {
        val protected = listOf(set.copy(kind = "Proxy"), set.copy(remote = false),
            set.copy(setIndex = -1), set.copy(inUse = true))
        for (other in protected) {
            assertEquals(false, FeedRemoval(other, 17).valid(17, listOf(other)))
            assertEquals(false, removal.valid(17, listOf(other)))
        }
        assertEquals(true, removal.valid(17, listOf(set.copy(count = 21))))
    }

    @Test fun confirmationCannotMoveToAnotherSetOrAnotherRevision() {
        assertEquals(false, removal.valid(18, listOf(set)))
        assertEquals(false, removal.valid(17, emptyList()))
        assertEquals(false, removal.valid(17, listOf(set.copy(name = "Sample"))))
        assertEquals(false, removal.valid(17, listOf(set.copy(setIndex = 4))))
        assertEquals(false, FeedRemoval(set, -1).valid(-1, listOf(set)))
        assertEquals(true, removal.valid(17, listOf(set.copy(kind = "Proxy"), set)))
    }
}
