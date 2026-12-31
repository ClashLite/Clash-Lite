package app.clashlite.android

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ConcordProfileTest {
    @Test fun acceptsLiveStateWithOrWithoutAnExplicitFalse() {
        assertTrue(Concord.AppliedProfile.accepts(1, false, null))
        assertTrue(Concord.AppliedProfile.accepts(2L, true, false))
    }

    @Test fun rejectsFallbackOrMalformedState() {
        assertFalse(Concord.AppliedProfile.accepts(1, false, true))
        assertFalse(Concord.AppliedProfile.accepts(1, true, "false"))
        assertFalse(Concord.AppliedProfile.accepts(null, true, null))
        assertFalse(Concord.AppliedProfile.accepts(-1, true, null))
        assertFalse(Concord.AppliedProfile.accepts(1.5, true, null))
        assertFalse(Concord.AppliedProfile.accepts(1, null, null))
    }
}
