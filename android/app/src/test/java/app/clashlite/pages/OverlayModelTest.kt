package app.clashlite.pages

import org.junit.Assert.*
import org.junit.Test

class OverlayModelTest {
    @Test fun entryGroupsAreOnlyForTheFirstHop() {
        assertEquals("members", overlayScope(OverlaySection.Group, 200))
        assertEquals("entry", overlayScope(OverlaySection.Chain, 0))
        assertEquals("hop", overlayScope(OverlaySection.Chain, 1))
        assertEquals("hop", overlayScope(OverlaySection.Chain, 7))
    }

    @Test fun draftReorderDoesNotMutateSourceOrLoseOtherSelections() {
        val draft = OverlayDraft(72L, members = listOf("入口", "B", "C"))
        val moved = draft.move(1, 2)
        assertEquals(listOf("入口", "B", "C"), draft.members)
        assertEquals(listOf("入口", "C", "B"), moved.members)
        assertSame(draft, draft.move(-1, 0))
        assertSame(draft, draft.move(2, 3))
        assertEquals(listOf("入口", "C", "D"), moved.toggle("D").toggle("B").members)
    }

    @Test fun acceptedIsNotSavedAndUnexpectedRevisionsNeverCloseTheEditor() {
        assertEquals(EditResult.Waiting, editResult(3, 3, false, true))
        assertEquals(EditResult.Waiting, editResult(3, 4, true, true))
        assertEquals(EditResult.Failed, editResult(3, 4, false, false))
        assertEquals(EditResult.Saved, editResult(3, 4, false, true))
        assertEquals(EditResult.Changed, editResult(3, 5, false, true))
        assertEquals(EditResult.Changed, editResult(3, 0, false, true))
    }

    @Test fun newGroupFromCardStartsWithOnlyItsExactName() {
        val page = OverlayPage(7, emptyList(), 0, 0, listOf("select", "url-test"), emptyList(), 8, "")
        val draft = OverlayDraft.open(page, OverlaySection.Group, seed = "🌐 Proxy")
        assertEquals("select", draft.kind)
        assertEquals(listOf("🌐 Proxy"), draft.members)
        assertNull(draft.index)
    }
}
