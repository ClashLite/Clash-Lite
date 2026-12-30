package app.clashlite.pages

import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class AppPagerTest {
    private fun app(n: Int) = AndroidApp("qa." + n.toString().padStart(4, '0'), "合成应用")
    private fun batch(start: Int, size: Int, total: Int, revision: Long = 1) =
        AppBatch((start until start + size).map(::app), total, revision)

    @Test fun installedPagesOnlyReadTheNextSlice() = runBlocking {
        val pager = AppPager(null)
        val offsets = mutableListOf<Int>()
        for (page in 1..25) {
            val result = pager.read(page) { at, selected ->
                assertNull(selected)
                offsets += at
                batch(at, 48, 1_200)
            }!!
            assertEquals(page * 48, result.rows.size)
            assertEquals(page < 25, result.more)
        }
        assertEquals((0 until 1_200 step 48).toList(), offsets)
        assertEquals(1_200, pager.read(26) { _, _ -> error("end") }!!.rows.size)
    }

    @Test fun aFailedBinderCallKeepsTheLastCompletePageAndItsRealOffset() = runBlocking {
        val pager = AppPager(null)
        val first = pager.read(1) { _, _ -> batch(0, 17, 33) }!!
        assertNull(pager.read(2) { _, _ -> null })
        assertEquals(first, pager.read(1) { _, _ -> error("cached") })
        val last = pager.read(2) { at, _ ->
            assertEquals(17, at)
            batch(at, 16, 33)
        }!!
        assertFalse(last.more)
        assertEquals(app(32), last.rows.last())
    }

    @Test fun filterAdvancesOverHiddenNamesWithoutDroppingUninstalledPackages() = runBlocking {
        val selected = (0..120).map { app(it).id }.reversed().toSet()
        val pager = AppPager(selected)
        val queried = mutableListOf<String>()
        suspend fun matches(offset: Int, chunk: List<String>?): AppBatch {
            assertEquals(0, offset)
            val keys = chunk!!
            assertTrue(keys.size <= 48)
            queried.addAll(keys)
            val rows = keys.filter { it >= app(48).id }.map {
                AndroidApp(it, "测试", missing = it == app(120).id)
            }
            return AppBatch(rows, rows.size, 1)
        }
        val first = pager.read(1, ::matches)!!
        assertEquals(48, first.rows.size)
        assertTrue(first.more)
        assertEquals(96, queried.size)
        val last = pager.read(2, ::matches)!!
        assertEquals(73, last.rows.size)
        assertTrue(last.rows.last().missing)
        assertEquals(selected.sorted(), queried)
        assertFalse(last.more)
        assertFalse(AppPager(emptySet()).read(1) { _, _ -> error("empty") }!!.more)
    }

    @Test fun aRefreshedCatalogCannotMixRowsWithAnOlderRevision() = runBlocking {
        val pager = AppPager(null)
        pager.read(1) { _, _ -> batch(0, 12, 24) }
        val offsets = mutableListOf<Int>()
        val next = pager.read(2) { at, _ ->
            offsets += at
            batch(at + 100, 12, 24, 2)
        }!!
        assertEquals(listOf(12, 0, 12), offsets)
        assertEquals(app(100), next.rows.first())
        assertEquals(24, next.rows.size)
        var n = 0L
        assertNull(AppPager(null).read(2) { at, _ -> batch(at, 4, 8, ++n) })
    }

    @Test fun anIncompleteOrWrongPackageBatchCannotReplaceAPage() = runBlocking {
        assertNull(AppPager(null).read(2) { _, _ -> batch(0, 1, 2) })
        assertNull(AppPager(null).read(1) { _, _ -> batch(0, 0, 1) })
        assertNull(AppPager(setOf(app(0).id)).read(1) { _, _ -> batch(1, 1, 1) })
        assertNull(AppPager(setOf(app(0).id)).read(1) { _, _ -> batch(0, 1, 2) })
    }
}
