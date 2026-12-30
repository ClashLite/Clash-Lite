package app.clashlite.android;

import java.util.LinkedHashSet;

/** Translate a persisted app scope into one Android Builder policy.
 * The installer returns false only for packages the system no longer knows.
 * Permission and builder errors must propagate so establish() is never called. */
final class VpnPackageScope {
    private final String self;
    final boolean enabled;
    private final boolean include;
    private final LinkedHashSet<String> selected = new LinkedHashSet<>();

    VpnPackageScope(String self, boolean enabled, boolean whitelist, String[] packages) {
        this.self = self;
        this.enabled = enabled;
        this.include = enabled && whitelist;
        if (enabled && packages != null) {
            for (String name : packages) {
                if (name != null && !name.isEmpty() && !self.equals(name)) selected.add(name);
            }
        }
    }

    boolean watchesPackages() {
        return !selected.isEmpty();
    }

    // An in-place update keeps the UID. A real uninstall/reinstall may not.
    boolean affectedBy(String name, boolean replacing) {
        return !replacing && selected.contains(name);
    }

    interface Installer {
        boolean install(String name, boolean allow);
    }

    boolean apply(Installer installer) {
        // Never mix addAllowedApplication and addDisallowedApplication.
        if (!include && !installer.install(self, false)) {
            throw new IllegalStateException("VPN owner unavailable");
        }
        boolean matched = false;
        for (String name : selected) {
            if (installer.install(name, include)) matched = true;
        }
        // An empty Android allowlist would capture the entire device.
        return !include || matched;
    }
}
