package app.clashlite.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VpnAddressesTest {
    @Test fun ipv4OnlyDoesNotExposeAnIpv6AddressOrRoute() {
        val entries = mutableListOf<String>()
        val enabled = VpnAddresses.configure(false,
            { ip, prefix -> entries.add("address $ip/$prefix") },
            { ip, prefix -> entries.add("route $ip/$prefix") })
        assertFalse(enabled)
        assertEquals(listOf("address 172.19.0.1/30", "route 0.0.0.0/0"), entries)
    }

    @Test fun dualStackInstallsBothRoutesAndMatchesTheTunnel() {
        val entries = mutableListOf<String>()
        val enabled = VpnAddresses.configure(true,
            { ip, prefix -> entries.add("address $ip/$prefix") },
            { ip, prefix -> entries.add("route $ip/$prefix") })
        assertTrue(enabled)
        assertEquals(listOf("address 172.19.0.1/30", "route 0.0.0.0/0",
            "address fdfe:dcba:9876::1/126", "route ::/0"), entries)
    }

    @Test fun unsupportedV6DoesNotLeaveAnOrphanDefaultRoute() {
        val routes = mutableListOf<String>()
        val enabled = VpnAddresses.configure(true,
            { ip, _ -> if (ip.contains(':')) throw IllegalArgumentException() },
            { ip, prefix -> routes.add("$ip/$prefix") })
        assertFalse(enabled)
        assertEquals(listOf("0.0.0.0/0"), routes)
    }

    @Test(expected = IllegalArgumentException::class)
    fun invalidRouteFailsBeforeEstablishingHalfADualStackTunnel() {
        VpnAddresses.configure(true, { _, _ -> },
            { ip, _ -> if (ip == "::") throw IllegalArgumentException() })
    }
}
