package app.clashlite.pages

import org.junit.Assert.*
import org.junit.Test

class DocumentDraftTest {
    @Test fun onlyModifiedPagesReplayOnTheSameSource() {
        val draft = DocumentDraft()
        assertTrue(draft.attach("a"))
        draft.set(4, "尾部")
        draft.set(0, "开头")
        draft.set(1, "改动")
        draft.set(1, null)
        assertEquals(mapOf(4 to "尾部", 0 to "开头"), draft.replay("a"))
        assertTrue(draft.dirty)
        assertFalse(draft.attach("b"))
        assertNull(draft.replay("b"))
        assertEquals("开头", draft.replay("a")?.get(0))
        draft.clear()
        assertTrue(draft.attach("b"))
        assertFalse(draft.dirty)
    }

    @Test fun aCleanDocumentCanReloadWithoutConfirmation() {
        val draft = DocumentDraft()
        assertTrue(draft.attach("a"))
        assertTrue(draft.attach("b"))
        assertEquals(emptyMap<Int, String>(), draft.replay("b"))
        val request = draft.replay("b")!!
        draft.set(0, "new")
        assertTrue(request.isEmpty())
        draft.set(0, null)
        assertFalse(draft.dirty)
    }

    @Test fun inputNotYetStagedAlsoRequiresTheSameFile() {
        val draft = DocumentDraft()
        assertTrue(draft.attach("initial"))
        assertFalse(draft.attach("replacement", unsent = true))
        assertTrue(draft.attach("initial", unsent = true))
        assertTrue(draft.attach("replacement"))
    }

    @Test fun draftReplayShrinksBeforeItGrowsRegardlessOfEditingOrder() {
        val draft = DocumentDraft()
        assertTrue(draft.attach("a"))
        draft.set(0, "🗺", originalBytes = 2)
        draft.set(1, "文", originalBytes = 3)
        draft.set(2, "", originalBytes = 6)
        assertEquals(listOf(2, 1, 0), draft.replay("a")!!.keys.toList())
        draft.set(2, null)
        assertEquals(listOf(1, 0), draft.replay("a")!!.keys.toList())
    }

    @Test fun byteLimitsNeverSilentlyTruncateAndDoNotSplitSurrogates() {
        val emoji = "🗺"
        assertTrue(documentFits("文" + emoji, 7))
        assertFalse(documentFits("文" + emoji, 6))
        assertFalse(documentFits(emoji.repeat(2049), 8192))
        assertTrue(documentFits(emoji.repeat(2048), 8192))
        assertFalse(documentFits("\uD801", 8192))
        assertFalse(documentFits("\uDC02", 8192))
        assertTrue(documentFits("", 1))
    }
}
