package app.clashlite.home

import androidx.compose.ui.geometry.isSpecified
import java.io.File
import org.junit.Assert.*
import org.junit.Test

class StarGlobeTest {
    @Test fun frontFaceAndDateLine() {
        val view = GlobeProjection(0f, 0f)
        assertEquals(0f, view.at(0f, 0f).getDistance(), .001f)
        assertFalse(view.at(180f, 0f).isSpecified)
        assertTrue(view.at(0f, 20f).y < 0)
        assertTrue(view.at(30f, 0f).x > 0)
        assertTrue(GlobeProjection(179f, 0f).at(-179f, 0f).getDistance() < .04f)
    }

    @Test fun markersStayInsideTheGlobeAndClearTheFlag() {
        for ((region, point) in regionCenters) {
            val pin = GlobeProjection.facing(point).at(point.first, point.second)
            assertTrue(region, pin.isSpecified)
            assertTrue(region, pin.getDistance() + .42f < 1f)
            assertTrue(region, .5f + .45f * GlobeRadius * (pin.x + .42f) < 1f - GlobeLabelWidth)
        }
    }

    @Test fun lightBreathesSmoothlyAcrossTheSeam() {
        assertEquals(0f, breathingLight(0f), 1e-5f)
        assertEquals(.5f, breathingLight(.25f), 1e-5f)
        assertEquals(1f, breathingLight(.5f), 1e-5f)
        assertEquals(breathingLight(.75f), breathingLight(.25f), 1e-5f)
        assertEquals(breathingLight(0f), breathingLight(1f), 1e-5f)
    }

    @Test fun offlineGeometryContainsOnlyUnitVectors() {
        val globe = EarthPoints.read(File("src/main/res/raw/earth_points.bin").inputStream())
        assertEquals(128, globe.coast.size)
        assertEquals(2379 * 3, globe.stars.size)
        for (points in globe.coast + listOf(globe.stars)) {
            for (i in points.indices step 3) {
                val norm = (i..i+2).sumOf { points[it].toDouble() * points[it] }
                assertEquals(1.0, norm, .0001)
            }
        }
    }
}
