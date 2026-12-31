package app.clashlite.android;

import android.Manifest;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.job.JobInfo;
import android.app.job.JobParameters;
import android.app.job.JobScheduler;
import android.app.job.JobService;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;

import java.util.concurrent.TimeUnit;

/** Release only. The live Rust manager owns its three-hour timer. When :vpn
 * is reclaimed a network-constrained job can query the same metadata without
 * opening the activity, starting a VPN or resuming a download. */
public final class UpdateJobService extends JobService {
    private static final int ID = 1003;
    private static final String CHANNEL = "clashlite_updates";
    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    // All changes below are serialized with CoreService lifecycle callbacks.
    private static boolean foreground;
    private static boolean resident;
    private Thread pending;

    private static SharedPreferences settings(Context context) {
        return context.getSharedPreferences(CHANNEL, MODE_PRIVATE);
    }

    static void visible(Context context, boolean visible) {
        foreground = visible;
        if (visible) clear(context);
    }

    static void changed(Context context, boolean enabled, boolean preview, String version) {
        if (!"app.clashlite".equals(context.getPackageName())) return;
        MAIN.post(() -> {
            resident = true;
            SharedPreferences prefs = settings(context);
            if (!enabled || preview != prefs.getBoolean("preview", false)) clear(context);
            prefs.edit().putBoolean("auto", enabled).putBoolean("preview", preview).apply();
            schedule(context, enabled);
            offer(context, version);
        });
    }

    private static void schedule(Context context, boolean enabled) {
        try {
            JobScheduler scheduler = context.getSystemService(JobScheduler.class);
            if (scheduler == null || (scheduler.getPendingJob(ID) != null) == enabled) return;
            if (enabled) {
                scheduler.schedule(new JobInfo.Builder(ID, new ComponentName(context, UpdateJobService.class))
                        .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                        .setPeriodic(TimeUnit.HOURS.toMillis(3))
                        .setPersisted(true).build());
            } else {
                scheduler.cancel(ID);
            }
        } catch (RuntimeException ignored) {
            // OEM scheduler restrictions do not disable the manager's foreground checks.
        }
    }

    @Override public boolean onStartJob(JobParameters params) {
        SharedPreferences prefs = settings(this);
        if (resident || foreground || pending != null || !prefs.getBoolean("auto", false)
                || !VpnNotice.canNotify(getSystemService(NotificationManager.class), CHANNEL)) return false;
        boolean preview = prefs.getBoolean("preview", false);
        pending = new Thread(() -> {
            Thread owner = Thread.currentThread();
            String version = query(preview);
            MAIN.post(() -> {
                if (pending != owner) return;
                pending = null;
                if (!resident && !foreground && preview == prefs.getBoolean("preview", false)) {
                    offer(this, version);
                }
                jobFinished(params, false);
            });
        }, "ClashLite-update");
        pending.start();
        return true;
    }

    private String query(boolean preview) {
        try {
            System.loadLibrary("clashlite_android_ffi");
            return NativeBridge.nativeBackgroundUpdate(getCacheDir().getPath(), preview);
        } catch (RuntimeException | LinkageError ignored) {
            return null;
        }
    }

    @Override public boolean onStopJob(JobParameters params) {
        // A bounded native HTTP call may finish after cancellation. Discard its result.
        if (pending != null) pending.interrupt();
        pending = null;
        return false;
    }

    private static void clear(Context context) {
        try {
            NotificationManager manager = context.getSystemService(NotificationManager.class);
            if (manager != null) manager.cancel(ID);
        } catch (RuntimeException ignored) { }
    }

    private static void offer(Context context, String version) {
        if (version == null || version.isEmpty()) return;
        SharedPreferences prefs = settings(context);
        NotificationManager manager = context.getSystemService(NotificationManager.class);
        NoticePolicy.Update action = NoticePolicy.offer(prefs.getBoolean("auto", false), foreground,
                VpnNotice.canNotify(manager, CHANNEL), version, prefs.getString("seen", ""));
        if (action == NoticePolicy.Update.SKIP) return;
        if (action == NoticePolicy.Update.POST && !post(context, manager, version)) return;
        prefs.edit().putString("seen", version).apply();
    }

    private static boolean post(Context context, NotificationManager manager, String version) {
        if (Build.VERSION.SDK_INT >= 33 && context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                != PackageManager.PERMISSION_GRANTED) return false;
        try {
            Intent launch = context.getPackageManager().getLaunchIntentForPackage(context.getPackageName());
            if (launch == null) return false;
            launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
            PendingIntent open = PendingIntent.getActivity(context, ID, launch,
                    PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
            boolean zh = VpnNotice.chinese(context);
            manager.createNotificationChannel(new NotificationChannel(CHANNEL,
                    zh ? "版本更新" : "App updates", NotificationManager.IMPORTANCE_DEFAULT));
            manager.notify(ID, new Notification.Builder(context, CHANNEL)
                    .setSmallIcon(VpnNotice.icon(context))
                    .setContentTitle(zh ? "发现新版本 ClashLite " + version : "ClashLite " + version + " is available")
                    .setContentText(zh ? "点击查看更新内容" : "Tap to review the update")
                    .setContentIntent(open).setAutoCancel(true).setOnlyAlertOnce(true).build());
            return true;
        } catch (RuntimeException ignored) {
            return false;
        }
    }
}
