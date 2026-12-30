package app.clashlite.ui

import androidx.compose.ui.unit.*
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SelectPlacementTest {
    private val window = IntSize(1200, 2670)
    private val safe = IntRect(30, 140, 1170, 2550)

    @Test fun shortAndLongResultsStayOnTheSameSideOfTheTrigger() {
        val first = IntRect(812, 895, 1088, 1051)
        val last = IntRect(807, 2071, 1030, 2227)
        for (anchor in listOf(first, last)) {
            val place = selectPlacement(anchor, safe, 1034)
            assertEquals(anchor == first, place.below)
            for (height in listOf(160, 711, place.maxHeight)) {
                val xy = place.calculatePosition(anchor, window, LayoutDirection.Ltr, IntSize(858, height))
                assertEquals(anchor.right, xy.x + 858)
                if (place.below) assertEquals(anchor.bottom, xy.y)
                else assertEquals(anchor.top, xy.y + height)
            }
        }
    }

    @Test fun keyboardAndSplitScreenReduceListHeightWithoutCoveringTheSelection() {
        val area = safe.copy(bottom = 1450)
        val anchor = IntRect(790, 825, 1070, 981)
        val place = selectPlacement(anchor, area, 1034)
        assertFalse(place.below)
        assertEquals(685, place.maxHeight)
        val position = place.calculatePosition(anchor, window, LayoutDirection.Ltr, IntSize(858, 685))
        assertEquals(area.top, position.y)
        val low = IntRect(710, 1890, 1100, 2046)
        val aboveIme = selectPlacement(low, area, 1034)
        assertFalse(aboveIme.below)
        val point = aboveIme.calculatePosition(low, window, LayoutDirection.Ltr, IntSize(858, 730))
        assertEquals(area.bottom, point.y + 730)
    }

    @Test fun eitherDirectionKeepsTheMenuInsideSafeBounds() {
        val area = IntRect(18, 32, 327, 610)
        for (y in 0 until 600 step 19) for (x in listOf(0, 112, 246)) {
            val row = IntRect(x, y, x + 82, y + 48)
            val place = selectPlacement(row, area, 318)
            for (direction in LayoutDirection.entries) {
                val height = place.maxHeight
                val point = place.calculatePosition(row, window, direction, IntSize(264, height))
                assertTrue(point.x >= area.left && point.x + 264 <= area.right)
                assertTrue(point.y >= area.top && point.y + height <= area.bottom)
                assertTrue(point.y >= row.bottom || point.y + height <= row.top)
            }
        }
    }
}
