package app.clashlite.pages

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class FileSourcesTest {
    @Test fun removableRootAcceptsOnlyMountedSecondaryStorage() {
        for (state in listOf("mounted", "mounted_ro")) {
            assertEquals("1234-ABCD:", removableRoot(false, true, state, "1234-ABCD"))
            assertNull(removableRoot(true, true, state, "1234-ABCD"))
            assertNull(removableRoot(false, false, state, "1234-ABCD"))
            for (uuid in listOf(null, "", " ", "primary:", "A/B")) {
                assertNull(removableRoot(false, true, state, uuid))
            }
        }
        for (state in listOf("removed", "checking", "unmounted", "ejecting", "bad_removal")) {
            assertNull(removableRoot(false, true, state, "1234-ABCD"))
        }
    }

    @Test fun oneResultAcceptsDataOrClipWithoutAmbiguousSelections() {
        val a = "content://test/a"
        assertEquals(a, singleDocument(0, a, null))
        assertEquals(a, singleDocument(1, null, a))
        assertEquals(a, singleDocument(1, a, a))
        assertNull(singleDocument<String>(0, null, null))
        assertNull(singleDocument(2, a, null))
        assertNull(singleDocument(1, a, "content://test/b"))
    }
}
