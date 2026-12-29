package app.clashlite.pages

import app.clashlite.R
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TestPageTest {
    private fun members(vararg names: String, total: Int = names.size, group: String = "group"): Members {
        val rows = names.map { Server(it, "test", 17, false, "", false) }
        return Members(emptyList(), group, "", "", true, rows, total, rows.isEmpty())
    }

    @Test fun endpointMarksFollowIdsAcrossReorderingAndUnknownTargets() {
        assertEquals(R.drawable.mark_microsoft to false, probeMark("microsoft"))
        assertEquals(R.drawable.mark_google to false, probeMark("google"))
        assertEquals(R.drawable.mark_apple to true, probeMark("apple"))
        assertEquals(R.drawable.mark_cloudflare to false, probeMark("cloudflare"))
        assertNull(probeMark("unknown"))
    }

    @Test fun visibleTestNodeNeedsNoSecondRequest() = runBlocking {
        val page = members("QA-10", "QA-1")
        assertEquals("QA-1", findProbeNode(page, "QA-1") { error("already loaded") }?.name)
        assertNull(findProbeNode(page, "QA") { error("no more members") })
    }

    @Test fun singleProbeResolvesExactMatchBeyondFirstPage() = runBlocking {
        val offsets = mutableListOf<Int>()
        val first = members("QA-2", total = 120)
        val match = findProbeNode(first, "QA-1") { offset ->
            offsets += offset
            if (offset == 0) members("QA-10", "QA-11", total = 3) else members("QA-1", total = 3)
        }
        assertEquals(listOf(0, 2), offsets)
        assertEquals("QA-1", match?.name)
    }

    @Test fun missingNodeOrFallbackGroupCannotStandInForSelectedNode() = runBlocking {
        val first = members("QA-2", total = 120)
        assertNull(findProbeNode(first, "QA-1") { members("QA-1", group = "other") })
        assertNull(findProbeNode(first, "QA-1") { members("QA-10", "QA-11") })
        assertNull(findProbeNode(first, "QA-1") { members(total = 120) })
        assertNull(findProbeNode(first, "QA-1") { null })
    }
}
