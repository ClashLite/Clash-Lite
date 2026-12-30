package app.clashlite.pages

import org.junit.Assert.*
import org.junit.Test

class DraftEditorTest {
    private fun field(kind: String, required: Boolean = true, secret: Boolean = false,
                      choices: List<String> = emptyList(), min: Long? = null, max: Long? = null) =
        DraftField("key", "Label", kind, required, secret, choices, min, max)

    @Test fun secretInputsNeverSubmitMaskTextOrImplicitEmptyValues() {
        val password = field("password", secret = true)
        assertTrue(password.valid("", true))
        assertFalse(password.valid("", false))
        assertNull(password.wire(""))
        assertNull(password.wire("  "))
        assertEquals("  abc  ", password.wire("  abc  "))
        assertNull(password.wire("••••••••"))
        assertEquals("host", field("text").wire(" host "))
    }

    @Test fun numericTypesHonorEngineBoundsAndDoNotTurnUnknownIntoZero() {
        val port = field("port", min = 1, max = 65535)
        for (input in listOf("-1", "0", "65536", " ", "1s", "12.1")) assertFalse(port.valid(input, false))
        for (input in listOf("1", "65535")) {
            assertTrue(port.valid(input, false))
            assertEquals(input.toLong(), port.wire(input))
        }
        assertNull(port.wire("NaN"))
        val size = field("number", required = false, min = 576, max = 9000)
        assertTrue(size.valid("", false))
        assertFalse(size.valid("575", false))
        assertTrue(size.valid("576", false))
    }

    @Test fun optionalFalseIsDistinctFromMissingAndSelectionUsesWireValues() {
        val flag = field("bool", required = false)
        assertEquals(false, flag.wire("false"))
        assertNull(flag.wire(""))
        assertNull(flag.wire("off"))
        assertFalse(flag.valid("on", false))
        val choice = field("select", choices = listOf("a", "b"))
        assertTrue(choice.valid("a", false))
        assertFalse(choice.valid("c", false))
        assertFalse(choice.valid("", false))
    }

    @Test fun membersKeepPunctuationAndExcludesHideUnsupportedHandLists() {
        assertEquals(listOf("US,1", "A B", "香港 03"),
            DraftSourceRule(value = "US,1\r\n A B \n\n香港 03").entries())
        assertEquals("members", DraftSourceRule().field)
        assertEquals("names", DraftSourceRule("providers").field)
        assertEquals("pattern", DraftSourceRule("regex").field)
        assertTrue("hand" in draftSourceTypes(false))
        assertFalse("hand" in draftSourceTypes(true))
        assertEquals(4, draftSourceTypes(true).size)
    }

    @Test fun emptySearchNeverBroadensAnEditToAllNodes() {
        assertEquals(setOf(BulkFilter.Selected, BulkFilter.All), BulkFilter.entries.filterNot { it.needsQuery }.toSet())
        for (edit in listOf(BulkEdit.Prefix, BulkEdit.Suffix)) assertFalse(edit.valid("keyword", ""))
        assertFalse(BulkEdit.Replace.valid("", "replacement"))
        assertTrue(BulkEdit.Replace.valid("remove", ""))
        assertEquals("node_ids", BulkFilter.Selected.wire)
        assertEquals("rename_literal", BulkEdit.Replace.wire)
    }
}
