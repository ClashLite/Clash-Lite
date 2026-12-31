package app.clashlite.android

import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class UiExitTest {
    private val tasks = ArrayDeque<() -> Unit>()
    private var exits = 0
    private val gate = UiExit({ tasks.addLast(it) }, { exits++ })

    @Test fun onlyFinalCloseOfConnectedWindowSchedulesSelfExit() {
        val window = gate.open()
        gate.close(window, finishing = false, changing = false, connected = true)
        gate.close(window, finishing = true, changing = true, connected = true)
        gate.close(window, finishing = true, changing = false, connected = false)
        assertTrue(tasks.isEmpty())
        gate.close(window, finishing = true, changing = false, connected = true)
        assertEquals(0, exits)
        tasks.removeFirst()()
        assertEquals(1, exits)
    }

    @Test fun reopeningEvenBeforeOldDestroyInvalidatesOldClose() {
        val first = gate.open()
        gate.close(first, true, false, true)
        val next = gate.open()
        gate.close(first, true, false, true)
        tasks.removeFirst()()
        assertTrue(tasks.isEmpty())
        assertEquals(0, exits)
        gate.close(next, true, false, true)
        tasks.removeFirst()()
        assertEquals(1, exits)
    }

    @Test fun awaitingExportHandlesFailureAndCancellationByReopen() = runBlocking {
        for (reopen in listOf(true, false)) {
            val window = gate.open()
            try {
                gate.writing {
                    gate.writing {
                        gate.close(window, true, false, true)
                        assertTrue(tasks.isEmpty())
                        if (reopen) gate.open()
                    }
                    assertTrue(tasks.isEmpty())
                    throw java.io.IOException()
                }
            } catch (_: java.io.IOException) { }
            if (reopen) assertTrue(tasks.isEmpty()) else tasks.removeFirst()()
        }
        assertEquals(1, exits)
    }

    @Test fun exportStartingDuringGracePeriodDefersExitUntilStreamClosed() = runBlocking {
        gate.close(gate.open(), true, false, true)
        gate.writing {
            tasks.removeFirst()()
            assertEquals(0, exits)
        }
        tasks.removeFirst()()
        assertEquals(1, exits)
    }
}
