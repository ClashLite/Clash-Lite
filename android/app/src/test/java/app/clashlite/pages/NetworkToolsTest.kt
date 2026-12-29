package app.clashlite.pages

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class NetworkToolsTest {
    private val sample = SiteCheck(1, "Example", false, false, 204, 15, "", "")

    @Test fun failedOnlySkipsPendingUntestedSuccessAndMediaChecks() {
        val items = listOf(sample, sample.copy(index = 2, code = 451),
            sample.copy(index = 3, code = 0, ms = -1, error = "timeout"),
            sample.copy(index = 4, code = 302), sample.copy(index = 5, code = 0, ms = -1),
            sample.copy(index = 6, code = 500, busy = true),
            sample.copy(index = 9, code = 403, media = true))
        assertEquals(listOf(2, 3), items.retryIds())
        assertFalse(items[5].failed)
    }
}
