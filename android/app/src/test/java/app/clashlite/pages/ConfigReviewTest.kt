package app.clashlite.pages

import org.junit.Assert.*
import org.junit.Test

class ConfigReviewTest {
    private val good = ReviewResult(true, false, "passed", 0, 0, 0, 2)

    @Test fun passedRequiresAllThreeStagesAndNoUnconfirmedChange() {
        assertTrue(good.passed)
        assertTrue(good.copy(warnings = 1).passed)
        for (state in listOf(good.copy(syntax = false), good.copy(blocked = true),
            good.copy(errors = 1), good.copy(pending = 1))) assertFalse(state.passed)
        for (s in listOf("skipped", "unavailable", "failed", "")) assertFalse(good.copy(kernel = s).passed)
    }

    @Test fun confirmationCannotClearAnError() {
        val change = good.copy(pending = 1)
        assertTrue(change.canReview)
        assertFalse(change.copy(syntax = false).canReview)
        assertFalse(change.copy(blocked = true).canReview)
        assertFalse(change.copy(errors = 1).canReview)
        assertFalse(good.canReview)
        assertTrue(change.summary.contains("pending=1"))
    }
}
