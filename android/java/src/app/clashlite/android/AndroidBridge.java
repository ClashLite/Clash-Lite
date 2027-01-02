package app.clashlite.android;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.net.VpnService;
import android.os.Build;
import android.os.PowerManager;
import android.provider.Settings;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.InetSocketAddress;
import java.net.Proxy;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.Future;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;
import javax.net.ssl.SSLException;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * Static helper methods invoked from Rust ({@code src/platform/android.rs})
 * via JNI. Signatures must match the Rust descriptors exactly.
 */
public final class AndroidBridge {
    private AndroidBridge() {}

    public static String exitCache(Context context, String scope, String value) {
        return ExitCache.access(context, scope, value);
    }

    public static String getDataDir(Context context) {
        UiLifecycle.install(context);
        return context.getFilesDir().getAbsolutePath();
    }

    public static String getNativeLibDir(Context context) {
        return context.getApplicationInfo().nativeLibraryDir;
    }

    public static boolean extractAssetIfNeeded(
            Context context, String assetPath, String destPath, String expectedSha256) {
        File dest = new File(destPath);
        if (dest.isFile() && expectedSha256.equalsIgnoreCase(sha256(dest))) {
            return true;
        }
        File parent = dest.getParentFile();
        if (parent != null && !parent.exists() && !parent.mkdirs()) {
            return false;
        }
        File tmp = new File(destPath + ".tmp");
        try (InputStream in = context.getAssets().open(assetPath);
                FileOutputStream out = new FileOutputStream(tmp, false)) {
            byte[] buf = new byte[65536];
            int n;
            while ((n = in.read(buf)) != -1) {
                out.write(buf, 0, n);
            }
        } catch (Exception e) {
            //noinspection ResultOfMethodCallIgnored
            tmp.delete();
            return false;
        }
        // Compact builds retain the raw lock digest. Decode inside the private
        // staging directory and never replace good data on a failed check.
        if (!expectedSha256.equalsIgnoreCase(sha256(tmp))
                && (!NativeBridge.nativeExpandGeo(tmp.getPath())
                    || !expectedSha256.equalsIgnoreCase(sha256(tmp)))) {
            //noinspection ResultOfMethodCallIgnored
            tmp.delete();
            return false;
        }
        try {
            android.system.Os.rename(tmp.getPath(), dest.getPath());
            return true;
        } catch (android.system.ErrnoException failure) {
            tmp.delete();
            return false;
        }
    }

    public static boolean isVpnPrepared(Context context) {
        try {
            return VpnService.prepare(context) == null;
        } catch (RuntimeException unavailable) {
            // A system policy or unavailable VPN manager must never grant consent.
            return false;
        }
    }

    public static Intent prepareVpnIntent(Context context) {
        return VpnService.prepare(context);
    }

    public static void requestVpnPermission(Context context, long generation) {
        Intent intent = new Intent(context, VpnPermissionActivity.class)
                .putExtra(VpnPermissionActivity.GENERATION, generation);
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        context.startActivity(intent);
    }

    public static boolean isIgnoringBatteryOptimizations(Context context) {
        try {
            PowerManager pm = (PowerManager) context.getSystemService(Context.POWER_SERVICE);
            return pm != null && pm.isIgnoringBatteryOptimizations(context.getPackageName());
        } catch (Exception ignored) {
            return false;
        }
    }

    // Retained for the existing Rust JNI entry. Both Android front ends only
    // open a settings screen, leaving changes to the person using the phone.
    public static void requestIgnoreBatteryOptimizations(Context context) {
        openBatterySettings(context);
    }

    public static boolean openBatterySettings(Context context) {
        try {
            context.startActivity(new Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            return true;
        } catch (RuntimeException unavailable) {
            try {
                context.startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                        Uri.fromParts("package", context.getPackageName(), null))
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
                return true;
            } catch (RuntimeException ignored) {
                return false;
            }
        }
    }

    public static boolean canPostBootReminder(Context context) {
        return BootCompletedReceiver.canNotify(context);
    }

