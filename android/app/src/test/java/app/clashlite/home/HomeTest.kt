package app.clashlite.home

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.Overview
import app.clashlite.ui.contrastAgainst
import app.clashlite.ui.fieldFill
import app.clashlite.ui.flagResource
import app.clashlite.ui.liteColors
import app.clashlite.ui.selectColors
import app.clashlite.ui.flaggedNodeLabel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HomeTest {
    @Test fun powerKeepsTheConnectedAppearanceUntilTheNextSnapshot() {
        val state = Overview(phase = "running", id = "A", connected = true)
        assertTrue(state.powerAvailable(ready = false))
        assertTrue(state.powerAvailable(ready = true))
        val stopped = state.copy(phase = "idle", connected = false)
        assertFalse(stopped.powerAvailable(ready = false))
        assertTrue(stopped.powerAvailable(ready = true))
        assertFalse(stopped.copy(authorizing = true).powerAvailable(ready = true))
        assertFalse(stopped.copy(phase = "starting").powerAvailable(ready = true))
    }

    @Test fun maskedExitBelongsToTheTunnelAndNetworkInsteadOfTheUiBinding() {
        val state = Overview(phase = "running", connected = true, id = "A", node = "one",
            started = 123L, port = 7890, coreGeneration = 4)
        val route = state.exitRoute(41L)
        assertEquals(route, state.copy(results = 82, revision = 7, profile = "Renamed",
            nodeDelay = 21, testing = true).exitRoute(41L))
        assertFalse(route == state.exitRoute(42L))
        for (changed in listOf(state.copy(id = "B"), state.copy(mode = "direct"),
            state.copy(node = "two"), state.copy(connected = false), state.copy(port = 7891),
            state.copy(started = 124L), state.copy(coreGeneration = 5))) {
            assertFalse(route == changed.exitRoute(41L))
        }
    }

    @Test fun networkTypeKeepsMobilePriorityAndUnknownSeparateFromIsp() {
        assertEquals(R.string.mobile_network, exitNetworkLabel(true, true))
        assertEquals(R.string.mobile_network, exitNetworkLabel(true, null))
        assertEquals(R.string.mobile_ip_dc, exitNetworkLabel(false, true))
        assertEquals(R.string.mobile_ip_isp, exitNetworkLabel(false, false))
        assertEquals(R.string.mobile_ip_unknown, exitNetworkLabel(false, null))
    }

    @Test fun automaticLookupRequiresAConnectedExitAndAnAvailableNetwork() {
        for (enabled in listOf(false, true)) for (connected in listOf(false, true)) {
            assertFalse(automaticExitLookup(connected, 0L, enabled))
            assertEquals(connected && enabled, automaticExitLookup(connected, 42L, enabled))
        }
    }

    @Test fun manualRefreshRunsOnceAndDoesNotEnableAutomaticChecks() {
        val view = ExitState(automatic = false)
        view.toggle()
        view.show(view.disclosure, "192.0.2.1")
        view.requestLookup()
        assertTrue(view.takeRefresh())
        assertFalse(view.takeRefresh())
        assertFalse(view.automatic)
        assertFalse(view.revealed)
        assertEquals("hidden", view.address("hidden"))
        view.retryAutomatic()
        assertEquals(0, view.recheck)
    }

    @Test fun automaticRetryIsBoundedAndNeverReplaysAManualRefresh() {
        for (auto in listOf(false, true)) {
            val view = ExitState(auto)
            assertFalse(view.takeRefresh())
            view.refresh++
            assertTrue(view.takeRefresh())
            repeat(5) { view.retryAutomatic() }
            assertEquals(if (auto) 1 else 0, view.recheck)
            assertFalse(view.takeRefresh())
            view.toggle()
            view.show(view.disclosure, "192.0.2.1")
            view.expire()
            assertEquals("hidden", view.address("hidden"))
            assertEquals(if (auto) 2 else 0, view.recheck)
            view.retryAutomatic()
            assertEquals(if (auto) 3 else 0, view.recheck)
        }
    }

    @Test fun everyMapRegionHasABundledFlagAndUnknownRegionsStayNeutral() {
        assertEquals(emptySet<String>(), regionCenters.keys.filter { flagResource(it) == null }.toSet())
        for (code in listOf("", "XX", "ZZ", "jp", "JPN", " 🇯🇵")) assertEquals(null, flagResource(code))
    }

    @Test fun globeRequiresACurrentMeasuredAddressEvenWhenTheNodeHasARegion() {
        val masked = "203.0.***.***"
        for (state in listOf("", "empty", "pending", "failed", "stale")) {
            assertEquals("", measuredCountry(state, masked, "US"))
        }
        assertEquals("", measuredCountry("ready", " ", "US"))
        assertEquals("", measuredCountry("ready", masked, ""))
        assertEquals("", measuredCountry("ready", masked, "ZZ"))
        assertEquals("JP", measuredCountry("ready", masked, "JP"))
        assertEquals("JP", measuredCountry("ready", "203.0.113.42", "JP"))
        assertEquals("US", measuredCountry("ready", "2001:db8:****:****", "US"))
    }

    @Test fun nodeLabelDoesNotRepeatAnAlreadyDrawnFlag() {
        assertEquals("东京 01", flaggedNodeLabel("🇯🇵 东京 01", "JP"))
        assertEquals("东京 🇯🇵", flaggedNodeLabel("东京 🇯🇵", "JP"))
        assertEquals("🇯🇵", flaggedNodeLabel("🇯🇵", "JP"))
        assertEquals("🇯🇵 东京", flaggedNodeLabel("🇯🇵 东京", ""))
        assertEquals("🇯🇵 东京", flaggedNodeLabel("🇯🇵 东京", "HK"))
        assertEquals("🚀 自动", flaggedNodeLabel("🚀 自动", "JP"))
    }

    @Test fun hideDropsPlaintextBeforeTheNextFrameAndIgnoresLateReplies() {
        val view = ExitState()
        val stars = "203.0.***.***"
        val full = "203.0.113.42"
        assertEquals(stars, view.address(stars))
        view.toggle()
        val first = view.disclosure
        view.show(first, full)
        assertEquals(full, view.address(stars))
        view.toggle()
        assertEquals(stars, view.address(stars))
        view.show(first, full)
        assertEquals(stars, view.address(stars))
        view.toggle()
        view.show(first, full)
        assertEquals(stars, view.address(stars))
        view.show(view.disclosure, full)
        view.hide()
        assertEquals(stars, view.address(stars))
    }

    @Test fun droppingAnExpiredOrReplacedResultAlsoDropsTheRevealRequest() {
        val view = ExitState(automatic = true)
        view.token = 99L
        view.toggle()
        val first = view.disclosure
        view.clearResult()
        view.show(first, "203.0.113.42")
        assertEquals(0L, view.token)
        assertEquals(0L, view.disclosure)
        assertEquals("", view.address(""))
        assertTrue(view.automatic)
    }

    @Test fun nodeStripReservesTheSameSpaceThroughoutTheConnection() {
        assertEquals(580.dp, homeStageHeight(640.dp))
        assertEquals(0.dp, homeStageHeight(30.dp))
        assertEquals(0.dp, homeMapLift(390.dp))
        assertEquals(0.dp, homeMapLift(520.dp))
        assertEquals(6.dp, homeMapLift(560.dp))
        assertEquals(12.dp, homeMapLift(720.dp))
    }

    @Test fun nodeStripUsesThePageFieldInsteadOfTheAccentOrBlackOverlay() {
        for (dark in listOf(false, true)) {
            val standard = liteColors(dark)
            for (accent in listOf(0L, 0xffec4899, 0xffff0000, 0xffffffff, 0xff000000)) {
                val colors = standard.copy(primary = androidx.compose.ui.graphics.Color(accent.toInt()))
                val idle = colors.homeNodeColors(false)
                val expanded = colors.homeNodeColors(true)
                assertEquals(standard.homeNodeColors(false), idle)
                assertEquals(standard.homeNodeColors(true), expanded)
                assertEquals(colors.fieldFill(onCanvas = true), idle.second)
                assertEquals(colors.selectColors(true, true, onCanvas = true), expanded)
                assertTrue(idle.second != expanded.second)
                for ((ink, surface) in listOf(idle, expanded)) {
                    assertTrue(ink.contrastAgainst(surface) >= 4.5f)
                    assertTrue(surface.contrastAgainst(colors.background) >= if (dark) 1.14f else 1.05f)
                }
            }
        }
    }

    @Test fun connectionTimeIsIndependentOfScreenLifetime() {
        assertEquals("00:00:00", connectionDuration(0L, 3000L))
        assertEquals("00:00:00", connectionDuration(120L, 60L))
        assertEquals("00:00:01", connectionDuration(60L, 61L))
        assertEquals("01:24:46", connectionDuration(100L, 5186L))
        assertEquals("101:00:00", connectionDuration(1L, 363601L))
    }

    @Test fun nodeDescriptionOnlyShowsReportedProperties() {
        assertEquals("", nodeDetails("", false))
        assertEquals("PROXY", nodeDetails("", false, "PROXY"))
        assertEquals("PROXY · SS · UDP", nodeDetails("Shadowsocks", true, "PROXY"))
        assertEquals("VLESS", nodeDetails("Vless", false))
        assertEquals("HTTPS", nodeDetails("https", false))
        assertEquals("Hysteria2 · UDP", nodeDetails("Hysteria2", true))
    }

    @Test fun floatingPickerFitsShortWindowsAndLeavesTheMapVisibleOnPhones() {
        assertEquals(0.dp, pickerHeight(0.dp))
        assertEquals(175.dp, pickerHeight(175.dp))
        assertEquals(204.dp, pickerHeight(240.dp))
        assertEquals(350.dp, pickerHeight(500.dp))
        assertEquals(414.dp, pickerHeight(850.dp))
        for (height in 1..1000) assertTrue(pickerHeight(height.dp) <= height.dp)
    }

    @Test fun keyboardKeepsTheListUsableAfterReservingTheDock() {
        assertTrue(enoughRoomForNodeStrip(264.dp))
        assertTrue(enoughRoomForNodeStrip(310.dp))
        assertTrue(!enoughRoomForNodeStrip(263.dp))
        assertTrue(!enoughRoomForNodeStrip(176.dp))
    }

    @Test fun regionLabelClearsOnlyTheDotsUnderItsActualBounds() {
        val label = Rect(30f, 10f, 74f, 28f)
        fun visibility(x: Float, y: Float) = mapDotVisibility(Offset(x, y), label, 2f, 8f)
        assertEquals(0f, visibility(48f, 15f), 0f)
        assertEquals(0f, visibility(76f, 20f), 0f)
        assertEquals(.5f, visibility(24f, 15f), 0f)
        assertEquals(1f, visibility(36f, 38f), 0f)
        assertEquals(1f, mapDotVisibility(Offset.Zero, Rect.Zero, 2f, 8f), 0f)
    }

    @Test fun rateLabelKeepsValueAndUnitSeparate() {
        assertEquals("8.00 MiB", binaryBytesLabel(8 * 1024 * 1024L))
        assertEquals("4.69 GiB", binaryBytesLabel(1200 * 4 * 1024 * 1024L))
        assertEquals("0 B", bytesLabel(-1))
        assertEquals("0 B", bytesLabel(0))
        assertEquals("1023 B", bytesLabel(1023))
        assertEquals("1.00 KB", bytesLabel(1024))
        assertEquals("8.00 EB", bytesLabel(Long.MAX_VALUE))
    }
}
