package app.clashlite.android

import java.nio.ByteBuffer
import org.junit.Assert.*
import org.junit.Test

class QrFrameTest {
    @Test fun extractsCenterWithoutRowPaddingOrBufferPrefix() {
        val plane = ByteBuffer.allocate(5 + 100 * 260)
        plane.position(5)
        for (y in 0 until 100) for (x in 0 until 120) {
            plane.put(5 + y * 260 + x * 2, (x + y).toByte())
        }
        plane.limit(5 + 99 * 260 + 119 * 2 + 1)
        val frame = requireNotNull(cropQrFrame(120, 100, 260, 2, plane))
        assertEquals(100, frame.side)
        assertEquals(10.toByte(), frame.pixels.first())
        assertEquals(208.toByte(), frame.pixels.last())
        assertEquals(5, plane.position())
    }

    @Test fun limitsPortraitFramesAndRejectsTruncatedOrInvalidPlanes() {
        val plane = ByteBuffer.allocate(720 * 1280)
        plane.put(280 * 720, 77.toByte())
        val frame = requireNotNull(cropQrFrame(720, 1280, 720, 1, plane))
        assertEquals(448, frame.side)
        assertEquals(448 * 448, frame.pixels.size)
        assertEquals(77.toByte(), frame.pixels.first())
        assertNull(cropQrFrame(720, 1280, 719, 1, plane))
        assertNull(cropQrFrame(720, 1280, 720, 0, plane))
        assertNull(cropQrFrame(32, 32, 32, 1, plane))
        plane.limit(plane.limit() - 1)
        assertNull(cropQrFrame(720, 1280, 720, 1, plane))
    }
}
