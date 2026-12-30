package app.clashlite.android

import org.junit.Assert.*
import org.junit.Test
import java.io.IOException

/** Simulates only the serialized Concord commands, never an Android VPN. */
class TunnelSessionTest {
    private val events = mutableListOf<String>()
    private var stopFails = false
    private var restartFails = false
    private val tunnel = TunnelSession<String>(
        {
            events.add("stop")
            if (stopFails) throw IOException()
        },
        {
            events.add("local")
            if (restartFails) throw IOException()
        }
    )

    private fun attach(key: Any, service: String) {
        tunnel.attach(key, service) {
            assertEquals(service, tunnel.service())
            events.add(service)
        }
    }

    @Test fun lateDetachCannotStopAReplacementEvenIfItUsesTheSameService() {
        val first = String("same".toCharArray())
        val second = String("same".toCharArray())
        assertNotSame(first, second)
        attach(first, "vpn")
        attach(second, "vpn")
        tunnel.detach(first)
        assertEquals("vpn", tunnel.service())
        tunnel.detach(second)
        tunnel.detach(second)
        assertNull(tunnel.service())
        assertEquals(listOf("vpn", "stop", "vpn", "stop", "local"), events)
    }

    @Test fun failedStopReleasesTheServiceAndRetriesBeforeTheNextAdoption() {
        val key = Any()
        attach(key, "old")
        stopFails = true
        assertThrows(IOException::class.java) { tunnel.detach(key) }
        assertNull(tunnel.service())
        assertTrue(tunnel.needsStop())
        tunnel.detach(key)
        assertThrows(IOException::class.java) { attach(Any(), "skipped") }
        assertNull(tunnel.service())
        stopFails = false
        attach(Any(), "new")
        assertEquals(listOf("old", "stop", "stop", "stop", "new"), events)
    }

    @Test fun failedReplacementCannotRetainThePreviousOwner() {
        val old = Any()
        attach(old, "old")
        stopFails = true
        assertThrows(IOException::class.java) { attach(Any(), "new") }
        assertNull(tunnel.service())
        assertTrue(tunnel.needsStop())
        tunnel.detach(old)
        assertEquals(listOf("old", "stop"), events)
    }

    @Test fun failedStartCleansTheHandleOnceEvenBeforeTheMainThreadReportsFailure() {
        val key = Any()
        assertThrows(IOException::class.java) {
            tunnel.attach(key, "vpn") {
                assertEquals("vpn", tunnel.service())
                throw IOException("start")
            }
        }
        assertNull(tunnel.service())
        assertFalse(tunnel.needsStop())
        tunnel.detach(key)
        assertEquals(listOf("stop", "local"), events)
    }

    @Test fun simultaneousStartAndStopErrorsReleaseTheServiceAndKeepFirstFailure() {
        stopFails = true
        val error = assertThrows(IOException::class.java) {
            tunnel.attach(Any(), "vpn") { throw IOException("start") }
        }
        assertEquals("start", error.message)
        assertNull(tunnel.service())
        assertTrue(tunnel.needsStop())
        assertEquals(listOf("stop"), events)
    }

    @Test fun localRestartFailureIsNotTreatedAsAnotherActiveTunnel() {
        val key = Any()
        attach(key, "vpn")
        restartFails = true
        assertThrows(IOException::class.java) { tunnel.detach(key) }
        assertNull(tunnel.service())
        assertFalse(tunnel.needsStop())
        attach(Any(), "again")
        assertEquals(listOf("vpn", "stop", "local", "again"), events)
    }

    @Test fun sessionShutdownDoesNotRestartTheLocalEngine() {
        val key = Any()
        attach(key, "vpn")
        tunnel.shutdown()
        tunnel.detach(key)
        assertNull(tunnel.service())
        assertEquals(listOf("vpn", "stop"), events)
    }
}
