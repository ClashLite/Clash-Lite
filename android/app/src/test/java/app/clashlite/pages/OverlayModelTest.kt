package app.clashlite.pages

import org.junit.Assert.*
import org.junit.Test

class OverlayModelTest {
    @Test fun narrowProxyRowsKeepRoomForNamesInsteadOfReservingASeparateCountPill() {
        assertFalse(compactProxyRow(314f, 1f))
        assertTrue(compactProxyRow(260f, 1.3f))
        assertTrue(compactProxyRow(314f, 1.25f))
        assertFalse(compactProxyRow(400f, 1.3f))
    }

    @Test fun proxyEditorWaitsForEnoughMembersAndDropsTheOriginalIdentityOnCopy() {
        val blank = OverlayDraft(12L, name = "group")
        assertFalse(blank.canSubmit(OverlaySection.Group))
        assertFalse(blank.canSubmit(OverlaySection.Chain))
        assertTrue(blank.canSubmit(OverlaySection.Rule))
        val first = blank.toggle("entry")
        assertTrue(first.canSubmit(OverlaySection.Group))
        assertFalse(first.canSubmit(OverlaySection.Chain))
        val pair = first.toggle("exit").copy(index = 3, original = "group", impact = RemovalImpact(1, 2, 3, true))
        assertTrue(pair.canSubmit(OverlaySection.Chain))
        val copy = pair.duplicate()
        assertFalse(copy.canSubmit(OverlaySection.Chain))
        assertTrue(copy.copy(name = "new").canSubmit(OverlaySection.Chain))
        assertNull(copy.index)
        assertNull(copy.impact)
        assertEquals("", copy.original)
        assertEquals(pair.members, copy.members)
        assertEquals(3, pair.index)
    }

    @Test fun groupAndChainDeletionRequiresTheImpactOfTheSavedVersion() {
        val saved = OverlayDraft(version = 43L, index = 1)
        assertTrue(saved.canDelete(OverlaySection.Rule))
        assertFalse(saved.copy(index = null).canDelete(OverlaySection.Rule))
        for (section in listOf(OverlaySection.Group, OverlaySection.Chain)) {
            assertFalse(saved.canDelete(section))
            val impact = RemovalImpact(4, 3, 1, false)
            val draft = saved.copy(impact = impact)
            assertTrue(impact.related)
            assertTrue(draft.canDelete(section))
            assertEquals(impact, draft.toggle("A").copy(name = "edit").impact)
            assertFalse(saved.copy(impact = impact.copy(rules = -1)).canDelete(section))
            assertFalse(saved.copy(impact = impact.copy(blocked = true)).canDelete(section))
            val independent = RemovalImpact(0, 0, 0, false)
            assertFalse(independent.related)
            assertTrue(saved.copy(impact = independent).canDelete(section))
        }
    }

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
