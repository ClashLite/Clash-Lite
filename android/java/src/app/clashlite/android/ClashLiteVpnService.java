package app.clashlite.android;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.ServiceInfo;
import java.util.Arrays;
import java.util.HashSet;
import android.net.ProxyInfo;
import android.net.VpnService;
import android.os.Build;
import android.os.ParcelFileDescriptor;
import android.os.PowerManager;
import android.service.quicksettings.TileService;
import java.io.File;
import java.io.FileOutputStream;
import java.nio.charset.StandardCharsets;

/**
 * Foreground Android {@link VpnService} hosting the TUN interface and
 * forwarding TCP/UDP/DNS traffic to Concord's local mixed port via
 * {@code hev-socks5-tunnel}.
 *
 * <p>Runs in the same process as NSH's {@code AppActivity} so swiping away
 * the UI keeps the Rust service thread, Concord subprocess, and tunnel alive.</p>
 */
public final class ClashLiteVpnService extends VpnService {
    public static final String ACTION_START = "app.clashlite.android.action.START";
    public static final String ACTION_STOP = "app.clashlite.android.action.STOP";
    public static final String ACTION_UPDATE_NOTIFICATION = "app.clashlite.android.action.UPDATE_NOTIFICATION";

    public static final String EXTRA_PORT = "port";
    public static final String EXTRA_MTU = "mtu";
    public static final String EXTRA_PER_APP_ENABLE = "per_app_enable";
    public static final String EXTRA_PER_APP_WHITELIST = "per_app_whitelist";
    public static final String EXTRA_PER_APP_PACKAGES = "per_app_packages";
    public static final String EXTRA_TITLE = "title";
    public static final String EXTRA_SUBTITLE = "subtitle";

    private static final String CHANNEL_ID = "clashlite_vpn";
    private static final int NOTIFICATION_ID = 1001;

    private static volatile boolean running;
    private static final String ACTION_BACKEND_STOP = "app.clashlite.android.action.BACKEND_STOP";
    private final android.os.Handler main = new android.os.Handler(android.os.Looper.getMainLooper());

    private Runnable pendingStop;
    private volatile ParcelFileDescriptor vpnInterface;
    private Concord tunnelCore;
    private PowerManager.WakeLock wakeLock;
    private String lastTitle = "Clash Lite";
    private String lastSubtitle = "Connected";

    public static boolean isRunning() {
        return running;
    }

