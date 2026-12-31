package app.clashlite.android

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RouteRevisionTest {
    @Test fun acceptsOnlyDraftsWithUnchangedActiveRoutes() {
        val state = Overview(id = "a", results = 12, editFloor = 10)
        assertTrue(state.acceptsRouteDraft(10))
        assertTrue(state.acceptsRouteDraft(11))
        assertTrue(state.acceptsRouteDraft(12))
        assertFalse(state.acceptsRouteDraft(9))
        assertFalse(state.acceptsRouteDraft(13))
        assertFalse(state.copy(id = "").acceptsRouteDraft(12))
        assertFalse(state.copy(editFloor = -1).acceptsRouteDraft(12))
    }

    @Test fun missingBoundaryAndActiveChangesRequireExactRevision() {
        val current = Overview(id = "a", results = 7)
        assertTrue(current.acceptsRouteDraft(7))
        assertFalse(current.acceptsRouteDraft(6))
        assertFalse(current.copy(results = 8, editFloor = 8).acceptsRouteDraft(7))
    }
}
