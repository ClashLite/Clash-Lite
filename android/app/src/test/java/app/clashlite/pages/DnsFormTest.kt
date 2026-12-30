package app.clashlite.pages

import app.clashlite.android.Overview
import org.junit.Assert.*
import org.junit.Test

class DnsFormTest {
    private val automatic = DnsForm(Long.MAX_VALUE, false, "", "", "", true, "")

    @Test fun advancedServersStaySeparateFromInterfaceAndListenerSettings() {
        val options = ResolverOptions(bootstrap = "127.0.0.1", proxy = "127.0.0.2", direct = "127.0.0.3",
            respect = true, geo = true, country = "jp", networks = "198.51.100.0/24", domains = "+.qa.test")
        val payload = options.fields()
        assertEquals("JP", payload["country"])
        assertEquals(true, payload["respect_rules"])
        assertEquals("127.0.0.2", payload["proxy"])
        assertEquals("127.0.0.3", payload["direct"])
        assertEquals(setOf("bootstrap", "proxy", "direct", "respect_rules", "fake_range", "geoip",
            "country", "cidr", "domains"), payload.keys)
        val current = automatic.copy(custom = true, primary = "system", fallback = "127.0.0.1", options = options)
        assertFalse(current.canApply(current))
        assertTrue(current.copy(options = ResolverOptions()).canApply(current))
        assertFalse(current.copy(options = options.copy(proxy = " ")).canApply(current))
        assertFalse(current.copy(options = options.copy(range = "")).canApply(current))
        assertTrue(current.copy(options = options.copy(range = ""), fakeIp = false).canApply(current))
        assertFalse(current.copy(options = options.copy(country = "")).canApply(current))
        val withoutFallback = current.copy(fallback = "", options = options.copy(country = ""))
        assertTrue(withoutFallback.canApply(current))
        assertEquals("CN", withoutFallback.options?.fields()?.get("country"))
    }

    @Test fun tunnelSummaryUsesSameCaptureModeAsAppRules() {
        assertEquals(CaptureMode.All, CaptureMode.from(false, true))
        assertEquals(CaptureMode.All, CaptureMode.from(false, false))
        assertEquals(CaptureMode.Include, CaptureMode.from(true, true))
        assertEquals(CaptureMode.Exclude, CaptureMode.from(true, false))
    }

    @Test fun unchangedIncompleteAndStaleFormsCannotReplaceTheSavedResolvers() {
        assertFalse(automatic.canApply(automatic))
        assertFalse(automatic.copy(custom = true, primary = "  ").canApply(automatic))
        val custom = automatic.copy(custom = true, primary = "tcp://127.0.0.1:19284")
        assertTrue(custom.canApply(automatic))
        assertTrue(automatic.canApply(custom))
        assertFalse(custom.copy(revision = 2L).canApply(automatic))
        assertFalse(custom.copy(primary = "192.0.2.1", custom = false).canApply(automatic))
    }

    @Test fun allThreeModesUseOneCommandAndHiddenDraftDoesNotReachTheRuntime() {
        assertEquals(DnsMode.Custom, DnsMode.of(custom = true, secure = true))
        val custom = automatic.copy(primary = "https://dns.test/private", policy = "bad draft", custom = true)
        assertEquals(DnsMode.Custom, custom.mode)
        val encrypted = custom.withMode(DnsMode.Encrypted)
        assertTrue(encrypted.canApply(custom))
        assertTrue(encrypted.canApply(automatic))
        assertTrue(automatic.canApply(encrypted))
        assertFalse(encrypted.canApply(encrypted))
        assertEquals(custom, encrypted.withMode(DnsMode.Custom))
        val disabled = encrypted.arguments().toMap()
        assertEquals(true, disabled["secure"])
        assertEquals(false, disabled["custom"])
        assertEquals("", disabled["nameserver"])
        assertFalse(disabled.containsKey("policy"))
        assertFalse(disabled.containsKey("advanced"))
        assertFalse(automatic.copy(revision = 0L).canApply(encrypted))
        assertEquals(false, automatic.arguments().toMap()["secure"])
    }

    @Test fun ruleEditorPreservesQueriesAndDoesNotSmuggleExtraRows() {
        val list = dnsPolicies(" ;+.corp=127.0.0.1,127.0.0.2;\r\n geosite:cn=https://dns.test/q?key=a=b; ")
        assertEquals(2, list.size)
        assertEquals(list, list.map { DnsRule.read(it).line() })
        assertTrue(DnsRule.read(list.last()).single)
        assertFalse(DnsRule("*.test=bad", "system").single)
        assertFalse(DnsRule("*.test", "system;+.extra=system").single)
        assertFalse(DnsRule("*.test", "system\n+.extra=system").single)
        assertFalse(DnsRule.read("+.test").single)
        assertEquals(64, dnsPolicies("+.test=system;".repeat(64)).size)
    }

    @Test fun onlyTheActualRunningListenerCanBeCopied() {
        val view = Overview(phase = "running", port = 4567, savedPort = 4566)
        assertEquals("127.0.0.1:4567", view.activeListeners().single().address)
        assertTrue(view.copy(port = 0).activeListeners().isEmpty())
        assertTrue(view.copy(port = 65536).activeListeners().isEmpty())
        val mixed = view.copy(listeners = "混合 127.0.0.1:4567 · HTTP 127.0.0.1:6789 · SOCKS 127.0.0.1:3456")
        assertEquals(listOf(4567,6789,3456),mixed.activeListeners().map { it.port })
        assertTrue(mixed.copy(phase = "starting").activeListeners().isEmpty())
        assertTrue(mixed.copy(phase = "idle").activeListeners().isEmpty())
        val socks = view.copy(port = 0, listeners = "SOCKS 127.0.0.1:3456 · HTTP 0.0.0.0:8000")
        assertEquals("127.0.0.1:3456",socks.activeListeners().single().address)
    }

    @Test fun policyAndFilterSurviveSwitchingBetweenFakeAndRealIp() {
        val original = automatic.copy(custom = true, primary = "192.0.2.1", fallback = "192.0.2.2",
            policy = "+.corp.test=192.0.2.3\ngeosite:cn=192.0.2.4", filter = "+.local, *.lan")
        val real = original.copy(fakeIp = false)
        assertTrue(real.canApply(original))
        val fields = real.arguments().toMap()
        assertEquals(8, fields.size)
        assertEquals(false, fields["secure"])
        assertEquals(Long.MAX_VALUE, fields["revision"])
        assertEquals(original.primary, fields["nameserver"])
        assertEquals(original.fallback, fields["fallback"])
        assertEquals(original.policy, fields["policy"])
        assertEquals(false, fields["fake_ip"])
        assertEquals(original.filter, fields["fake_ip_filter"])
        assertEquals(original, real.copy(fakeIp = true))
    }
}
