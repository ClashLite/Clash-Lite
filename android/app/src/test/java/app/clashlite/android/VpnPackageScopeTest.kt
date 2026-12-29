package app.clashlite.android

import app.clashlite.pages.AppScope
import app.clashlite.pages.CaptureMode
import org.junit.Assert.*
import org.junit.Test

class VpnPackageScopeTest {
    private val owner = "app.clashlite.android"
    private val samples = listOf("qa.alpha", "qa.beta", "qa.delta", "qa.other")
    private fun names(mask: Int) = samples.filterIndexed { i, _ -> mask and (1 shl i) != 0 }.toSet()

    @Test fun allInstallationsAndSelectionsAgreeAcrossComposeAndTheVpnBuilder() {
        // 16 installation states x 16 selected sets x 3 modes. The fake
        // builder only records calls and never connects or changes a device.
        for (installed in 0..15) for (selected in 0..15) for (mode in CaptureMode.entries) {
            val available = names(installed)
            val chosen = names(selected)
            val ui = AppScope(mode, chosen)
            val allow = linkedSetOf<String>()
            val deny = linkedSetOf<String>()
            val arguments = arrayOf<String?>(owner, null, "", *chosen.toTypedArray(), *chosen.toTypedArray())
            val ok = VpnPackageScope.apply(owner, mode != CaptureMode.All, mode == CaptureMode.Include, arguments) { app, include ->
                if (app != owner && app !in available) false
                else {
                    assertTrue((if (include) allow else deny).add(app))
                    true
                }
            }
            assertEquals(mode != CaptureMode.Include || chosen.any { it in available }, ok)
            if (mode == CaptureMode.Include) assertTrue(deny.isEmpty()) else {
                assertTrue(owner in deny)
                assertTrue(allow.isEmpty())
            }
            assertFalse(owner in allow)
            if (ok) for (app in available) {
                val receives = if (allow.isNotEmpty()) app in allow else app !in deny
                assertEquals(ui.captures(app), receives)
            }
        }
    }

    @Test fun emptyOrRemovedIncludeNeverEstablishesAnUnrestrictedVpn() {
        assertFalse(VpnPackageScope.apply(owner, true, true, null) { _, _ -> fail(); true })
        val request = arrayOf("qa.a", owner, "qa.a")
        assertFalse(VpnPackageScope.apply(owner, true, true, request) { _, _ -> false })
        assertTrue(VpnPackageScope.apply(owner, true, true, request) { name, _ -> name == "qa.a" })
    }

    @Test fun builderRefusalAndOwnerFailureAbortInsteadOfBeingTreatedAsRemoved() {
        assertThrows(IllegalStateException::class.java) {
            VpnPackageScope.apply(owner, true, false, arrayOf("qa.alpha")) { _, _ -> false }
        }
        assertThrows(SecurityException::class.java) {
            VpnPackageScope.apply(owner, true, true, arrayOf("qa.alpha", "qa.beta")) { name, _ ->
                if (name == "qa.beta") throw SecurityException()
                true
            }
        }
    }
}
