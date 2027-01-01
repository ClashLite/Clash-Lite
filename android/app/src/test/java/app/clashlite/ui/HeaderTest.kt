package app.clashlite.ui

import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HeaderTest {
    @Test fun tabletCentersThePageWithoutLosingReadingWidthInSplitScreen() {
        assertFalse(useNavigationRail(599.dp, 720.dp))
        assertFalse(useNavigationRail(760.dp, 279.dp))
        assertTrue(useNavigationRail(600.dp, 720.dp))
        assertEquals(0.dp, PageFrame(600.dp, 720.dp).bodyEnd)
        assertEquals(0.dp, PageFrame(860.dp, 720.dp).bodyEnd)
        assertEquals(40.dp, PageFrame(900.dp, 720.dp).bodyEnd)
        assertEquals(80.dp, PageFrame(1280.dp, 720.dp).bodyEnd)
        assertEquals(25.dp, brandSize(rail = false, about = false))
        assertEquals(30.dp, brandSize(rail = true, about = false))
        assertEquals(48.dp, brandSize(rail = false, about = true))
        assertEquals(56.dp, brandSize(rail = true, about = true))
    }

    @Test fun tabletHeaderFollowsTheWindowEdgeAndClearsAShortRail() {
        val tablet = PageFrame(1280.dp, 800.dp)
        assertEquals(20.dp, tablet.headerStart)
        assertEquals(80.dp, tablet.bodyStart)
        assertEquals(tablet.bodyStart, tablet.bodyEnd)
        assertEquals(100.dp, PageFrame(800.dp, 360.dp).headerStart)
        assertEquals(14.dp, PageFrame(320.dp, 640.dp).headerStart)
        assertEquals(0.dp, PageFrame(390.dp, 740.dp).bodyStart)
    }

    @Test fun symmetricCenterUsesTheFullWindowIncludingAnAsymmetricCutout() {
        for (home in listOf(true, false)) {
            for ((start, end) in listOf(94 to 0, 0 to 94, 0 to 0, 48 to 48)) {
                val frame = PageFrame(1500.dp, 800.dp, home, start.dp, end.dp)
                assertEquals(start.dp + frame.bodyStart, end.dp + frame.bodyEnd)
                assertTrue(frame.bodyStart >= 80.dp)
            }
        }
        val short = PageFrame(778.dp, 308.dp, home = true, safeStart = 43.dp)
        assertEquals(123.dp, short.bodyEnd)
        assertEquals(476.dp, short.widthLimit)
        assertEquals(0.dp, PageFrame(720.dp, 700.dp, safeStart = 43.dp).bodyEnd)
    }

    @Test fun headerTaskUsesTheWindowMidpointUntilItWouldHitControls() {
        for (window in listOf(600, 720, 860, 900, 940, 1280, 1600)) {
            val frame = PageFrame(window.dp, 800.dp)
            val left = frame.headerStart.value.toInt()
            val width = window - left - frame.edge.value.toInt()
            val x = centeredStart(window / 2 - left, 236, 38, width - 96)
            assertEquals(window / 2, left + x + 118)
        }
        assertEquals(33, centeredStart(120, 210, 33, 260))
        assertEquals(50, centeredStart(170, 210, 33, 260))
    }

    @Test fun allowTheTitleToFitWithoutStealingAnyOfTheFiveActionTargets() {
        val tools = 5 * 48
        assertFalse(headerNeedsSecondRow(300, 60, tools))
        assertTrue(headerNeedsSecondRow(299, 60, tools))
        assertTrue(headerNeedsSecondRow(300, 85, tools))
        assertFalse(headerNeedsSecondRow(200, 230, 0))
    }
}
