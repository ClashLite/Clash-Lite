package app.clashlite.pages

import org.junit.Assert.*
import org.junit.Test

class ExtensionInspectionTest {
    @Test fun readingAReportNeverConfirmsOrPublishesIt() {
        val checks = ExtensionInspection.Library.query(42, 12)
        assertEquals("precheck_page", checks.action)
        assertEquals(2, checks.args.size)
        assertEquals(42L, checks.args.toMap()["ticket"])
        assertEquals(12, checks.args.toMap()["offset"])
        val fields = ExtensionInspection.Changes(23).query(10, 7)
        assertEquals("changes", fields.action)
        assertEquals(2, fields.args.size)
        assertEquals(23L, fields.args.toMap()["job"])
        assertEquals(7, fields.args.toMap()["offset"])
    }

    @Test fun historyIsBoundToAnExactDefinitionAndRevisionIndex() {
        val action = ExtensionInspection.History("id", 3).query(99, 11)
        assertEquals("history", action.action)
        assertEquals(mapOf("id" to "id", "index" to 3), action.args.toMap())
    }
}
