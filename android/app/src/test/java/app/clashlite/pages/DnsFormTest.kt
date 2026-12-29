package app.clashlite.pages

import org.junit.Assert.*
import org.junit.Test

class DnsFormTest {
    private val automatic = DnsForm(Long.MAX_VALUE, false, "", "", "", true, "")

    @Test fun unchangedIncompleteAndStaleFormsCannotReplaceTheSavedResolvers() {
        assertFalse(automatic.canApply(automatic))
        assertFalse(automatic.copy(custom = true, primary = "  ").canApply(automatic))
        val custom = automatic.copy(custom = true, primary = "tcp://127.0.0.1:19284")
        assertTrue(custom.canApply(automatic))
        assertTrue(automatic.canApply(custom))
        assertFalse(custom.copy(revision = 2L).canApply(automatic))
        assertFalse(custom.copy(primary = "192.0.2.1", custom = false).canApply(automatic))
    }

    @Test fun policyAndFilterSurviveSwitchingBetweenFakeAndRealIp() {
        val original = automatic.copy(custom = true, primary = "192.0.2.1", fallback = "192.0.2.2",
            policy = "+.corp.test=192.0.2.3\ngeosite:cn=192.0.2.4", filter = "+.local, *.lan")
        val real = original.copy(fakeIp = false)
        assertTrue(real.canApply(original))
        val fields = real.arguments().toMap()
        assertEquals(7, fields.size)
        assertEquals(Long.MAX_VALUE, fields["revision"])
        assertEquals(original.primary, fields["nameserver"])
        assertEquals(original.fallback, fields["fallback"])
        assertEquals(original.policy, fields["policy"])
        assertEquals(false, fields["fake_ip"])
        assertEquals(original.filter, fields["fake_ip_filter"])
        assertEquals(original, real.copy(fakeIp = true))
    }
}
