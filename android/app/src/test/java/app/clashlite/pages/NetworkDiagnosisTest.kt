package app.clashlite.pages

import app.clashlite.android.Overview
import org.junit.Assert.*
import org.junit.Test

class NetworkDiagnosisTest {
    @Test fun exportingBrowserCheckChangesOnlyTheDocumentLanguage() {
        val sample = "<!doctype html><html lang=\"zh-CN\"><p>test</p></html>"
        assertEquals(sample, localizedBrowserCheck(sample, true))
        assertEquals(sample.replace("zh-CN", "en"), localizedBrowserCheck(sample, false))
        assertThrows(IllegalArgumentException::class.java) { localizedBrowserCheck("", false) }
    }

    private val running = Overview(phase = "running", id = "42", connected = true, coreGeneration = 12L,
        group = "Primary", node = "QA1", port = 7890)

    @Test fun anOfflineOrStoppedReportStillContainsLocalChecksButNotDuringHandoffs() {
        assertNull(Overview().diagnosisPath(2, 3))
        assertNull(running.copy(authorizing = true).diagnosisPath(2, 3))
        assertNull(running.copy(phase = "starting").diagnosisPath(2, 3))
        assertNotNull(running.diagnosisPath(2, 0))
        assertNotNull(Overview(phase = "idle").diagnosisPath(2, 0))
    }

    @Test fun changingThePathInvalidatesAReportButUnrelatedStatusRefreshDoesNot() {
        val shown = running.diagnosisPath(2, 3)
        assertNotNull(shown)
        assertNotEquals(shown, running.diagnosisPath(3, 3))
        assertNotEquals(shown, running.diagnosisPath(2, 4))
        for (next in listOf(
            running.copy(coreGeneration = 13L), running.copy(id = "99"), running.copy(connected = false),
            running.copy(group = "Backup"), running.copy(node = "QA2"), running.copy(mode = "direct"),
            running.copy(phase = "idle"), running.copy(port = 7891)
        )) assertNotEquals(shown, next.diagnosisPath(2, 3))
        assertEquals(shown, running.copy(revision = 4, nodeDelay = 123, favoriteCount = 5).diagnosisPath(2, 3))
    }
}
