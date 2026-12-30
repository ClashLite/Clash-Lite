package app.clashlite.pages

import org.junit.Assert.*
import org.junit.Test

class MigrationTest {
    @Test fun activeChoiceStaysSelectedAndInvalidProfilesNeverEnterThePlan() {
        val rows = List(200) { TransferProfile(it, "Profile $it", it != 41, it % 3 == 0, false) }
        var plan = TransferSelection()
        rows.forEach { plan = plan.toggle(it, true) }
        assertEquals(199, plan.selected.size)
        assertFalse(plan.selected.contains(41))
        assertFalse(plan.prefs || plan.dns)
        plan = plan.copy(active = 152).toggle(rows[32], false)
        assertEquals(152, plan.active)
        assertNull(plan.toggle(rows[152], false).active)
        assertNull(plan.select(emptySet()).active)
    }

    @Test fun pageBoundaryAcceptsShortBinderRepliesButRejectsStaleMissingOrDuplicateRows() {
        assertTrue(transferPageFits(4, 0, 4, 0, 0, emptyList()))
        assertTrue(transferPageFits(4, 200, 4, 200, 24, listOf(24, 25)))
        assertTrue(transferPageFits(4, 200, 4, 200, 199, listOf(199)))
        assertFalse(transferPageFits(4, 200, 5, 200, 0, listOf(0)))
        assertFalse(transferPageFits(4, 200, 4, 201, 0, listOf(0)))
        assertFalse(transferPageFits(4, 200, 4, 200, 0, listOf(0, 0)))
        assertFalse(transferPageFits(4, 200, 4, 200, 0, listOf(0, 2)))
        assertFalse(transferPageFits(4, 200, 4, 200, 199, listOf(199, 200)))
        assertFalse(transferPageFits(4, 200, 4, 200, 199, emptyList()))
    }
}
