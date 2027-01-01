package app.clashlite.home

import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.runtime.MonotonicFrameClock
import java.io.File
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class StarGlobeTest {
    @Test fun unlocatedGlobeTurnsSlowlyWithoutAnIpRequestAndKeepsItsPositionOnLookup() = runBlocking {
        val start = Offset(12f, 23f)
        val motion = GlobeMotion(start)
        suspend fun oneSecond(lookup: Boolean): Float {
            val clock = object : MonotonicFrameClock {
                var frame = 0L
                override suspend fun <R> withFrameNanos(onFrame: (Long) -> R): R {
                    if (frame > 1) awaitCancellation()
                    return onFrame(++frame * 1_000_000_000L)
                }
            }
            val from = motion.angles.value
            val job = launch(clock, start = CoroutineStart.UNDISPATCHED) {
                motion.move(start, lookup, measured = false, reducedMotion = false)
            }
            try {
                assertTrue(job.isActive)
                assertNull(motion.settled)
                assertEquals(from.y, motion.angles.value.y, .001f)
                return motion.angles.value.x - from.x
            } finally {
                job.cancelAndJoin()
            }
        }
        val idle = oneSecond(lookup = false)
        assertTrue(idle in 1f..12f)
        assertEquals(36f, oneSecond(lookup = true), .01f)
        assertEquals(idle, oneSecond(lookup = false), .01f)
        motion.move(start, lookup = false, measured = false, reducedMotion = true)
        assertEquals(start, motion.angles.value)
        motion.move(start, lookup = false, measured = true, reducedMotion = false)
        assertEquals(start, motion.settled)
    }

    @Test fun slowMotionCoalescesHighRefreshFramesWithoutLosingTime() = runBlocking {
        suspend fun phases(hz: Int, lookup: Boolean, speed: Float = 1f): List<Float> {
            val clock = object : MonotonicFrameClock {
                var tick = 0
                override suspend fun <R> withFrameNanos(onFrame: (Long) -> R): R {
                    if (tick > hz) awaitCancellation()
                    return onFrame(tick++ * 1_000_000_000L / hz)
                }
            }
            val scale = object : MotionDurationScale { override val scaleFactor = speed }
            val phases = mutableListOf<Float>()
            val job = launch(clock + scale, start = CoroutineStart.UNDISPATCHED) {
                repeatHomeMotion(1000, lookup) { phases.add(it) }
            }
            job.cancelAndJoin()
            return phases
        }
        for (hz in listOf(60, 90, 120, 144)) {
            val idle = phases(hz, false)
            assertEquals(30, idle.size)
            assertEquals(0f, minOf(idle.last(), 1f - idle.last()), .001f)
            val lookup = phases(hz, true, speed = 2f)
            assertEquals(60, lookup.size)
            assertEquals(.5f, lookup.last(), .001f)
        }
        assertTrue(phases(120, false, speed = 0f).isEmpty())
    }

    @Test fun batchedShorelinesNeverJoinHiddenPointsOrSeparateIslands() {
        val lines = GlobeLines(2)
        val projection = GlobeProjection(0f, 0f)
        val origin = Offset(2f, 3f)
        val coast = floatArrayOf(0f, 0f, 1f, 1f, 0f, 0f, 0f, 0f, -1f, 0f, 1f, 0f)
        lines.project(coast, projection, origin, 5f)
        assertEquals(4, lines.size)
        lines.project(coast, projection, origin, 5f)
        assertArrayEquals(floatArrayOf(2f, 3f, 7f, 3f, 2f, 3f, 7f, 3f), lines.coordinates, .001f)
        val buffer = lines.coordinates
        lines.reset()
        lines.project(floatArrayOf(0f, 0f, -1f), projection, origin, 5f)
        assertEquals(0, lines.size)
        assertSame(buffer, lines.coordinates)
    }

    @Test fun dotAndSegmentQuadsUseOnlyVisibleSamplesAndSkipZeroLengthEdges() {
        val vertices = FloatArray(8)
        val dots = floatArrayOf(200f, 110f, 4f, 5f)
        assertEquals(1, GlobeBatch.fill(vertices, dots, 2, 4, true, 1.5f))
        assertArrayEquals(floatArrayOf(2.5f, 3.5f, 5.5f, 3.5f, 5.5f, 6.5f, 2.5f, 6.5f),
            vertices, .001f)
        val edges = floatArrayOf(4f, 5f, 4f, 5f, 3f, 2f, 3f, 8f)
        assertEquals(1, GlobeBatch.fill(vertices, edges, 0, edges.size, false, 1f))
        assertArrayEquals(floatArrayOf(4f, 2f, 4f, 8f, 2f, 8f, 2f, 2f), vertices, .001f)
        assertEquals(0, GlobeBatch.fill(vertices, edges, 0, 4, false, 1f))
    }

    @Test fun frontFaceAndDateLine() {
        val view = GlobeProjection(0f, 0f)
        assertEquals(0f, view.at(0f, 0f).getDistance(), .001f)
        assertFalse(view.at(180f, 0f).isSpecified)
        assertTrue(view.at(0f, 20f).y < 0)
        assertTrue(view.at(30f, 0f).x > 0)
        assertTrue(GlobeProjection(179f, 0f).at(-179f, 0f).getDistance() < .04f)
    }

    @Test fun switchFollowsTheShortArcAcrossEitherSideOfTheDateLine() {
        val east = Offset(179f, 28f)
        val west = Offset(-179f, 15f)
        assertEquals(Offset(181f, 15f), globeDestination(east, west, false))
        assertEquals(Offset(-181f, 28f), globeDestination(west, east, false))
        assertEquals(Offset(179f, 28f), globeDestination(west, east, true))
        assertEquals(0, globeTurnMillis(0f, true))
        assertTrue(globeTurnMillis(60f, true) > globeTurnMillis(60f, false))
    }

    @Test fun lookupOnlyTurnsForwardAndEveryRegionArrivesAtTheExpectedProjection() {
        for (from in listOf(-556f, -175f, 0f, 148f, 548.5f)) {
            for ((code, point) in regionCenters) {
                val current = Offset(from, 0f)
                val goal = GlobeProjection.direction(point)
                val shortest = globeDestination(current, goal, false)
                assertTrue(code, kotlin.math.abs(shortest.x - current.x) <= 180.001f)
                val end = globeDestination(current, goal, true)
                assertTrue(code, end.x >= from && end.x - from < 360.001f)
                val actual = GlobeProjection(end.x, end.y).at(point.first, point.second)
                val expected = GlobeProjection.facing(point).at(point.first, point.second)
                assertTrue(code, (actual - expected).getDistance() < .00001f)
            }
        }
    }

    @Test fun markersStayInsideTheGlobeAndClearTheFlag() {
        for ((region, point) in regionCenters) {
            val pin = GlobeProjection.facing(point).at(point.first, point.second)
            assertTrue(region, pin.isSpecified)
            assertTrue(region, pin.getDistance() + .42f < 1f)
            assertTrue(region, .5f + .45f * GlobeRadius * (pin.x + .42f) < 1f - GlobeLabelWidth)
        }
    }

    @Test fun longitudeGlidesWithoutABounceAndLatitudeSettlesIndependently() {
        for (span in listOf(.01f, 1f, 8f, 25f, 90f, 160f, 259f, 359.9f)) {
            val delta = Offset(span, -90f)
            val ms = globeTurnMillis(delta.getDistance(), true)
            var previous = Offset.Zero
            for (i in 0..1000) {
                val next = glideStep(delta, ms, i / 1000f)
                assertTrue("longitude $span", next.x >= previous.x - .0001f && next.x <= span + .0001f)
                assertTrue("latitude $span", next.y <= previous.y + .0001f && next.y >= -90.0001f)
                previous = next
            }
            assertEquals(delta, previous)
            assertTrue((delta - glideStep(delta, ms, .999f)).getDistance() < .002f)
        }
        val across = Offset(175f, -27f)
        val ms = globeTurnMillis(across.getDistance(), true)
        assertTrue(ms in 3500..4200)
        val first = glideStep(across, ms, 1f / ms)
        assertEquals(.036f, first.x, .0001f)
        assertEquals(0f, first.y, .0001f)
    }

    @Test fun sameCountryCanHaveDifferentExitsAndOldCachesKeepTheirFallback() {
        val west = exitPoint("US", -118.0, 34.0)
        val east = exitPoint("US", -74.0, 41.0)
        assertEquals(-118f to 34f, west)
        assertEquals(-74f to 41f, east)
        assertNotEquals(GlobeProjection.direction(west), GlobeProjection.direction(east))
        assertNull(exitPoint("", 139.0, 35.0))
        assertEquals(regionCenters["JP"], exitPoint("JP", null, null))
        assertEquals(regionCenters["JP"], exitPoint("JP", 0.0, 0.0))
        assertEquals(regionCenters["JP"], exitPoint("JP", -181.0, 0.0))
        assertEquals(regionCenters["JP"], exitPoint("JP", 139.0, Double.NaN))
        for (latitude in -90..90) {
            val p = 60f to latitude.toFloat()
            val pin = GlobeProjection.facing(p).at(p.first, p.second)
            assertTrue(pin.isSpecified && pin.getDistance() + .42f < 1f)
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
        assertEquals(17, globe.grid.size)
        for (points in globe.grid + globe.coast + listOf(globe.stars)) {
            for (i in points.indices step 3) {
                val norm = (i..i+2).sumOf { points[it].toDouble() * points[it] }
                assertEquals(1.0, norm, .0001)
            }
        }
    }
}
