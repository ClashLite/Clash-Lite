package app.clashlite.android;

import android.app.AppOpsManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.os.Process;

/**
 * Reminds opted-in users to reconnect from the app. Receiving the boot
 * broadcast does not start the Rust runtime, a VPN, or the UI.
 */
public final class BootCompletedReceiver extends BroadcastReceiver {
    static final String PREFS_NAME = "clashlite_vpn";
    static final String KEY_AUTO_CONNECT_BOOT = "auto_connect_boot";
    private static final String CHANNEL_ID = "clashlite_boot";
    private static final int NOTIFICATION_ID = 1002;

    @Override
    public void onReceive(Context context, Intent intent) {
        if (intent == null) {
            return;
        }
        String action = intent.getAction();
        if (!Intent.ACTION_BOOT_COMPLETED.equals(action)
                && !Intent.ACTION_LOCKED_BOOT_COMPLETED.equals(action)) {
            return;
        }
        try {
            Context app = context.getApplicationContext();
            SharedPreferences prefs = app.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE);
            boolean optedIn = prefs.getBoolean(KEY_AUTO_CONNECT_BOOT, false);
            if (optedIn && NoticePolicy.mayRemind(optedIn, hasConsent(app),
                    ClashLiteVpnService.isRunning(), canNotify(app))) {
                postResumeNotification(app);
            }
        } catch (Throwable ignored) {
            // Never crash during boot broadcast delivery.
        }
    }

    // Android can redeliver BOOT_COMPLETED on app launch. VpnService.prepare()
    // may take over an existing VPN, so only check our own grant for a reminder.
    @SuppressWarnings("deprecation")
    private static boolean hasConsent(Context app) {
        AppOpsManager ops = app.getSystemService(AppOpsManager.class);
        return ops != null && ops.checkOpNoThrow("android:activate_vpn", Process.myUid(),
                app.getPackageName()) == AppOpsManager.MODE_ALLOWED;
    }

    static void clearReminder(Context context) {
        try {
            NotificationManager manager = context.getSystemService(NotificationManager.class);
            if (manager != null) manager.cancel(NOTIFICATION_ID);
        } catch (RuntimeException ignored) {
            // Notification availability must not affect the running tunnel.
        }
    }

    static boolean canNotify(Context context) {
        return VpnNotice.canNotify(context.getSystemService(NotificationManager.class), CHANNEL_ID);
    }

    private static void postResumeNotification(Context context) {
        NotificationManager nm =
                (NotificationManager) context.getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm == null) {
            return;
        }
        NotificationChannel channel = new NotificationChannel(
                CHANNEL_ID, VpnNotice.chinese(context) ? "Clash Lite 开机提醒" : "Clash Lite Startup", NotificationManager.IMPORTANCE_LOW);
        channel.setShowBadge(false);
        nm.createNotificationChannel(channel);
        Intent launch = context.getPackageManager().getLaunchIntentForPackage(context.getPackageName());
        if (launch == null) {
            return;
        }
        launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        PendingIntent pi = PendingIntent.getActivity(
                context,
                2,
                launch,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
        int smallIcon = VpnNotice.icon(context);
        Notification n = new Notification.Builder(context, CHANNEL_ID)
                .setContentTitle("Clash Lite")
                .setContentText(VpnNotice.chinese(context)
                        ? "打开应用以恢复 VPN 连接" : "Open the app to reconnect your VPN")
                .setSmallIcon(smallIcon)
                .setAutoCancel(true)
                .setContentIntent(pi)
                .build();
        nm.notify(NOTIFICATION_ID, n);
    }
}
