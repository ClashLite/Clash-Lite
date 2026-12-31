package app.clashlite.android;

/** Keep Android link properties and the core on the same address families. */
final class VpnAddresses {
    static final String V4 = "172.19.0.1";
    static final String V6 = "fdfe:dcba:9876::1";
    static final int V4_PREFIX = 30;
    static final int V6_PREFIX = 126;

    private VpnAddresses() {}

    interface Entry {
        void add(String value, int prefix);
    }

    static boolean configure(boolean ipv6, Entry address, Entry route) {
        address.add(V4, V4_PREFIX);
        route.add("0.0.0.0", 0);
        // VpnService blocks a family with no address, route or DNS server.
        // Never allowFamily(AF_INET6) here: that would bypass the VPN.
        if (!ipv6) return false;
        try {
            address.add(V6, V6_PREFIX);
        } catch (IllegalArgumentException unsupported) {
            return false;
        }
        // Fail before establish() if the address was accepted but its route was not.
        route.add("::", 0);
        return true;
    }
}
