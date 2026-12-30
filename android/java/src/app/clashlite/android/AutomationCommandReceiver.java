package app.clashlite.android;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.net.VpnService;

/**
 * Broadcast receiver for external automation tools (Tasker, MacroDroid, adb).
 * Protected by {@code app.clashlite.android.permission.AUTOMATION}.
 */
public final class AutomationCommandReceiver extends BroadcastReceiver {
    public static final String ACTION_CONNECT = "app.clashlite.android.action.CONNECT";
    public static final String ACTION_DISCONNECT = "app.clashlite.android.action.DISCONNECT";
    public static final String ACTION_RECONNECT = "app.clashlite.android.action.RECONNECT";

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
        // Only the shared service knows the current core, port and app policy.
        // Replaying an old Builder configuration can route into a dead port.
        if (!NativeBridge.connectVpn(reconnect)) {
            openApp(context);
        }
    }

    private static void openApp(Context context) {
        Intent launch = context.getPackageManager().getLaunchIntentForPackage(context.getPackageName());
        if (launch != null) {
            launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
            context.startActivity(launch);
        }
    }
}
