package app.clashlite.pages

import org.junit.Assert.*
import org.junit.Test

class SourceRuleTest {
    @Test fun effectiveTargetAndLocationKeepOriginalContext() {
        val row = SourceRule(95, 2, "sub", "DOMAIN,a.test,DIRECT", "DIRECT", "QA", "", 7, 8)
        assertEquals("QA", row.target)
        assertEquals("sub · #2", row.location)
        assertEquals("DIRECT", row.copy(assigned = "").target)
        assertEquals("#2", row.copy(scope = "").location)
        assertFalse(row.copy(original = "", assigned = "").editable)
        assertTrue(row.copy(original = "", process = "app.clashlite.qa.alpha").editable)
    }
}
