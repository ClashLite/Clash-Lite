package app.clashlite.pages

import org.junit.Assert.*
import org.junit.Test

class ProfileEditorTest {
    @Test fun optionalTimeoutAndUnicodeNamesHaveDesktopLimits() {
        val initial = ProfileForm("🇨🇳".repeat(32), "auto")
        assertTrue(initial.valid)
        assertFalse(initial.copy(name = initial.name + "x").valid)
        assertFalse(initial.copy(name = "  ").valid)
        for (value in listOf("", " ", "5", "10", "120")) assertTrue(initial.copy(timeout = value).valid)
        for (value in listOf("0", "4", "-2", "121", "abc", "2147483648")) assertFalse(initial.copy(timeout = value).valid)
        assertTrue(ProfileForm("Local", null).valid)
        assertFalse(initial.copy(name = "QA\nName").validName)
        assertFalse(initial.copy(name = "QA\u0000Name").validName)
        assertTrue(initial.copy(name = "  " + "测".repeat(64) + "  ").validName)
    }

    @Test fun removalBelongsToOneUndoWindowEvenWhenNamesMatch() {
        val old = RemovedProfile("QA", 1001)
        val next = RemovedProfile("QA", 1002)
        assertFalse(old.matches(1002))
        assertTrue(next.matches(1002))
        assertFalse(next.matches(0))
        assertFalse(RemovedProfile("QA", 0).matches(0))
        assertFalse(RemovedProfile(" ", 1002).matches(1002))
    }

    @Test fun undoRequiresANewDeletionOnThisVisitEvenIfTheServiceKeepsTheRecord() {
        assertNull(removalForPage(null, "QA", 71))
        assertNull(removalForPage(71, "QA", 71))
        assertNull(removalForPage(0, "QA", 0))
        assertNull(removalForPage(0, "", 71))
        assertEquals(RemovedProfile("QA", 71), removalForPage(0, "QA", 71))
        assertEquals(RemovedProfile("QA", 72), removalForPage(71, "QA", 72))
        assertNull(removalForPage(null, "QA", 72))
    }

    @Test fun batchKeepsSelectionOnlyWhileItsCatalogIsCurrent() {
        val batch = BatchSelection()
        assertFalse(batch.moveTo(8))
        batch.choosing = true
        batch.toggle("1")
        batch.toggle("2")
        batch.merging = true
        assertFalse(batch.moveTo(8))
        assertTrue(batch.ids.size == 2 && batch.merging)
        assertTrue(batch.moveTo(9))
        assertFalse(batch.choosing || batch.merging)
        assertTrue(batch.ids.isEmpty())
        assertFalse(batch.moveTo(10))
    }

    @Test fun codesMustBeSquareBoundedAndContainOnlyModules() {
        fun code(n: Int) = List(n) { "#".repeat(n) }
        assertTrue(qrCells(code(21)))
        assertTrue(qrCells(code(177)))
        for (n in listOf(0, 20, 22, 178, 181)) assertFalse(qrCells(code(n)))
        assertFalse(qrCells(code(21).drop(1) + "short"))
        assertFalse(qrCells(code(21).drop(1) + "x".repeat(21)))
    }
}