    @Override
    public void onCreate() {
        super.onCreate();
        createNotificationChannel();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent == null) {
            // A sticky restart cannot reconstruct the previous TUN or its allowlist.
            if (vpnInterface == null) stopSelf(startId);
            return START_NOT_STICKY;
        }
        String action = intent.getAction();
        if (ACTION_START.equals(action) || ACTION_STOP.equals(action)
                || ACTION_BACKEND_STOP.equals(action)) {
            cancelPendingStop();
        }
        if (ACTION_BACKEND_STOP.equals(action)) {
            // The shared backend issues Local -> Tun back-to-back on reconfiguration.
            // Hand the existing VPN to establish() instead of dropping its routes
            // between those intents. Explicit user stops and revocation stay immediate.
            pendingStop = () -> {
                pendingStop = null;
                stopVpn("backend_stop");
                stopSelf();
            };
            main.postDelayed(pendingStop, 150L);
            return START_NOT_STICKY;
        }
        if (ACTION_STOP.equals(action)) {
            stopVpn("stopped");
            stopSelf(startId);
            return START_NOT_STICKY;
        }
        if (ACTION_UPDATE_NOTIFICATION.equals(action)) {
            // A queued sample may arrive after stopSelf or revocation.
            if (vpnInterface == null) {
                stopSelf(startId);
                return START_NOT_STICKY;
            }
            String title = intent.getStringExtra(EXTRA_TITLE);
            String subtitle = intent.getStringExtra(EXTRA_SUBTITLE);
            if (title != null && !title.isEmpty()) {
                lastTitle = title;
            }
            if (subtitle != null) {
                lastSubtitle = subtitle;
            }
            if (running) {
                NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
                if (nm != null) {
                    nm.notify(NOTIFICATION_ID, buildNotification(lastTitle, lastSubtitle));
                }
            }
            return START_STICKY;
        }
        if (ACTION_START.equals(action)) {
            int port = intent.getIntExtra(EXTRA_PORT, 7890);
            int mtu = clampMtu(intent.getIntExtra(EXTRA_MTU, 1500));
            boolean perAppEnable = intent.getBooleanExtra(EXTRA_PER_APP_ENABLE, false);
            boolean perAppWhitelist = intent.getBooleanExtra(EXTRA_PER_APP_WHITELIST, false);
            String[] packages = intent.getStringArrayExtra(EXTRA_PER_APP_PACKAGES);
            startVpn(port, mtu, perAppEnable, perAppWhitelist, packages);
            return START_STICKY;
        }
        return START_NOT_STICKY;
    }

    @Override
    public void onRevoke() {
        // Binder may deliver revocation off the main thread.
        ParcelFileDescriptor revoked = vpnInterface;
        main.post(() -> {
            if (vpnInterface == revoked) {
                stopVpn("revoked");
                stopSelf();
            }
        });
    }

    @Override
    public void onDestroy() {
        stopVpn("destroyed");
        super.onDestroy();
    }

    private static int clampMtu(int mtu) {
        if (mtu < 1280) return 1280;
        if (mtu > 9000) return 9000;
        return mtu;
    }

    private void startVpn(
            int port,
            int mtu,
            boolean perAppEnable,
            boolean perAppWhitelist,
            String[] packages) {
        try {
            // startForegroundService requires promotion even if validation fails
            // (for example when every allowed application has been removed).
            startForegroundCompat(buildNotification(lastTitle, "Connecting..."));
            if (port <= 0 || port > 65535) {
                NativeBridge.notifyVpnStarted(false, "invalid port");
                stopSelf();
                return;
            }
            Concord core = Concord.current();
            if (core == null && !Tun2SocksBridge.isAvailable()) {
                NativeBridge.notifyVpnStarted(false, "hev-socks5-tunnel unavailable");
                stopSelf();
                return;
            }
            Builder builder = new Builder()
                    .setSession("Clash Lite")
                    .setMtu(mtu)
                    .addAddress("172.19.0.1", 30);

            if (!configureApps(getPackageName(), perAppEnable, perAppWhitelist, packages,
                    name -> {
                        // Some ROMs still accept a removed package in Builder.
                        // Never count it as a usable allowlist entry.
                        getPackageManager().getApplicationInfo(name, 0);
                        builder.addAllowedApplication(name);
                    }, builder::addDisallowedApplication)) {
                NativeBridge.notifyVpnStarted(false, "empty_allowlist");
                stopVpn("empty_allowlist");
                stopSelf();
                return;
            }
            builder.addRoute("0.0.0.0", 0);
            boolean ipv6 = false;
            // If IPv6 is unsupported, leave that family blocked by VpnService.
            try {
                builder.addRoute("::", 0);
                builder.addAddress("fdfe:dcba:9876::1", 126);
                ipv6 = true;
            } catch (IllegalArgumentException ignored) {
                // IPv4-only TUN.
            }
            if (core != null) {
                builder.addDnsServer("172.19.0.2");
            } else {
                builder.addDnsServer("8.8.8.8");
                builder.addDnsServer("1.1.1.1");
            }

            // A proxy hint can bypass per-app routing in HTTP clients.
            if (core == null && !perAppEnable && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                builder.setHttpProxy(ProxyInfo.buildDirectProxy("127.0.0.1", port));
            }

            saveLastConfig(port, mtu, perAppEnable, perAppWhitelist, packages);

            ParcelFileDescriptor oldIface = vpnInterface;
            // Only keep the CPU awake while swapping the tunnel. A lost callback
            // must not leave the device awake for the lifetime of the VPN.
            acquireWakeLock();
            ParcelFileDescriptor newIface = builder.establish();
            if (newIface == null) {
                stopVpn("establish failed");
                NativeBridge.notifyVpnStarted(false, "VpnService.establish returned null");
                stopSelf();
                return;
            }
            running = false;
            if (oldIface != null && tunnelCore == null && core != null) Tun2SocksBridge.stopAsync();
            tunnelCore = core;
            vpnInterface = newIface;
            if (oldIface != null) {
                try {
                    oldIface.close();
                } catch (Exception ignored) {
                    // Ignore.
                }
            }
            Runnable started = () -> main.post(() -> {
                if (vpnInterface != newIface) return;
                releaseWakeLock();
                running = true;
                refreshTileState();
                NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
                if (nm != null) {
                    nm.notify(NOTIFICATION_ID, buildNotification(lastTitle, lastSubtitle));
                }
                NativeBridge.notifyVpnStarted(true, "");
            });
            Runnable failed = () -> main.post(() -> {
                if (vpnInterface != newIface) return;
                NativeBridge.notifyVpnStarted(false, "tunnel failed");
                stopVpn("tunnel failed");
                stopSelf();
            });
            if (core != null) {
                core.attach(this, newIface, mtu, ipv6, started, failed);
            } else {
                Tun2SocksBridge.startAsync(writeTun2SocksConfig(port, mtu), newIface, started, failed);
            }
        } catch (Throwable t) {
            stopVpn("start exception");
            NativeBridge.notifyVpnStarted(false, "start exception");
            stopSelf();
        }
    }

    interface AppRule {
        void add(String name) throws android.content.pm.PackageManager.NameNotFoundException;
    }

    // An empty allowlist means all apps to Android. Never establish it.
    static boolean configureApps(String self, boolean enabled, boolean whitelist, String[] packages,
            AppRule allow, AppRule deny) throws android.content.pm.PackageManager.NameNotFoundException {
        boolean include = enabled && whitelist;
        if (!include) deny.add(self);
        if (!enabled || packages == null) return !include;
        boolean matched = false;
        for (String pkg : new java.util.LinkedHashSet<>(java.util.Arrays.asList(packages))) {
            if (pkg == null || pkg.isEmpty() || self.equals(pkg)) continue;
            try {
                (include ? allow : deny).add(pkg);
                matched = true;
            } catch (android.content.pm.PackageManager.NameNotFoundException ignored) {
                // Removed since selection. Other failures must abort VPN setup.
            }
        }
        return !include || matched;
    }

    private void saveLastConfig(
            int port,
            int mtu,
            boolean perAppEnable,
            boolean perAppWhitelist,
            String[] packages) {
        try {
            SharedPreferences prefs = getSharedPreferences(
                    BootCompletedReceiver.PREFS_NAME, Context.MODE_PRIVATE);
            HashSet<String> pkgSet = new HashSet<>();
            if (packages != null) {
                pkgSet.addAll(Arrays.asList(packages));
            }
            prefs.edit()
                    .putInt(AutomationCommandReceiver.KEY_LAST_PORT, port)
                    .putInt(AutomationCommandReceiver.KEY_LAST_MTU, mtu)
                    .putBoolean(AutomationCommandReceiver.KEY_LAST_PER_APP_ENABLE, perAppEnable)
                    .putBoolean(AutomationCommandReceiver.KEY_LAST_PER_APP_WHITELIST, perAppWhitelist)
                    .putStringSet(AutomationCommandReceiver.KEY_LAST_PER_APP_PACKAGES, pkgSet)
                    .apply();
        } catch (Exception ignored) {
            // Best-effort cache for automation reconnects.
        }
    }

    private String writeTun2SocksConfig(int port, int mtu) throws Exception {
        String yaml = "tunnel:\n"
                + "  mtu: " + mtu + "\n"
                + "  ipv4: 172.19.0.1\n"
                + "  ipv6: 'fdfe:dcba:9876::1'\n"
                + "socks5:\n"
                + "  port: " + port + "\n"
                + "  address: 127.0.0.1\n"
                + "  udp: 'udp'\n"
                + "misc:\n"
                + "  task-stack-size: 81920\n"
                + "  connect-timeout: 5000\n"
                + "  read-write-timeout: 60000\n"
                + "  log-level: warn\n";
        File file = new File(getFilesDir(), "tproxy.yml");
        try (FileOutputStream out = new FileOutputStream(file, false)) {
            out.write(yaml.getBytes(StandardCharsets.UTF_8));
        }
        return file.getAbsolutePath();
    }

    private void cancelPendingStop() {
        if (pendingStop != null) {
            main.removeCallbacks(pendingStop);
            pendingStop = null;
        }
    }

    private void stopVpn(String reason) {
        cancelPendingStop();
        ParcelFileDescriptor iface = vpnInterface;
        vpnInterface = null;
        releaseWakeLock();
        // onDestroy can arrive after an explicit stop. Only the owner of
        // a live interface may tear down the process-wide hev instance.
        if (iface != null) {
            running = false;
            if (tunnelCore == null) Tun2SocksBridge.stopAsync();
            else tunnelCore.detach(iface);
            tunnelCore = null;
            try {
                iface.close();
            } catch (Exception ignored) {
                // Ignore.
            }
        }
        stopForeground(STOP_FOREGROUND_REMOVE);
        if (iface != null) {
            refreshTileState();
            NativeBridge.notifyVpnStopped(reason);
        }
    }

    private void acquireWakeLock() {
        if (wakeLock != null && wakeLock.isHeld()) {
            return;
        }
        try {
            PowerManager pm = (PowerManager) getSystemService(POWER_SERVICE);
            if (pm != null) {
                wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "ClashLite:TunnelStart");
                wakeLock.setReferenceCounted(false);
                wakeLock.acquire(30_000L);
            }
        } catch (Exception ignored) {
            // WakeLock is optional.
        }
    }

    private void releaseWakeLock() {
        try {
            if (wakeLock != null && wakeLock.isHeld()) {
                wakeLock.release();
            }
        } catch (Exception ignored) {
            // Ignore.
        } finally {
            wakeLock = null;
        }
    }

    private void refreshTileState() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
            try {
                TileService.requestListeningState(
                        this, new ComponentName(this, ClashLiteTileService.class));
            } catch (Exception ignored) {
                // Ignore when tile is not added.
            }
        }
    }

    private void startForegroundCompat(Notification notification) {
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(
                    NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE);
        } else {
            startForeground(NOTIFICATION_ID, notification);
        }
    }

    private void createNotificationChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            NotificationChannel channel = new NotificationChannel(
                    CHANNEL_ID, "Clash Lite VPN", NotificationManager.IMPORTANCE_LOW);
            channel.setShowBadge(false);
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm != null) {
                nm.createNotificationChannel(channel);
            }
        }
    }

    private Notification buildNotification(String title, String subtitle) {
        int immutable = PendingIntent.FLAG_IMMUTABLE;
        Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
        PendingIntent contentIntent = launch != null
                ? PendingIntent.getActivity(this, 0, launch, PendingIntent.FLAG_UPDATE_CURRENT | immutable)
                : null;
        Intent stop = new Intent(this, ClashLiteVpnService.class).setAction(ACTION_STOP);
        PendingIntent stopIntent = PendingIntent.getService(
                this, 1, stop, PendingIntent.FLAG_UPDATE_CURRENT | immutable);

        boolean chinese = java.util.Locale.getDefault().getLanguage().equals("zh");
        PendingIntent nodes = PendingIntent.getActivity(this, 3, new Intent(this, NodePickerActivity.class),
                PendingIntent.FLAG_UPDATE_CURRENT | immutable);
        Notification.Action nodesAction = new Notification.Action.Builder(
                (android.graphics.drawable.Icon) null, chinese ? "切换节点" : "Switch node", nodes).build();
        Notification.Action stopAction = new Notification.Action.Builder(
                (android.graphics.drawable.Icon) null, chinese ? "断开" : "Disconnect", stopIntent).build();
        int smallIcon = getResources().getIdentifier("ic_qs_tile", "drawable", getPackageName());
        if (smallIcon == 0) {
            smallIcon = getApplicationInfo().icon != 0
                    ? getApplicationInfo().icon
                    : android.R.drawable.stat_sys_warning;
        }
        Notification.Builder builder = new Notification.Builder(this, CHANNEL_ID)
                .setContentTitle(title)
                .setContentText(subtitle)
                .setSmallIcon(smallIcon)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setVisibility(Notification.VISIBILITY_PRIVATE)
                .addAction(stopAction);
        if (running) builder.addAction(nodesAction);
        if (contentIntent != null) {
            builder.setContentIntent(contentIntent);
        }
        return builder.build();
    }

    public static void dispatchStart(
            Context context,
            int port,
            int mtu,
            boolean perAppEnable,
            boolean perAppWhitelist,
            String[] packages) {
        Intent intent = new Intent(context, ClashLiteVpnService.class)
                .setAction(ACTION_START)
                .putExtra(EXTRA_PORT, port)
                .putExtra(EXTRA_MTU, mtu)
                .putExtra(EXTRA_PER_APP_ENABLE, perAppEnable)
                .putExtra(EXTRA_PER_APP_WHITELIST, perAppWhitelist)
                .putExtra(EXTRA_PER_APP_PACKAGES, packages);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            context.startForegroundService(intent);
        } else {
            context.startService(intent);
        }
    }

    // Unlike a user disconnect, a backend stop must not request Local mode
    // again: the backend may already be starting a replacement profile.
    static void dispatchBackendStop(Context context) {
        context.startService(new Intent(context, ClashLiteVpnService.class).setAction(ACTION_BACKEND_STOP));
    }

    public static void dispatchStop(Context context) {
        Intent intent = new Intent(context, ClashLiteVpnService.class).setAction(ACTION_STOP);
        context.startService(intent);
    }

    public static void dispatchUpdateNotification(Context context, String title, String subtitle) {
        if (!running) {
            return;
        }
        Intent intent = new Intent(context, ClashLiteVpnService.class)
                .setAction(ACTION_UPDATE_NOTIFICATION)
                .putExtra(EXTRA_TITLE, title)
                .putExtra(EXTRA_SUBTITLE, subtitle);
        context.startService(intent);
    }
}
