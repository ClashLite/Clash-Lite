package app.clashlite.pages

import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class MemberPagerTest {
    private fun block(
        at: Int, total: Int, revision: Long = 1, group: String = "QA", chunk: Int = 48
    ): Members {
        val rows = (at until minOf(at + chunk, total)).map { i ->
            Server("$group/$revision/$i", "HTTP", i, i == 70, "JP", false)
        }
        return Members(if (at == 0) listOf(Group(group, "Selector")) else emptyList(), group, "70",
            "70", true, rows, total, total == 0,
            countries = if (at == 0) listOf("JP") else emptyList(), revision = revision,
            countryCounts = if (at == 0) mapOf("JP" to total) else emptyMap())
    }

    @Test fun eachAdditionalPageCostsOneRequestAndPreservesTheFirstMetadata() = runBlocking {
        for (total in listOf(0, 1, 47, 48, 49, 120, 1200)) {
            val pager = MemberPager()
            val offsets = mutableListOf<Int>()
            val pages = maxOf(1, (total + 47) / 48)
            for (n in 1..pages + 1) {
                val value = checkNotNull(pager.read(n) { offsets += it; block(it, total) })
                assertEquals(minOf(total, 48 * n), value.rows.size)
                assertEquals((0 until value.rows.size).map { "QA/1/$it" }, value.rows.map(Server::name))
                assertEquals(listOf("JP"), value.countries)
                assertEquals(mapOf("JP" to total), value.countryCounts)
                assertEquals("QA", value.groups.single().name)
            }
            assertEquals((0 until pages).map { 48 * it }, offsets)
        }
    }

    @Test fun appendingPagesDoesNotRevisitOldRowsOrMutateAPublishedWindow() = runBlocking {
        val pager = MemberPager()
        var accesses = 0
        suspend fun fetch(at: Int): Members {
            val page = block(at, 1200, chunk = 1 + (at * 7 + 11) % 48)
            return page.copy(rows = object : AbstractList<Server>() {
                override val size = page.rows.size
                override fun get(index: Int): Server {
                    accesses++
                    return page.rows[index]
                }
            })
        }
        val early = requireNotNull(pager.read(2, ::fetch))
        val firstSize = early.rows.size
        val all = requireNotNull(pager.read(1200, ::fetch))
        assertEquals(0, accesses)
        assertEquals(firstSize, early.rows.size)
        assertEquals(1200, all.rows.size)
        for (index in all.rows.indices.reversed()) assertEquals(index, all.rows[index].ms)
        assertSame(early.rows.last(), all.rows[firstSize - 1])
        assertThrows(IndexOutOfBoundsException::class.java) { early.rows[firstSize] }
        assertThrows(IndexOutOfBoundsException::class.java) { all.rows[-1] }
        Unit
    }

    @Test fun regionOptionsLabelCountsWithoutChangingTheFilterKey() {
        val locale = java.util.Locale.ENGLISH
        assertEquals("Japan · 4", regionOption("JP", 4, locale, "Other"))
        assertEquals("Other · 1", regionOption("", 1, locale, "Other"))
        assertEquals("Japan", regionOption("JP", null, locale, "Other"))
        assertEquals("Other", regionOption("", 0, locale, "Other"))
    }

    @Test fun byteBoundedPagesUseTheActualCursorAndFailureKeepsEarlierRows() = runBlocking {
        val pager = MemberPager()
        val starts = mutableListOf<Int>()
        val first = pager.read(1) { block(it, 120, chunk = 9) }
        assertNull(pager.read(2) { null })
        assertNull(pager.read(2) { block(it, 120, chunk = 0) })
        assertSame(first, pager.read(1) { error("first page is cached") })
        val view = pager.read(4) { starts += it; block(it, 120, chunk = 27) }
        assertEquals(listOf(9, 36, 63), starts)
        assertEquals(90, view?.rows?.size)
        assertEquals("QA/1/70", view?.rows?.single { it.selected }?.name)
    }

    @Test fun staleDelaySortOrGroupChangeRestartsOnceWithoutJoiningOldRows() = runBlocking {
        for ((next, group) in listOf(2L to "QA", 1L to "Other")) {
            val pager = MemberPager()
            pager.read(1) { block(it, 120) }
            val offsets = mutableListOf<Int>()
            val fresh = pager.read(2) { offsets += it; block(it, 120, next, group) }
            assertEquals(listOf(48, 0, 48), offsets)
            assertEquals((0..95).map { "$group/$next/$it" }, fresh?.rows?.map(Server::name))
        }
        var version = 0L
        assertNull(MemberPager().read(2) { block(it, 120, ++version) })
        assertEquals(4L, version)
    }

    @Test fun hundredsOfGroupLabelsKeepOrderAndDoNotCrossSnapshotRevisions() = runBlocking {
        val groups = (0 until 220).map { Group("分组 $it " + "东京".repeat(70), "Selector") }
        val result = completeLabels(groups.take(23), groups.size, 7) { 7L to groups.drop(it).take(48) }
        assertEquals(groups, result)
        assertNull(completeLabels(emptyList(), 1, 7) { 8L to groups.take(1) })
        assertNull(completeLabels(emptyList(), 1, 7) { 7L to emptyList() })
        assertNull(completeLabels(emptyList(), 1, 7) { 7L to groups.take(2) })
    }
}
