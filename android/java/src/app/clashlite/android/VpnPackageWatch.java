package app.clashlite.android;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.LauncherApps;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Handler;
import android.os.UserHandle;
import java.util.HashMap;
import java.util.Map;

/** A Builder resolves names once. Rebuild only if a selected package changes UID.
 * All notifications and teardown run on the service main thread. */
final class VpnPackageWatch extends BroadcastReceiver {
    private final Context context;
    private final VpnPackageScope scope;
    private final Handler main;
    private final Runnable rebuild;
    private final Map<String, Integer> installed = new HashMap<>();
    private LauncherApps launcher;
    private boolean active;

    VpnPackageWatch(Context context, VpnPackageScope scope, Handler main, Runnable rebuild) {
        this.context = context;
        this.scope = scope;
        this.main = main;
        this.rebuild = rebuild;
    }

    void resolve(String name) throws PackageManager.NameNotFoundException {
        // Some ROMs accept missing packages in Builder. Keep those names out of the UID snapshot.
        int uid = context.getPackageManager().getApplicationInfo(name, 0).uid;
        installed.put(name, uid);
    }

    void start() {
        if (!scope.watchesPackages()) return;
        IntentFilter filter = new IntentFilter(Intent.ACTION_PACKAGE_ADDED);
        filter.addAction(Intent.ACTION_PACKAGE_REMOVED);
        filter.addAction(Intent.ACTION_PACKAGE_CHANGED);
        filter.addDataScheme("package");
        if (Build.VERSION.SDK_INT >= 33) {
            context.registerReceiver(this, filter, Context.RECEIVER_NOT_EXPORTED);
        } else {
            // Only protected package broadcasts are registered.
            context.registerReceiver(this, filter);
        }
        active = true;
        // Some systems omit PACKAGE_ADDED after a fresh install. Use the same
        // profile-scoped launcher service as the app list, without periodic scans.
        try {
            LauncherApps service = context.getSystemService(LauncherApps.class);
            if (service != null) {
                service.registerCallback(callback, main);
                launcher = service;
            }
        } catch (RuntimeException ignored) {
            // Package broadcasts still work when a managed profile restricts launcher access.
        }
    }

    void close() {
        if (!active) return;
        active = false;
        context.unregisterReceiver(this);
        if (launcher != null) {
            try {
                launcher.unregisterCallback(callback);
            } catch (RuntimeException ignored) {
                // A dead launcher service must not interrupt tunnel teardown.
            }
            launcher = null;
        }
    }

    @Override public void onReceive(Context ignored, Intent event) {
        if (event.getData() != null) {
            check(event.getData().getSchemeSpecificPart(), event.getBooleanExtra(Intent.EXTRA_REPLACING, false));
        }
    }

    private void check(String name, boolean replacing) {
        if (!active || !scope.affectedBy(name, replacing)) return;
        int uid;
        try {
            uid = context.getPackageManager().getApplicationInfo(name, 0).uid;
        } catch (PackageManager.NameNotFoundException | SecurityException ignored) {
            uid = -1;
        }
        if (installed.getOrDefault(name, -1) != uid) rebuild.run();
    }

    private final LauncherApps.Callback callback = new LauncherApps.Callback() {
        private void changed(String name, UserHandle user) {
            if (android.os.Process.myUserHandle().equals(user)) check(name, false);
        }
        @Override public void onPackageAdded(String name, UserHandle user) { changed(name, user); }
        @Override public void onPackageRemoved(String name, UserHandle user) { changed(name, user); }
        @Override public void onPackageChanged(String name, UserHandle user) { changed(name, user); }
        @Override public void onPackagesAvailable(String[] names, UserHandle user, boolean replacing) {
            if (!replacing) for (String name : names) changed(name, user);
        }
        @Override public void onPackagesUnavailable(String[] names, UserHandle user, boolean replacing) {
            if (!replacing) for (String name : names) changed(name, user);
        }
    };
}
