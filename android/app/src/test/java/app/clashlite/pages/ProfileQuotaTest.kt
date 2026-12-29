package app.clashlite.pages

import app.clashlite.home.bytesLabel
import org.junit.Assert.*
import org.junit.Test

class ProfileQuotaTest {
    private val usage = ProfileQuota(27.0, 0.0, 0.0, 0, 0f, false, "", 0, false)

    @Test fun usedOnlyAndExpiryOnlyNeedNoArtificialLimit() {
        assertTrue(usage.usageOnly)
        assertFalse(usage.metered)
        assertEquals("27 B", bytesLabel(usage.used))
        val expiry = usage.copy(used = 0.0, expiryDate = "2027-01-01", expiresAt = 1798761600)
        assertFalse(expiry.usageOnly)
        assertFalse(expiry.metered)
        assertEquals(1L, expiry.waitMillis(1798761599999))
        assertEquals(0L, expiry.waitMillis(1798761600000))
        assertEquals(0L, expiry.waitMillis(1798761600001))
    }

    @Test fun overdrawnAndLargeCountersNeverWrapToAnEmptyCard() {
        val over = usage.copy(used = ULong.MAX_VALUE.toDouble(), total = 1024.0, percent = 100, nearLimit = true)
        assertTrue(over.metered)
        assertFalse(over.usageOnly)
        assertEquals("16.00 EB", bytesLabel(over.used))
        assertEquals("0 B", bytesLabel(over.remaining))
        assertNull(usage.waitMillis(0))
        assertNull(usage.copy(expiresAt = Long.MAX_VALUE).waitMillis(0))
        assertEquals("0 B", bytesLabel(Double.NaN))
    }
}
