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
            val ok = VpnPackageScope(owner, mode != CaptureMode.All, mode == CaptureMode.Include, arguments).apply { app, include ->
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
        assertFalse(VpnPackageScope(owner, true, true, null).apply { _, _ -> fail(); true })
        val request = arrayOf("qa.a", owner, "qa.a")
        assertFalse(VpnPackageScope(owner, true, true, request).apply { _, _ -> false })
        assertTrue(VpnPackageScope(owner, true, true, request).apply { name, _ -> name == "qa.a" })
    }

    @Test fun builderRefusalAndOwnerFailureAbortInsteadOfBeingTreatedAsRemoved() {
        assertThrows(IllegalStateException::class.java) {
            VpnPackageScope(owner, true, false, arrayOf("qa.alpha")).apply { _, _ -> false }
        }
        assertThrows(SecurityException::class.java) {
            VpnPackageScope(owner, true, true, arrayOf("qa.alpha", "qa.beta")).apply { name, _ ->
                if (name == "qa.beta") throw SecurityException()
                true
            }
        }
    }

    @Test fun onlyRealChangesInTheSelectedScopeRequireANewTunnel() {
        for (mode in CaptureMode.entries) {
            val selection = arrayOf(owner, "qa.alpha", "qa.alpha", "qa.beta", "", null)
            val scope = VpnPackageScope(owner, mode != CaptureMode.All, mode == CaptureMode.Include, selection)
            selection.fill("unrelated")
            assertEquals(mode != CaptureMode.All, scope.watchesPackages())
            for (name in listOf(null, "", owner, "qa.alpha.extra", "unrelated", "QA.BETA")) {
                assertFalse(scope.affectedBy(name, false))
            }
            for (name in listOf("qa.alpha", "qa.beta")) {
                assertFalse(scope.affectedBy(name, true))
                assertEquals(mode != CaptureMode.All, scope.affectedBy(name, false))
            }
        }
        assertFalse(VpnPackageScope(owner, true, false, arrayOf(owner, null)).watchesPackages())
    }

    @Test fun rebuildingDropsStaleUidsAndReinstallUsesTheNewUidInBothModes() {
        for (include in listOf(true, false)) {
            val scope = VpnPackageScope(owner, true, include, arrayOf("qa.a", "qa.b"))
            val installed = mutableMapOf(owner to 10100, "qa.a" to 10101, "qa.b" to 10102)
            fun rebuild(vararg expected: Int) {
                val actual = linkedSetOf<Int>()
                val ok = scope.apply { name, allow ->
                    assertEquals(include, allow)
                    installed[name]?.let { actual.add(it); true } ?: false
                }
                assertEquals(!include || expected.isNotEmpty(), ok)
                assertEquals(expected.toSet() + (if (include) emptySet() else setOf(10100)), actual)
            }
            rebuild(10101, 10102)
            installed.remove("qa.b")
            installed["qa.unrelated"] = 10102
            rebuild(10101)
            installed["qa.b"] = 10103
            rebuild(10101, 10103)
            installed["qa.b"] = 10101 // shared UID
            rebuild(10101)
            installed.remove("qa.a")
            rebuild(10101)
            installed.remove("qa.b")
            rebuild()
        }
    }
}
