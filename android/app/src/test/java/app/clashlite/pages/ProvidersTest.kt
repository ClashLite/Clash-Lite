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
}
