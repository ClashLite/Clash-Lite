package app.clashlite.android

import org.junit.Assert.*
import org.junit.Test

class GeoStatusTest {
    @Test fun bundledAndUpdatingNeverOfferReset() {
        val defaults = GeoStatus()
        assertTrue(defaults.bundled)
        assertFalse(defaults.canReset)
        assertFalse(defaults.hasSource)
        val installed = GeoStatus(updated = 500, customSite = true)
        assertTrue(installed.canReset && installed.hasSource)
        assertFalse(installed.copy(busy = true).canReset)
        val reset = installed.copy(updated = 0)
        assertTrue(reset.bundled && reset.hasSource)
        assertFalse(reset.canReset)
        assertTrue(defaults.copy(customMmdb = true).hasSource)
    }
}
