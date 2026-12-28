package app.clashlite.android;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.net.VpnService;

/**
 * Handles device boot completion. Because Android 10+ restricts starting UI
 * activities from background receivers and Clash Lite's Concord core runs in
 * the main process, this receiver posts a quick-resume notification when
 * auto-connect on boot is enabled so traffic is never black-holed.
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
            if (!prefs.getBoolean(KEY_AUTO_CONNECT_BOOT, false)) {
                return;
            }
            if (VpnService.prepare(app) != null) {
                return;
            }
            if (ClashLiteVpnService.isRunning() || !canNotify(app)) {
                return;
            }
            postResumeNotification(app);
        } catch (Throwable ignored) {
            // Never crash during boot broadcast delivery.
        }
    }

    static boolean canNotify(Context context) {
        NotificationManager nm = context.getSystemService(NotificationManager.class);
        if (nm == null || !nm.areNotificationsEnabled()) return false;
        NotificationChannel channel = nm.getNotificationChannel(CHANNEL_ID);
        return channel == null || channel.getImportance() != NotificationManager.IMPORTANCE_NONE;
    }

    private static void postResumeNotification(Context context) {
        NotificationManager nm =
                (NotificationManager) context.getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm == null) {
            return;
        }
        NotificationChannel channel = new NotificationChannel(
                CHANNEL_ID, "Clash Lite Startup", NotificationManager.IMPORTANCE_LOW);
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
        int smallIcon = context.getResources().getIdentifier("ic_qs_tile", "drawable", context.getPackageName());
        if (smallIcon == 0) {
            smallIcon = context.getApplicationInfo().icon != 0
                    ? context.getApplicationInfo().icon
                    : android.R.drawable.stat_sys_warning;
        }
        Notification n = new Notification.Builder(context, CHANNEL_ID)
                .setContentTitle("Clash Lite")
                .setContentText("zh".equals(java.util.Locale.getDefault().getLanguage())
                        ? "打开应用以恢复 VPN 连接" : "Open the app to reconnect your VPN")
                .setSmallIcon(smallIcon)
                .setAutoCancel(true)
                .setContentIntent(pi)
                .build();
        nm.notify(NOTIFICATION_ID, n);
    }
}