    public static void setAutoConnectOnBoot(Context context, boolean enabled) {
        SharedPreferences prefs = context.getSharedPreferences(
                BootCompletedReceiver.PREFS_NAME, Context.MODE_PRIVATE);
        if (!prefs.edit().putBoolean(BootCompletedReceiver.KEY_AUTO_CONNECT_BOOT, enabled).commit()) {
            throw new IllegalStateException("boot preference write failed");
        }
        if (!enabled) BootCompletedReceiver.clearReminder(context);
    }

    public static boolean verifyUpdate(Context context, String name, String version, boolean open) {
        return UpdateProvider.check(context, name, version, open);
    }

    public static String takeShare(Context context) {
        return "";
    }

    public static void openDocument(Context context, long generation, String mimeType) {
        NativeBridge.notifyFilePickerResult(generation, false, "");
    }

    public static void createDocument(
            Context context, long generation, String defaultName, String mimeType, String srcPath) {
        NativeBridge.notifyFilePickerResult(generation, false, "");
    }

    public static String legacySnapshot(Context context) throws Exception {
        return LegacyProfiles.snapshot(context);
    }

    public static String legacyHistory(Context context, int id, int index) throws Exception {
        return LegacyProfiles.history(context, id, index);
    }

    /** Reports the OS ability to map sockets to owners (API 29+). */
    public static int tunnelCapabilities() {
        return Build.VERSION.SDK_INT >= 29 ? 2 : 0;
    }

    public static long startEmbedded(String home, String profile, String address, String secret)
            throws Exception {
        return Concord.launch(home, profile, address, secret);
    }

    public static void stopEmbedded(long generation) {
        Concord.shutdown(generation);
    }

    public static void startVpnService(
            Context context,
            long generation,
            int port,
            int mtu,
            boolean ipv6,
            boolean perAppEnable,
            boolean perAppWhitelist,
            String[] packages) {
        ClashLiteVpnService.dispatchStart(
                context, generation, port, mtu, ipv6, perAppEnable, perAppWhitelist, packages);
    }

    public static int vpnDiagnostic() {
        return ClashLiteVpnService.vpnDiagnostic();
    }

    public static void stopFailedVpn(long generation) {
        ClashLiteVpnService.stopFailedVpn(generation);
    }

    public static void stopVpnService(Context context) {
        ClashLiteVpnService.dispatchBackendStop(context);
    }

    public static void appUpdateStatus(Context context, boolean enabled, boolean preview, String version) {
        UpdateJobService.changed(context, enabled, preview, version);
    }

    public static void updateNotification(Context context, String title, String subtitle) {
        ClashLiteVpnService.dispatchUpdateNotification(context, title, subtitle);
    }

