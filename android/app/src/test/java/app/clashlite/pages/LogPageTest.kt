package app.clashlite.pages

import org.junit.Assert.assertEquals
import org.junit.Test

class LogPageTest {
    @Test fun reportNamesDistinguishSourceAndFilteredExports() {
        val filters = LogQuery(false, 8, "not a filename", ascending = true, collapse = true)
        assertEquals("ClashLite-app.txt", ReportFilter(filters, 4L, source = true).fileName)
        assertEquals("ClashLite-core.txt", ReportFilter(filters.copy(core = true), 4L, source = true).fileName)
        assertEquals("ClashLite-filtered.txt", ReportFilter(filters, 4L).fileName)
    }

    @Test fun singleApplicationLevelAndAllRemainIndependentOfCore() {
        assertEquals(4, selectLogLevel(LogAll, 4, false))
        assertEquals(8, selectLogLevel(4, 8, false))
        assertEquals(LogAll, selectLogLevel(8, 0, false))
    }

    @Test fun coreDefaultsToInfoAndAboveAndAllowsCombiningLevels() {
        assertEquals(14, LogDefaultCore)
        assertEquals(12, selectLogLevel(LogDefaultCore, 2, true))
        assertEquals(13, selectLogLevel(12, 1, true))
        assertEquals(LogAll, selectLogLevel(13, 0, true))
        assertEquals(0, selectLogLevel(8, 8, true))
    }
}
