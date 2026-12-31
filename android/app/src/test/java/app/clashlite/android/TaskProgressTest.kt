package app.clashlite.android

import app.clashlite.R
import org.junit.Assert.*
import org.junit.Test

class TaskProgressTest {
    @Test fun onlyTheActiveDownloadConsumesItsOwnSuccessNotice() {
        val profile = TaskProgress(R.string.task_subscription, 43, 91, download = true)
        val done = profile.finish("catalog")!!
        assertTrue(done.completed)
        assertEquals(100, done.percent)
        assertNull(profile.finish(""))
        assertNull(profile.finish("geo"))
        assertNull(TaskProgress(R.string.task_catalog).finish("catalog"))
        assertEquals(R.string.task_geo_next, TaskProgress(R.string.task_geo).finish("geo_next")?.title)
    }

    @Test fun automaticWorkLeavesTheCommittedProfileAvailable() {
        val state = Overview(phase = "idle", busy = true, id = "qa", automatic = true)
        assertTrue(state.canRequestVpn)
        assertTrue(state.canResumeGrant("qa"))
        assertFalse(state.canResumeGrant("different"))
        assertFalse(state.copy(automatic = false).canRequestVpn)
        assertFalse(state.copy(phase = "starting").canRequestVpn)
        assertFalse(state.copy(authorizing = true).canRequestVpn)
        assertFalse(state.copy(id = "").canRequestVpn)
        assertTrue(state.copy(geo = GeoStatus(busy = true)).canRequestVpn)
    }

    @Test fun completedAndCancelledWorkDisappearsEvenWithAnOldSnapshot() {
        val active = Overview(phase = "running", geo = GeoStatus(busy = true))
        assertEquals(R.string.task_geo_site, active.currentTask("geo_site", 10, 64)?.title)
        assertEquals(15, active.currentTask("geo_site", 10, 64)?.percent)
        assertEquals(R.string.task_geo_ip, active.currentTask("geo_ip", 1, 0)?.title)
        assertNull(active.currentTask("geo_ip", 1, 0)?.percent)
        assertNull(active.currentTask("geo_ip", 61, 60)?.percent)
        assertNull(active.copy(geo = GeoStatus()).currentTask("geo_site", 10, 64))
        assertEquals(300L, active.sampleInterval)
    }

    @Test fun subscriptionRulesAndMigrationUseOnlyTheirOwnCounts() {
        val state = Overview(phase = "idle", busy = true)
        assertEquals(42, state.currentTask("profile", 42, 100)?.percent)
        assertEquals(R.string.task_smart, state.currentTask("smart", 33, 100)?.title)
        assertNull(state.currentTask("geo_ip", 1, 2)?.percent)
        assertNull(state.copy(busy = false).currentTask("profile", 42, 100))
        val migration = Overview(phase = "legacy")
        assertEquals(66, migration.currentTask("migration", 2, 3)?.percent)
        assertNull(migration.copy(legacyRetry = 3).currentTask("migration", 2, 3))
    }
}
