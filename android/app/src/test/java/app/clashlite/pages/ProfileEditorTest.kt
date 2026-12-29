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
