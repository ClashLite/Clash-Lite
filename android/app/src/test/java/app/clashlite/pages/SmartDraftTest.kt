package app.clashlite.pages

import org.junit.Assert.*
import org.junit.Test

class SmartDraftTest {
    private val defaults = SmartPreset("mainland", "", dns = false, auto = true, apps = true, prefer = true)
    private val saved = SmartPreset("overseas", "qa-a", dns = true, auto = false, apps = false, prefer = false)

    @Test fun newDirectionTakesSharedSwitchesAndNeverPicksTheFirstTarget() {
        assertEquals(defaults, null.selectPreset("mainland", defaults, true))
        val next = null.selectPreset("overseas", defaults, false)!!
        assertEquals(defaults.copy(preset = "overseas", apps = false), next)
        assertFalse(next.canApply(SmartExit.Group))
        assertFalse(next.canApply(SmartExit.Fixed))
    }

    @Test fun changeClearsExitButKeepsEditsAndDoesNotMutateSavedRules() {
        val before = saved.copy()
        assertSame(saved, saved.selectPreset("overseas", defaults, true))
        val next = saved.selectPreset("mainland", defaults, true)
        assertEquals(saved.copy(preset = "mainland", target = ""), next)
        assertNull(next.selectPreset("", defaults, true))
        assertEquals(before, saved)
        val imported = saved.copy(apps = true)
        assertEquals(saved, imported.forDevice(false))
        assertTrue(imported.apps)
    }

    @Test fun commitsRequireAnExactMatchWhileRemovingAPresetAlwaysWorks() {
        for (exit in SmartExit.entries) {
            assertTrue(null.canApply(exit))
            assertEquals(exit == SmartExit.Group || exit == SmartExit.Fixed, saved.canApply(exit))
        }
    }
}
