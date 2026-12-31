package app.clashlite.android

import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.Executor

class VpnOwnerTest {
    private val owner = VpnOwner<Any>()
    private val service = Any()
    private val queue = ArrayDeque<Runnable>()
    private val main = Executor { queue.addLast(it) }
    private val stops = mutableListOf<Any>()

    private fun failed(generation: Long) = owner.failed(generation) {
        stops.add(it)
        owner.clear(it, "backend_stop", true)
    }

    @Test fun diagnosticTracksActualInterfaceAndNeverOverwritesItsCauseOnDestroy() {
        assertEquals(0, owner.diagnostic(false))
        owner.bind(service, 1, main)
        assertEquals(1, owner.diagnostic(false))
        assertEquals(3, owner.diagnostic(true))
        failed(1)
        queue.removeFirst().run()
        assertEquals(4, owner.diagnostic(false))
        owner.clear(service, "destroyed", false)
        assertEquals(4, owner.diagnostic(false))
        for ((index, reason) in listOf("revoked", "stopped", "backend_stop", "destroyed", "private").withIndex()) {
            owner.bind(service, index + 2L, main)
            owner.clear(service, reason, false)
            assertEquals((index + 2) shl 2, owner.diagnostic(false))
        }
    }

    @Test fun failureClosesOnlyTheLiveInterfaceAndOnlyOnce() {
        failed(1)
        owner.bind(service, 2, main)
        failed(0)
        failed(1)
        assertTrue(queue.isEmpty())
        failed(2)
        failed(2)
        assertTrue(stops.isEmpty())
        while (queue.isNotEmpty()) queue.removeFirst().run()
        assertEquals(listOf(service), stops)
        failed(2)
        assertTrue(queue.isEmpty())
    }

    @Test fun replacementOnTheSameServiceInvalidatesAQueuedStop() {
        owner.bind(service, 1, main)
        failed(1)
        owner.bind(service, 2, main)
        queue.removeFirst().run()
        failed(1)
        assertTrue(stops.isEmpty())
        assertTrue(queue.isEmpty())
        failed(2)
        queue.removeFirst().run()
        assertEquals(listOf(service), stops)
    }

    @Test fun externalRevocationAndOldServiceDestructionLeaveTheReplacementAlone() {
        owner.bind(service, 3, main)
        failed(3)
        owner.clear(service, "revoked", false)
        queue.removeFirst().run()
        val next = Any()
        owner.bind(next, 4, main)
        owner.clear(service, "revoked", false)
        failed(4)
        queue.removeFirst().run()
        assertEquals(listOf(next), stops)
    }
}
