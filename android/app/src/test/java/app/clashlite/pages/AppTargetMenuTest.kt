package app.clashlite.pages

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AppTargetMenuTest {
    @Test fun localMenuKeepsEveryTargetAcrossPagesAndFiltersBeforeSlicing() {
        val names = List(1_200) { "Region-${it % 7}-${it + 1}" }
        val targets = Targets(names, names.size)
        for (search in listOf("", "reGion-2", "1200", "missing")) {
            val expected = names.filter { it.contains(search, true) }
            val result = mutableListOf<String>()
            var window = ResultWindow()
            do {
                val page = requireNotNull(targets.appPage(search, window.offset))
                assertEquals(expected.size, page.count)
                result.addAll(page.rows)
                val next = window.next(page.rows.size, page.count)
                if (next == window) break
                assertEquals(window, next.previous())
                window = next
            } while (true)
            assertEquals(expected, result)
        }
    }

    @Test fun partialMenusNeverTreatTheCachedPrefixAsTheWholeSubscription() {
        val targets = Targets(List(TARGETS_PER_PAGE + 5) { "JP-$it" }, 1_200)
        assertEquals(TARGETS_PER_PAGE, targets.appPage("", 0)?.rows?.size)
        assertEquals(5, targets.appPage("", TARGETS_PER_PAGE)?.rows?.size)
        assertNull(targets.appPage("", TARGETS_PER_PAGE + 5))
        assertNull(targets.appPage("JP", 0))
        assertNull(targets.appPage("not-in-prefix", 0))
    }
}
