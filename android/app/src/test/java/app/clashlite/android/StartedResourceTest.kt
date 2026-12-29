package app.clashlite.android

import androidx.lifecycle.Lifecycle
import org.junit.Assert.*
import org.junit.Test

class StartedResourceTest {
    @Test fun aStopWithoutAnotherComposeFrameReleasesEachBindingExactlyOnce() {
        val events = mutableListOf<String>()
        val resource = StartedResource {
            events.add("start")
            val end: () -> Unit = { events.add("stop") }
            end
        }
        resource.event(Lifecycle.Event.ON_CREATE)
        assertTrue(events.isEmpty())
        repeat(12) {
            resource.event(Lifecycle.Event.ON_START)
            resource.event(Lifecycle.Event.ON_START)
            resource.event(Lifecycle.Event.ON_RESUME)
            resource.event(Lifecycle.Event.ON_PAUSE)
            assertEquals("start", events.last())
            resource.event(Lifecycle.Event.ON_STOP)
            assertEquals("stop", events.last())
            resource.event(Lifecycle.Event.ON_STOP)
        }
        resource.event(Lifecycle.Event.ON_START)
        resource.event(Lifecycle.Event.ON_DESTROY)
        resource.dispose()
        resource.event(Lifecycle.Event.ON_START)
        assertEquals(List(13) { listOf("start", "stop") }.flatten(), events)
    }

    @Test fun closingAPageBeforeActivityStopDetachesTheObserver() {
        var active = 0
        val resource = StartedResource {
            active++
            val end: () -> Unit = { active-- }
            end
        }
        resource.event(Lifecycle.Event.ON_START)
        assertEquals(1, active)
        resource.dispose()
        resource.event(Lifecycle.Event.ON_STOP)
        resource.dispose()
        assertEquals(0, active)
    }
}