    public static String readClipboardImage(Context context) {
        ClipboardManager cm = (ClipboardManager) context.getSystemService(Context.CLIPBOARD_SERVICE);
        android.content.ClipData clip = cm == null ? null : cm.getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0
                || !clip.getDescription().hasMimeType("image/*")) return "";
        java.io.File file = copyIncomingToCache(context, clip.getItemAt(0).getUri());
        return file == null ? "" : file.getAbsolutePath();
    }

    private static java.io.File copyIncomingToCache(Context context, android.net.Uri uri) {
        if (uri == null || !"content".equals(uri.getScheme())) return null;
        java.io.File dir = new java.io.File(context.getCacheDir(), "picked");
        if (!dir.isDirectory() && !dir.mkdirs() && !dir.isDirectory()) {
            return null;
        }
        String displayName = DocumentCache.sanitizeFileName(resolveDisplayName(context, uri));
        java.io.File dest = new java.io.File(dir, System.currentTimeMillis() + "-" + displayName);
        try {
            if (!dest.createNewFile()) return null;
        } catch (Exception ignored) {
            return null;
        }
        try (java.io.InputStream in = context.getContentResolver().openInputStream(uri)) {
            if (in == null) {
                dest.delete();
                return null;
            }
            return DocumentCache.stage(in, dest, new boolean[1]);
        } catch (Exception ignored) {
            dest.delete();
            return null;
        }
    }

    private static String resolveDisplayName(Context context, android.net.Uri uri) {
        try (android.database.Cursor cursor = context.getContentResolver().query(
                uri, new String[] {android.provider.OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (cursor != null && cursor.moveToFirst()) {
                int idx = cursor.getColumnIndex(android.provider.OpenableColumns.DISPLAY_NAME);
                if (idx >= 0) {
                    String name = cursor.getString(idx);
                    if (name != null && !name.isEmpty()) {
                        return name;
                    }
                }
            }
        } catch (Exception ignored) {
            // Fall back to default filename.
        }
        return "document";
    }

    public static String readClipboardText(Context context) {
        ClipboardManager cm =
                (ClipboardManager) context.getSystemService(Context.CLIPBOARD_SERVICE);
        if (cm == null || !cm.hasPrimaryClip()) {
            return null;
        }
        ClipData clip = cm.getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0) {
            return null;
        }
        CharSequence text = clip.getItemAt(0).coerceToText(context);
        return text == null ? null : text.toString();
    }

    public static boolean openUrl(Context context, String url) {
        if (url == null || !(url.startsWith("https://") || url.startsWith("http://"))) {
            return false;
        }
        Intent intent = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        try {
            context.startActivity(intent);
            return true;
        } catch (RuntimeException ignored) {
            return false;
        }
    }

    // Exact lookup also covers packages hidden from bulk enumeration.
    // 0 absent/self, 1 unique, 2 shared, 3 installed with unknown ownership.
    public static int packageStatus(Context context, String name) {
        PackageManager pm = context.getPackageManager();
        final ApplicationInfo info;
        try {
            info = pm.getApplicationInfo(name, 0);
        } catch (PackageManager.NameNotFoundException | RuntimeException ignored) {
            return 0;
        }
        return packageStatus(pm, info, name);
    }

    private static int packageStatus(PackageManager pm, ApplicationInfo info, String name) {
        if (info.uid == android.os.Process.myUid() || !name.equals(info.packageName)) return 0;
        try {
            String[] names = pm.getPackagesForUid(info.uid);
            if (names != null && names.length > 1) return 2;
            if (names != null && names.length == 1 && name.equals(names[0])) return 1;
        } catch (RuntimeException ignored) {
            // Some OEMs only allow getApplicationInfo for a known package.
        }
        return 3;
    }

    private static JSONObject appEntry(PackageManager pm, ApplicationInfo info, boolean shared)
            throws org.json.JSONException {
        String label = info.packageName;
        try {
            CharSequence display = pm.getApplicationLabel(info);
            if (display != null && display.length() > 0) label = display.toString();
        } catch (RuntimeException ignored) {
            // Preserve the package if its resources disappear during the scan.
        }
        return new JSONObject().put("package", info.packageName).put("label", label)
                .put("system", (info.flags & ApplicationInfo.FLAG_SYSTEM) != 0)
                .put("shared_uid", shared);
    }

    public static String lookupInstalledApp(Context context, String name) {
        PackageManager pm = context.getPackageManager();
        try {
            ApplicationInfo info = pm.getApplicationInfo(name, 0);
            int status = packageStatus(pm, info, name);
            if (status != 0) {
                return appEntry(pm, info, status == 2).put("identity", status).toString();
            }
        } catch (PackageManager.NameNotFoundException | RuntimeException | org.json.JSONException ignored) {
            // Unavailable or removed between typing and querying.
        }
        return "";
    }

    public static String listInstalledApps(Context context) {
        JSONArray array = new JSONArray();
        PackageManager pm = context.getPackageManager();
        Map<String, ApplicationInfo> visible = new java.util.LinkedHashMap<>();
        try {
            for (ApplicationInfo info : pm.getInstalledApplications(0)) {
                visible.put(info.packageName, info);
            }
        } catch (RuntimeException ignored) {
            // Some devices restrict full package enumeration.
        }
        try {
            Intent launcher = new Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER);
            for (android.content.pm.ResolveInfo entry : pm.queryIntentActivities(launcher, 0)) {
                ApplicationInfo info = entry.activityInfo == null ? null : entry.activityInfo.applicationInfo;
                if (info != null) visible.putIfAbsent(info.packageName, info);
            }
        } catch (RuntimeException ignored) {
            // Keep the packages already reported by the system.
        }
        // Match the launcher's user-visible directory, restricted to our own profile.
        try {
            android.content.pm.LauncherApps launcher =
                    context.getSystemService(android.content.pm.LauncherApps.class);
            if (launcher != null) {
                for (android.content.pm.LauncherActivityInfo entry :
                        launcher.getActivityList(null, android.os.Process.myUserHandle())) {
                    ApplicationInfo info = entry.getApplicationInfo();
                    if (info != null) visible.putIfAbsent(info.packageName, info);
                }
            }
        } catch (RuntimeException ignored) {
            // Keep the PackageManager results when the launcher service is unavailable.
        }
        // Count distinct packages after merging launcher and installed entries.
        // Only expose ambiguity, never a UID. Do not issue a Binder call per row.
        Map<Integer, Integer> uidCounts = new java.util.HashMap<>();
        for (ApplicationInfo info : visible.values()) {
            uidCounts.merge(info.uid, 1, Integer::sum);
        }
        for (ApplicationInfo info : visible.values()) {
            if (info.uid == android.os.Process.myUid()) continue;
            try {
                array.put(appEntry(pm, info, uidCounts.get(info.uid) > 1));
            } catch (org.json.JSONException ignored) {
                // Skip only this entry.
            }
        }
        return array.toString();
    }

    // Bound stale DNS/connect calls even when platform networking ignores interruption.
    private static final ThreadPoolExecutor HTTP = new ThreadPoolExecutor(
            4, 4, 15, TimeUnit.SECONDS, new ArrayBlockingQueue<>(16), task -> {
                Thread thread = new Thread(task, "clashlite-http");
                thread.setDaemon(true);
                return thread;
            });
    static {
        HTTP.allowCoreThreadTimeOut(true);
    }

    public static NetworkProbe newProbe(String url, int port, boolean follow, int bytes) {
        return new NetworkProbe(HTTP, url, port, follow, bytes);
    }

    public static int httpGet(
            String urlString,
            int proxyPort,
            boolean directOnly,
            String userAgent,
            int timeoutSecs,
            int maxBytes,
            String outBodyPath,
            String outHeadersPath) {
        if (urlString == null || !(urlString.startsWith("http://") || urlString.startsWith("https://"))) {
            return -4;
        }
        int clampedRead = Math.max(5, Math.min(120, timeoutSecs));
        // Open outputs once. After timeout a late worker cannot recreate Rust's
        // deleted temporary files, even if the Android resolver was still busy.
        try (FileOutputStream body = new FileOutputStream(outBodyPath, false);
                FileOutputStream headers = outHeadersPath == null || outHeadersPath.isEmpty()
                        ? null : new FileOutputStream(outHeadersPath, false)) {
            Future<Integer> task = HTTP.submit(() -> download(urlString, proxyPort, directOnly,
                    userAgent, clampedRead, maxBytes, body, headers));
            try {
                return task.get(clampedRead, TimeUnit.SECONDS);
            } catch (TimeoutException e) {
                return -5;
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
                return -1;
            } finally {
                task.cancel(true);
            }
        } catch (Exception e) {
            return -1;
        }
    }

    private static int download(String urlString, int proxyPort, boolean directOnly,
            String userAgent, int clampedRead, int maxBytes,
            FileOutputStream out, FileOutputStream headers) {
        int clampedConnect = Math.min(8, clampedRead);
        boolean requireHttps = urlString.startsWith("https://");
        String current = urlString;
        Proxy proxy = Proxy.NO_PROXY;
        if (!directOnly && proxyPort > 0 && proxyPort <= 65535) {
            proxy = new Proxy(Proxy.Type.HTTP, new InetSocketAddress("127.0.0.1", proxyPort));
        }

        for (int hops = 0; hops <= 4; hops++) {
            HttpURLConnection conn = null;
            try {
                URL url = new URL(current);
                String proto = url.getProtocol();
                if (url.getUserInfo() != null) return -4;
                if (!"http".equalsIgnoreCase(proto) && !"https".equalsIgnoreCase(proto)) {
                    return -4;
                }
                if (requireHttps && !"https".equalsIgnoreCase(proto)) {
                    return -4;
                }
                conn = (HttpURLConnection) (directOnly || proxyPort > 0
                        ? url.openConnection(proxy)
                        : url.openConnection());
                conn.setInstanceFollowRedirects(false);
                conn.setRequestMethod("GET");
                conn.setConnectTimeout(clampedConnect * 1000);
                conn.setReadTimeout(clampedRead * 1000);
                conn.setUseCaches(false);
                if (userAgent != null && !userAgent.isEmpty()) {
                    conn.setRequestProperty("User-Agent", userAgent);
                }

                int code = conn.getResponseCode();
                if (code == HttpURLConnection.HTTP_MOVED_PERM
                        || code == HttpURLConnection.HTTP_MOVED_TEMP
                        || code == HttpURLConnection.HTTP_SEE_OTHER
                        || code == 307
                        || code == 308) {
                    if (hops >= 4) {
                        return -4;
                    }
                    String loc = conn.getHeaderField("Location");
                    if (loc == null || loc.isEmpty()) {
                        return -4;
                    }
                    URL next = new URL(url, loc);
                    requireHttps |= "https".equalsIgnoreCase(next.getProtocol());
                    current = next.toString();
                    continue;
                }

                if (Thread.currentThread().isInterrupted()) return -5;
                writeHeaders(conn, code, headers);
                if (code >= 200 && code < 300) {
                    try (InputStream in = conn.getInputStream()) {
                        byte[] buf = new byte[16384];
                        int total = 0;
                        int n;
                        while ((n = in.read(buf)) != -1) {
                            total += n;
                            if (maxBytes > 0 && total > maxBytes) {
                                return -3;
                            }
                            out.write(buf, 0, n);
                        }
                    }
                }
                return code;
            } catch (java.net.SocketTimeoutException e) {
                return -5;
            } catch (SSLException e) {
                return -2;
            } catch (Exception e) {
                return -1;
            } finally {
                if (conn != null) {
                    conn.disconnect();
                }
            }
        }
        return -4;
    }

    private static void writeHeaders(HttpURLConnection conn, int statusCode, FileOutputStream out) {
        if (out == null) {
            return;
        }
        StringBuilder sb = new StringBuilder();
        sb.append("HTTP/1.1 ").append(statusCode).append("\r\n");
        Map<String, List<String>> fields = conn.getHeaderFields();
        if (fields != null) {
            for (Map.Entry<String, List<String>> entry : fields.entrySet()) {
                String key = entry.getKey();
                if (key == null) {
                    continue;
                }
                List<String> values = entry.getValue();
                if (values == null) {
                    continue;
                }
                for (String value : values) {
                    if (value != null) {
                        sb.append(key).append(": ").append(value).append("\r\n");
                    }
                }
            }
        }
        try {
            out.write(sb.toString().getBytes(StandardCharsets.UTF_8));
        } catch (Exception ignored) {
            // Headers are optional metadata (usage/title).
        }
    }

    private static String sha256(File file) {
        try (InputStream in = new FileInputStream(file)) {
            MessageDigest md = MessageDigest.getInstance("SHA-256");
            byte[] buf = new byte[65536];
            int n;
            while ((n = in.read(buf)) != -1) {
                md.update(buf, 0, n);
            }
            byte[] digest = md.digest();
            StringBuilder sb = new StringBuilder(digest.length * 2);
            for (byte b : digest) {
                sb.append(String.format("%02x", b & 0xff));
            }
            return sb.toString();
        } catch (Exception e) {
            return "";
        }
    }
}
