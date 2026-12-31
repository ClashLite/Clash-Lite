package app.clashlite.pages

import org.junit.Assert.*
import org.junit.Test

class ResultWindowTest {
    @Test fun variablePagesNeverLoseOrRepeatResults() {
        var page = ResultWindow()
        val offsets = mutableListOf<Int>()
        while (true) {
            offsets.add(page.offset)
            val returned = minOf(if (offsets.size % 3 == 0) 15 else 48, 1200 - page.offset)
            val next = page.next(returned, 1200)
            if (next == page) {
                assertEquals(1200, page.offset + returned)
                break
            }
            assertEquals(page.offset + returned, next.offset)
            page = next
        }
        for (expected in offsets.reversed()) {
            assertEquals(expected, page.offset)
            page = page.previous()
        }
        assertEquals(ResultWindow(), page)
        assertEquals(page, page.next(0, 1200))
    }
}
