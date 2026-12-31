package app.clashlite.ui

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HeaderTest {
    @Test fun allowTheTitleToFitWithoutStealingAnyOfTheFiveActionTargets() {
        val tools = 5 * 48
        assertFalse(headerNeedsSecondRow(300, 60, tools))
        assertTrue(headerNeedsSecondRow(299, 60, tools))
        assertTrue(headerNeedsSecondRow(300, 85, tools))
        assertFalse(headerNeedsSecondRow(200, 230, 0))
    }
}
