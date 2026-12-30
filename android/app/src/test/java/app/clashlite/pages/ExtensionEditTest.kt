package app.clashlite.pages

import org.junit.Assert.*
import org.junit.Test

class ExtensionEditTest {
    @Test fun typeChangesDoNotEraseEditsOrReplaceExistingSources() {
        val empty = ExtensionEdit(revision = 3)
        val script = empty.switch(ExtensionKind.Script)
        assertTrue(script.body.contains("main(config)"))
        val draft = script.copy(body = "reviewed draft")
        assertEquals(draft, draft.switch(ExtensionKind.Nodes))
        val saved = empty.copy(id = "saved")
        assertEquals(saved, saved.switch(ExtensionKind.Nodes))
    }
    @Test fun emptyDraftIsRejectedAndTextIsNotLogged() {
        val draft = ExtensionEdit(name = "item", body = "private-body", revision = 8)
        assertTrue(draft.valid)
        assertFalse(draft.copy(name = "  ").valid)
        assertFalse(draft.copy(body = "").valid)
        assertFalse(draft.toString().contains("private"))
    }
}
