package app.clashlite.pages

import io.github.ershisiqiaomingyue.liquidglass.core.GlassRendering
import org.junit.Assert.*
import org.junit.Test

class GlassWarningTest {
    @Test fun oldSystemsAndSoftwareDrawingWarnBeforeReadingMemory() {
        fun check(sdk: Int, hardware: Boolean, mode: GlassRendering) =
            glassWarning(sdk, hardware, mode) { error("unnecessary system query") }
        for (sdk in 28..30) assertEquals(GlassWarning.Static, check(sdk, true, GlassRendering.Refraction))
        for (sdk in 31..32) assertEquals(GlassWarning.Blur, check(sdk, true, GlassRendering.Blur))
        assertEquals(GlassWarning.Static, check(37, false, GlassRendering.Refraction))
        assertEquals(GlassWarning.Static, check(33, true, GlassRendering.Basic))
        assertEquals(GlassWarning.Blur, check(37, true, GlassRendering.Blur))
    }

    @Test fun supportedDevicesOnlyAskWhenMemoryIsConstrained() {
        val limit = 3L shl 30
        fun check(bytes: Long, low: Boolean = false, pressure: Boolean = false) =
            glassWarning(33, true, GlassRendering.Refraction) { glassMemoryWarning(low, pressure, bytes) }
        assertNull(check(0))
        assertNull(check(limit + 1))
        assertEquals(GlassWarning.LowRam, check(limit))
        assertEquals(GlassWarning.LowRam, check(0, low = true))
        assertEquals(GlassWarning.Pressure, check(limit * 3, pressure = true))
    }
}
