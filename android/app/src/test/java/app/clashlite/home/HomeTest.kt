package app.clashlite.home

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.unit.dp
import app.clashlite.ui.flagResource
import app.clashlite.ui.flaggedNodeLabel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HomeTest {
    @Test fun firstConnectionOffersChoiceOnlyOnAnAvailableNetworkUntilDecided() {
        for (connected in listOf(false, true)) for (online in listOf(false, true)) {
            assertEquals(connected && online, offerExitLookup(connected, online, false))
            assertFalse(offerExitLookup(connected, online, true))
        }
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

    @Test fun nodeStripFollowsTheDarkCanvasWithoutChangingLightAccents() {
        val dark = darkColorScheme(background = Color(0xff0c121e))
        assertTrue(dark.homeNodeFill.luminance() in (dark.background.luminance() * .55f)..(dark.background.luminance() * .94f))
        assertEquals(dark.homeNodeFill, dark.copy(primaryContainer = Color.Magenta).homeNodeFill)
        val light = lightColorScheme(primaryContainer = Color(0xffdeebff))
        assertEquals(light.primaryContainer, light.homeNodeFill)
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
