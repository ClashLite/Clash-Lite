package app.clashlite.android

import org.junit.Assert.assertEquals
import org.junit.Test

class ShareKindTest {
    @Test fun sharesAndExplicitPasteCannotImportAnUnrelatedCaption() {
        for (paste in listOf(true, false)) {
            assertEquals(ShareKind.Image, shareKind(1, true, true, true, paste))
            assertEquals(ShareKind.Invalid, shareKind(1, false, false, true, paste))
            assertEquals(ShareKind.Invalid, shareKind(1, true, false, true, paste))
            assertEquals(ShareKind.Invalid, shareKind(1, true, true, true, paste, conflicting = true))
            assertEquals(ShareKind.Multiple, shareKind(2, true, true, true, paste))
            assertEquals(ShareKind.Text, shareKind(1, false, false, false, paste))
            assertEquals(ShareKind.Invalid, shareKind(1, true, false, false, paste))
        }
    }

    @Test fun noImplicitFileFromClipboard() {
        assertEquals(ShareKind.Invalid, shareKind(1, true, true, false, true))
        assertEquals(ShareKind.Document, shareKind(1, true, true, false, false))
        assertEquals(ShareKind.Image, shareKind(0, true, true, true, false))
        assertEquals(ShareKind.Text, shareKind(0, false, false, false, false))
    }
}
