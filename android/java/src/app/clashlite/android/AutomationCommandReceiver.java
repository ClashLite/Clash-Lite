package app.clashlite.android;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.net.VpnService;
import java.util.Arrays;
import java.util.HashSet;
import java.util.Set;

/**
 * Broadcast receiver for external automation tools (Tasker, MacroDroid, adb).
 * Protected by {@code app.clashlite.android.permission.AUTOMATION}.
 */
public final class AutomationCommandReceiver extends BroadcastReceiver {
    public static final String ACTION_CONNECT = "app.clashlite.android.action.CONNECT";
    public static final String ACTION_DISCONNECT = "app.clashlite.android.action.DISCONNECT";
    public static final String ACTION_RECONNECT = "app.clashlite.android.action.RECONNECT";

    static final String KEY_LAST_PORT = "last_port";
    static final String KEY_LAST_MTU = "last_mtu";
    static final String KEY_LAST_PER_APP_ENABLE = "last_per_app_enable";
    static final String KEY_LAST_PER_APP_WHITELIST = "last_per_app_whitelist";
    static final String KEY_LAST_PER_APP_PACKAGES = "last_per_app_packages";

    @Override
    public void onReceive(Context context, Intent intent) {
        if (intent == null) {
            return;
        }
        String action = intent.getAction();
        if (action == null) {
            return;
        }
        Context app = context.getApplicationContext();
        try {
            if (ACTION_DISCONNECT.equals(action)) {
                ClashLiteVpnService.dispatchStop(app);
                return;
            }
            if (ACTION_CONNECT.equals(action) || ACTION_RECONNECT.equals(action)) {
                handleConnectOrReconnect(app, ACTION_RECONNECT.equals(action));
            }
        } catch (Throwable ignored) {
            // Never crash during external broadcast delivery.
        }
    }

    private static void handleConnectOrReconnect(Context context, boolean reconnect) {
        if (VpnService.prepare(context) != null) {
            openApp(context);
            return;
        }
        SharedPreferences prefs = context.getSharedPreferences(
                BootCompletedReceiver.PREFS_NAME, Context.MODE_PRIVATE);
        int port = prefs.getInt(KEY_LAST_PORT, 0);
        if (port <= 0 || port > 65535) {
            openApp(context);
            return;
        }
        if (reconnect && ClashLiteVpnService.isRunning()) {
            ClashLiteVpnService.dispatchStop(context);
        }
        int mtu = prefs.getInt(KEY_LAST_MTU, 1500);
        boolean perAppEnable = prefs.getBoolean(KEY_LAST_PER_APP_ENABLE, false);
        boolean perAppWhitelist = prefs.getBoolean(KEY_LAST_PER_APP_WHITELIST, false);
        Set<String> pkgSet = prefs.getStringSet(KEY_LAST_PER_APP_PACKAGES, new HashSet<>());
        String[] packages = pkgSet != null ? pkgSet.toArray(new String[0]) : new String[0];
        Arrays.sort(packages);
        ClashLiteVpnService.dispatchStart(
                context, port, mtu, perAppEnable, perAppWhitelist, packages);
    }

    private static void openApp(Context context) {
        Intent launch = context.getPackageManager().getLaunchIntentForPackage(context.getPackageName());
        if (launch != null) {
            launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
            context.startActivity(launch);
        }
    }
}
