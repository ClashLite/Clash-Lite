package app.clashlite.pages

import app.clashlite.android.Overview
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AppScopeTest {
    private val selected = AppScope(CaptureMode.Include, setOf("test.alpha"))

    @Test fun capturedAppsRespectTheThreeSystemModes() {
        val bypass = selected.copy(mode = CaptureMode.Exclude)
        val all = selected.copy(mode = CaptureMode.All)
        assertTrue(selected.captures("test.alpha"))
        assertFalse(selected.captures("test.beta"))
        assertFalse(bypass.captures("test.alpha"))
        assertTrue(bypass.captures("test.beta"))
        assertTrue(all.captures("test.alpha") && all.captures("test.beta"))
        assertEquals(all, all.toggle("test.gamma"))
    }

    @Test fun sharedUidFollowsEitherSiblingForBothModesWithoutAddingTheSiblingToTheSavedList() {
        val pair = listOf("test.beta", "test.alpha")
        val excluded = selected.copy(mode = CaptureMode.Exclude)
        assertTrue(selected.capturesAny(pair))
        assertFalse(excluded.capturesAny(pair.reversed()))
        assertFalse(selected.captures("test.beta"))
        assertTrue(excluded.captures("test.beta"))
        assertTrue(selected.copy(mode = CaptureMode.All).capturesAny(pair))
        assertEquals(setOf("test.alpha"), selected.packages)
    }

    @Test fun onlyEmptyIncludeListIsInvalid() {
        val empty = selected.toggle("test.alpha")
        assertFalse(empty.valid)
        assertTrue(empty.copy(mode = CaptureMode.Exclude).valid)
        assertTrue(empty.copy(mode = CaptureMode.All).valid)
        assertEquals(selected, empty.toggle("test.alpha"))
    }

    @Test fun playServicesSuggestionNeverChangesVpnScope() {
        val store = "com.android.vending"
        val onlyStore = AppScope(CaptureMode.Include, setOf(store))
        assertTrue(onlyStore.suggestPlayServices)
        assertEquals(setOf(store), onlyStore.packages)
        assertFalse(onlyStore.toggle(PLAY_SERVICES).suggestPlayServices)
        assertFalse(onlyStore.copy(mode = CaptureMode.All).suggestPlayServices)
        assertFalse(onlyStore.copy(mode = CaptureMode.Exclude).suggestPlayServices)
        assertTrue(AppScope(CaptureMode.Exclude, setOf(PLAY_SERVICES)).suggestPlayServices)
        assertFalse(selected.suggestPlayServices)
    }

    @Test fun editingTheActiveModeKeepsTheSavedSelectionOnCancel() {
        val model = AppScopeState()
        model.saved = selected
        model.edit(CaptureMode.Include)
        assertEquals(selected, model.draft)
        model.draft = model.draft?.toggle("test.beta")
        model.edit(CaptureMode.Exclude)
        assertEquals(setOf("test.alpha", "test.beta"), model.current?.packages)
        assertEquals(selected, model.saved)
        model.draft = null
        assertEquals(selected, model.current)
        model.saving = true
        model.edit(CaptureMode.All)
        assertNull(model.draft)
    }

    @Test fun emptySelectionIsEditableAndValidationNeverMutatesTheSavedScope() {
        val model = AppScopeState()
        model.saved = AppScope(CaptureMode.All, emptySet())
        model.edit(CaptureMode.Include)
        assertEquals(app.clashlite.R.string.mobile_empty_allowlist, model.draft?.saveError)
        model.draft = model.draft?.toggle("test.local")
        assertNull(model.draft?.saveError)
        assertEquals(CaptureMode.All, model.saved?.mode)
        assertEquals(app.clashlite.R.string.mobile_scope_limit,
            AppScope(CaptureMode.Exclude, (0..1024).map { "test.$it" }.toSet()).saveError)
        model.draft = null
        assertEquals(model.saved, model.current)
    }

    @Test fun onlyVpnActivityLocksScopeEdits() {
        val core = Overview(phase = "running")
        assertFalse(core.scopeLocked)
        assertTrue(core.copy(connected = true).scopeLocked)
        assertTrue(core.copy(authorizing = true).scopeLocked)
        assertTrue(core.copy(phase = "starting").scopeLocked)
    }
}
