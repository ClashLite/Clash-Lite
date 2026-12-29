package app.clashlite.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FloatingPickerTest {
    @Test fun pullRequiresDownwardTravelOrAFling() {
        assertFalse(dismissByPull(0f, -1800f))
        assertFalse(dismissByPull(4f, 1500f))
        assertFalse(dismissByPull(18f, 200f))
        assertTrue(dismissByPull(32f, 0f))
        assertTrue(dismissByPull(12f, 700f))
    }

    @Test fun staggeredGridMeasuresEachLaneSeparately() {
        val grid = StaggeredWindow(10, 2, false, 0, 200)
        grid.include(0, -40, 120)
        grid.include(1, -40, 80)
        grid.include(2, 40, 80)
        grid.include(3, 80, 160)
        grid.include(4, 120, 80)
        val range = requireNotNull(grid.range())
        assertEquals(1f / 3 + .5f, range.start, .0001f)
        assertEquals(4.75f, range.end, .0001f)
        assertEquals(10, range.count)
    }

    @Test fun tallCardMayOutliveSeveralCardsInTheOtherLane() {
        val grid = StaggeredWindow(20, 2, false, 0, 100)
        grid.include(0, -120, 240)
        grid.include(3, 0, 50)
        grid.include(4, 50, 50)
        val range = requireNotNull(grid.range())
        assertEquals(2.5f, range.start, .0001f)
        // 短列完整显示两张，长列在 240 像素中仅露出 100 像素。
        assertEquals(2f + 100f / 240, range.end - range.start, .0001f)
        assertEquals(20, range.count)
    }

    @Test fun fullWidthLoadMoreCountsOncePerLane() {
        assertEquals(null, StaggeredWindow(0, 2, false, 0, 100).range())
        for (columns in 1..2) {
            val grid = StaggeredWindow(6, columns, true, 0, 100)
            grid.include(4, 0, 80)
            grid.include(5, 80, 40)
            assertEquals(VisibleRows(4f, 5f + .5f * columns, 5 + columns), grid.range())
        }
    }

    @Test fun scrollProgressTracksPartialRowsAndPinsBothEnds() {
        val middle = VisibleRows(3.5f, 6.5f, 10)
        assertEquals(.5f, middle.progress(back = true, forward = true), .0001f)
        assertEquals(0f, middle.progress(back = false, forward = true), 0f)
        assertEquals(1f, middle.progress(back = true, forward = false), 0f)
        assertEquals(60f, middle.thumbHeight(200f, 22f), .0001f)
        val longList = VisibleRows(1f, 5f, 1200)
        assertEquals(22f, longList.thumbHeight(200f, 22f), 0f)
        assertEquals(12f, longList.thumbHeight(12f, 22f), 0f)
    }
}
