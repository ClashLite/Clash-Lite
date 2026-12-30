package app.clashlite.android;

import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.content.ComponentName;
import android.content.Context;
import android.content.pm.PackageManager;

import java.util.Locale;

/** Resources shared by the VPN notification and the opt-in boot reminder.
 * The service process does not use the Compose activity's configuration. */
final class VpnNotice {
    private static volatile Boolean uiChinese;
    private static volatile int cachedIcon;
    private VpnNotice() {}

    static void bindLanguage(boolean chinese) {
        uiChinese = chinese;
    }

    static boolean chinese(Context context) {
        Boolean current = uiChinese;
        if (current != null) return current;
        // After reboot the renderer has not bound yet. Read the last saved
        // appearance preference without initializing Compose or Concord.
        int language = context.getSharedPreferences("appearance", Context.MODE_PRIVATE).getInt("language", 0);
        return NoticePolicy.useChinese(language, Locale.getDefault().getLanguage());
    }

    static int icon(Context context) {
        if (cachedIcon != 0) return cachedIcon;
        int icon = 0;
        try {
            ComponentName tile = new ComponentName(context, ClashLiteTileService.class);
            icon = context.getPackageManager().getServiceInfo(tile, PackageManager.MATCH_DISABLED_COMPONENTS).getIconResource();
        } catch (PackageManager.NameNotFoundException | SecurityException ignored) {
            // Use the application icon on devices without quick settings.
        }
        if (icon == 0) icon = context.getApplicationInfo().icon;
        cachedIcon = icon == 0 ? android.R.drawable.stat_sys_warning : icon;
        return cachedIcon;
    }

    static boolean canNotify(NotificationManager manager, String channelId) {
        try {
            if (manager == null || !manager.areNotificationsEnabled()) return false;
            NotificationChannel channel = manager.getNotificationChannel(channelId);
            return channel == null || channel.getImportance() != NotificationManager.IMPORTANCE_NONE;
        } catch (RuntimeException ignored) {
            return false;
        }
    }
}
