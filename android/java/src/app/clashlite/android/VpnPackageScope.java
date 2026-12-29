package app.clashlite.android;

import java.util.Arrays;
import java.util.LinkedHashSet;

/** Translate a persisted app scope into one Android Builder policy.
 * The installer returns false only for packages the system no longer knows.
 * Permission and builder errors must propagate so establish() is never called. */
final class VpnPackageScope {
    private VpnPackageScope() {}

    interface Installer {
        boolean install(String name, boolean allow);
    }

    static boolean apply(String self, boolean enabled, boolean whitelist,
            String[] packages, Installer installer) {
        boolean include = enabled && whitelist;
        // Never mix addAllowedApplication and addDisallowedApplication.
        if (!include && !installer.install(self, false)) {
            throw new IllegalStateException("VPN owner unavailable");
        }
        if (!enabled || packages == null) return !include;
        boolean matched = false;
        for (String name : new LinkedHashSet<>(Arrays.asList(packages))) {
            if (name == null || name.isEmpty() || self.equals(name)) continue;
            if (installer.install(name, include)) matched = true;
        }
        // An empty Android allowlist would capture the entire device.
        return !include || matched;
    }
}
