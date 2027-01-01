package app.clashlite.ui

import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FloatingPickerTest {
    @Test fun selectStacksOnlyWhenTheTitleAndValueCompeteForSpace() {
        assertFalse(stackedSelect(328, 103, 119))
        assertFalse(stackedSelect(284, 165, 110))
        assertTrue(stackedSelect(284, 165, 162))
        assertFalse(stackedSelect(284, 90, 211))
    }

    @Test fun sheetsLeaveContextOnTallScreensAndSpaceForTheHeaderInLandscape() {
        assertEquals(512f, sheetHeightLimit(800.dp, true).value, .01f)
        assertEquals(550f, sheetHeightLimit(1340.dp, true).value, .01f)
        assertEquals(380f, sheetHeightLimit(500.dp, true).value, .01f)
        assertEquals(302.4f, sheetHeightLimit(360.dp, true).value, .01f)
        assertEquals(672f, sheetHeightLimit(800.dp, false).value, .01f)
    }

    @Test fun scrollBarWaitsForOverflowAndFollowsTheBody() {
        assertEquals(null, scrollWindow(0, 0, 500))
        assertEquals(null, scrollWindow(0, 200, Int.MAX_VALUE))
        assertEquals(null, scrollWindow(0, 200, 0))
        assertEquals(VisibleRows(0f, 200f, 500), scrollWindow(0, 200, 300))
        val middle = requireNotNull(scrollWindow(150, 200, 300))
        assertEquals(.5f, middle.progress(true, true), .001f)
        assertEquals(80f, middle.thumbHeight(200f, 22f), .001f)
        assertEquals(VisibleRows(300f, 500f, 500), scrollWindow(310, 200, 300))
    }

    @Test fun nodeDrawerFollowsTheFullDragAndCannotMoveBeyondItsBounds() {
        assertEquals(156f, pickerOffset(0f, 156f, 640), .001f)
        assertEquals(124f, pickerOffset(156f, -32f, 640), .001f)
        assertEquals(0f, pickerOffset(60f, -80f, 640), .001f)
        assertEquals(640f, pickerOffset(540f, 240f, 640), .001f)
        assertEquals(220f, pickerOffset(600f, 0f, 220), .001f)
    }

    @Test fun pullRequiresDownwardTravelOrAFling() {
        assertFalse(dismissByPull(0f, -1800f, 400f))
        assertFalse(dismissByPull(4f, 1500f, 400f))
        assertFalse(dismissByPull(48f, 200f, 400f))
        assertTrue(dismissByPull(112f, 0f, 400f))
        assertTrue(dismissByPull(12f, 700f, 400f))
        assertTrue(dismissByPull(68f, 0f, 204f))
        assertFalse(dismissByPull(160f, -800f, 400f))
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
