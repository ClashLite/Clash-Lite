package app.clashlite.pages

import app.clashlite.R
import app.clashlite.android.Overview
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class NodeAccessTest {
    private val online = Overview(phase = "running", connected = true)

    @Test fun stoppedAndLocalOnlyAllowSelectionAndManualProbes() {
        for (state in listOf(Overview(phase = "idle", id = "1"), online.copy(connected = false, id = "1"))) {
            assertEquals(true, state.canBrowseNodes(true))
            assertEquals(false, state.canBrowseNodes(false))
            assertEquals(false, state.copy(id = "").canBrowseNodes(true))
            assertNull(state.nodeActionBlock(true))
            assertNull(nodeActionNotice(state, true, true, false))
            assertEquals(R.string.mobile_auto_group, nodeActionNotice(state, true, false, false))
        }
        assertEquals(R.string.mobile_service_start, online.nodeActionBlock(false))
        assertEquals(R.string.mobile_connecting, online.copy(phase = "idle").nodeActionBlock(true))
        assertNull(online.nodeActionBlock(true))
    }

    @Test fun restartingForAnEditKeepsBrowsingWithoutUnlockingActions() {
        for (transition in listOf(
            online.copy(phase = "starting"), online.copy(authorizing = true),
            online.copy(busy = true, connected = false, phase = "idle")
        )) {
            assertEquals(true, transition.copy(id = "1").canBrowseNodes(true))
            assertEquals(true, nodeActionNotice(transition, true, true, false) != null)
        }
        assertEquals(R.string.mobile_connecting, online.copy(authorizing = true).nodeActionBlock(true))
        assertEquals(R.string.mobile_connecting, Overview(phase = "starting").nodeActionBlock(true))
        assertEquals(false, Overview(id = "1", phase = "legacy").canBrowseNodes(true))
    }

    @Test fun offlinePreviewDoesNotReportAnUntestedOrUnreachableNodeAsLive() {
        val node = Server("one", "HTTP", 37, false, "JP", false)
        assertEquals(37, node.visibleDelay(false))
        for (ms in listOf(-1, 0)) {
            assertNull(node.copy(ms = ms).visibleDelay(false))
            assertEquals(ms, node.copy(ms = ms).visibleDelay(true))
        }
    }

    @Test fun loadBalancingAndRedundantChoicesStayGuarded() {
        assertNull(nodeActionNotice(online, ready = true, selectable = true, selected = false))
        assertEquals(R.string.mobile_busy, nodeActionNotice(online.copy(busy = true), true, true, false))
        assertEquals(R.string.mobile_auto_group, nodeActionNotice(online, true, false, false))
        assertEquals(R.string.mobile_same_node, nodeActionNotice(online, true, true, true))
        assertEquals(R.string.mobile_auto_group,
            nodeActionNotice(online.copy(connected = false), true, false, true))
    }

    @Test fun preselectionAndLatencyRemainSeparateFromAConnectedExit() {
        val idle = Overview(phase = "idle", id = "1")
        val page = Members(listOf(Group("Pick", "Selector")), "Pick", "", "", true, emptyList(), 3, false)
        assertEquals(R.string.mobile_node_preselected, page.selectionMessage(idle))
        assertEquals(R.string.mobile_node_changed, page.selectionMessage(online))
        assertEquals("Pick", page.probeGroup(idle = true))
        assertEquals("", page.copy(endpoints = false).probeGroup(idle = true))
        assertEquals("Pick", page.copy(endpoints = false).probeGroup(idle = false))
        assertEquals("", page.copy(empty = true).probeGroup(idle = false))
    }

    @Test fun aSingleGroupNeedsNoTabAndStillSelectsTheOriginalProxy() {
        val first = Group("ClashLite", "Selector")
        val other = Group("Auto", "URLTest")
        val members = Members(listOf(first), first.name, "JP", "JP", true, emptyList(), 2, false)
        assertEquals(false, members.hasGroupChoice)
        assertEquals(true, members.acknowledges("JP"))
        assertEquals(false, members.copy(groups = emptyList()).hasGroupChoice)
        assertEquals(false, members.copy(groups = listOf(other), group = other.name).hasGroupChoice)
        assertEquals(true, members.copy(groups = listOf(first, other)).hasGroupChoice)
    }

    @Test fun overflowKeepsFiltersChainsAndOnlyTheOtherLayout() {
        for (columns in listOf(false, true)) {
            val layout = if (columns) NodeCommand.Single else NodeCommand.Grid
            assertEquals(listOf(NodeCommand.Filters, NodeCommand.Chains, layout), nodeCommands(true, columns))
            assertEquals(listOf(NodeCommand.Editor), nodeCommands(false, columns))
        }
    }

    @Test fun cosmeticGlobeRemovalPreservesDistinctGroupNames() {
        val labels = listOf("负载均衡", "自动选择", "🌍 选择代理节点", "🇸🇬 新加坡")
        val groups = labels.map { Group(it, "select") }
        assertEquals(listOf("负载均衡", "自动选择", "选择代理节点", "🇸🇬 新加坡"), groupLabels(groups))
        assertEquals(labels, groups.map { it.name })
        val similar = listOf("🌐🌍 Proxy", "🌍 Proxy", "Proxy", "🌐")
        assertEquals(similar, groupLabels(similar.map { Group(it, "select") }))
    }

    @Test fun currentNodeOnlyFallsBackWhenMissing() {
        assertEquals("active", currentExit("active", "selected"))
        assertEquals("selected", currentExit(" ", "selected"))
        assertEquals("", currentExit("", ""))
    }

    @Test fun groupChangesWaitForTheRightConfirmation() {
        val pinned = Members(listOf(Group("Choose", "URLTest")), "Choose", "X", "X",
            true, emptyList(), 2, false, fixed = true)
        val unpin = NodeChange("Choose", R.string.node_unpinned, restoreAuto = true)
        assertEquals(false, unpin.matches(pinned, 0))
        assertEquals(false, unpin.matches(pinned.copy(group = "Other", fixed = false), 0))
        assertEquals(true, unpin.matches(pinned.copy(fixed = false), 0))
        assertEquals(false, unpin.matches(pinned.copy(groups = listOf(Group("Choose", "Selector")), fixed = false), 0))
        val select = NodeChange("Choose", R.string.mobile_node_changed, selected = "Y")
        assertEquals(false, select.matches(pinned, 0))
        assertEquals(true, select.matches(pinned.copy(current = "Y"), 0))
        val favorite = NodeChange("Choose", R.string.node_added_fav, favoriteCount = 2)
        assertEquals(false, favorite.matches(pinned, 1))
        assertEquals(true, favorite.matches(pinned, 2))
    }

    @Test fun aManualPinCanBeAcknowledgedWhileTheHealthyRouteStaysElsewhere() {
        val active = Server("A", "HTTP", 8, true, "", false)
        val down = Server("B", "HTTP", 0, false, "", false)
        for (kind in listOf("URLTest", "Fallback")) {
            val page = Members(listOf(Group("Auto", kind)), "Auto", "A", "A", true,
                listOf(active, down), 2, false, fixed = true, fixedTarget = "B")
            assertEquals(true, page.usingFallback)
            assertEquals(true, page.sameChoice(down))
            assertEquals(false, page.sameChoice(active))
            assertEquals(true, NodeChange("Auto", R.string.node_pinned_hint, selected = "B").matches(page, 0))
            assertEquals(false, page.acknowledges("A"))
            assertEquals(false, page.copy(fixed = false, fixedTarget = "").acknowledges("A"))
            assertEquals(false, page.copy(current = "B").usingFallback)
        }
    }

    @Test fun regionNamesAndFilterIndicatorsFollowTheGroup() {
        assertEquals("Japan", displayRegion("JP", java.util.Locale.ENGLISH))
        assertEquals("日本", displayRegion("JP", java.util.Locale.SIMPLIFIED_CHINESE))
        assertEquals(false, GroupFilter(collapsed = true).filtering)
        assertEquals(true, GroupFilter(country = "JP").filtering)
        assertEquals(true, GroupFilter(favoritesOnly = true).filtering)
    }
}
