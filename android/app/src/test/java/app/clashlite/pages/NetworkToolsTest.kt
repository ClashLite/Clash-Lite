package app.clashlite.pages

import app.clashlite.android.Overview
import org.junit.Assert.assertTrue
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class NetworkToolsTest {
    private val sample = SiteCheck(1, "Example", false, false, 204, 15, "", "")

    @Test fun reportFromAnotherCoreOrSameLabelProfileIsHiddenUntilReloaded() {
        val state = Overview(phase = "running", coreGeneration = 5, id = "71", profile = "same",
            mode = "rule", group = "Manual", node = "Tokyo")
        fun matches(current: Overview) = current.ownsDownload("71", 5, "Manual", "rule")
        assertTrue(matches(state))
        assertTrue(matches(state.copy(node = "London", profile = "renamed", results = 88)))
        assertFalse(matches(state.copy(id = "72")))
        assertFalse(matches(state.copy(coreGeneration = 6)))
        assertFalse(matches(state.copy(mode = "global")))
        assertFalse(matches(state.copy(group = "Auto")))
        assertFalse(matches(state.copy(phase = "starting")))
        assertFalse(Overview(phase = "running").ownsDownload("", 0, "", "rule"))
    }

    @Test fun changingRouteHidesAllOldSiteResultsUntilTheNewSnapshot() {
        assertEquals(listOf("auto", "direct", "proxy"), SiteRoute.entries.map { it.wire })
        val old = sample.copy(host = "example.test", error = "timeout", code = 403, label = "failure")
        val media = old.copy(index = 8, media = true)
        assertEquals(old, old.visibleOn(true))
        assertEquals(media, media.visibleOn(false))
        val fresh = old.visibleOn(false)
        assertEquals(sample.copy(host = old.host, ms = -1, code = 0), fresh)
        assertFalse(sample.copy(busy = true).visibleOn(false).busy)
        assertTrue(listOf(fresh, media).retryIds().isEmpty())
    }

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
