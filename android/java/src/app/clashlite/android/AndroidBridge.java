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
import java.security.MessageDigest;
import java.util.List;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * Static helper methods invoked from Rust ({@code src/platform/android.rs})
 * via JNI. Signatures must match the Rust descriptors exactly.
 */
public final class AndroidBridge {
    private AndroidBridge() {}

    public static String getDataDir(Context context) {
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
        if (!expectedSha256.equalsIgnoreCase(sha256(tmp))) {
            //noinspection ResultOfMethodCallIgnored
            tmp.delete();
            return false;
        }
        if (dest.exists() && !dest.delete()) {
            //noinspection ResultOfMethodCallIgnored
            tmp.delete();
            return false;
        }
        return tmp.renameTo(dest);
    }

    public static boolean isVpnPrepared(Context context) {
        return VpnService.prepare(context) == null;
    }

    public static Intent prepareVpnIntent(Context context) {
        return VpnService.prepare(context);
    }

    public static void requestVpnPermission(Context context) {
        Intent intent = new Intent(context, VpnPermissionActivity.class);
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        context.startActivity(intent);
    }

    public static boolean isIgnoringBatteryOptimizations(Context context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M) {
            return true;
        }
        try {
            PowerManager pm = (PowerManager) context.getSystemService(Context.POWER_SERVICE);
            return pm != null && pm.isIgnoringBatteryOptimizations(context.getPackageName());
        } catch (Exception ignored) {
            return false;
        }
    }

    public static void requestIgnoreBatteryOptimizations(Context context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M) {
            return;
        }
        try {
            Intent intent = new Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS);
            intent.setData(Uri.parse("package:" + context.getPackageName()));
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            context.startActivity(intent);
        } catch (Exception ignored) {
            try {
                Intent fallback = new Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS);
                fallback.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                context.startActivity(fallback);
            } catch (Exception ignored2) {
                // Device ROM does not expose battery optimization settings.
            }
        }
    }

    public static void setAutoConnectOnBoot(Context context, boolean enabled) {
        try {
            SharedPreferences prefs = context.getSharedPreferences(
                    BootCompletedReceiver.PREFS_NAME, Context.MODE_PRIVATE);
            prefs.edit()
                    .putBoolean(BootCompletedReceiver.KEY_AUTO_CONNECT_BOOT, enabled)
                    .apply();
        } catch (Exception ignored) {
            // Best-effort preference sync.
        }
    }

    public static void openDocument(Context context, String mimeType) {
        Intent intent = new Intent(context, FilePickerActivity.class);
        intent.setAction(FilePickerActivity.ACTION_OPEN);
        intent.putExtra(FilePickerActivity.EXTRA_MIME_TYPE, mimeType);
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        context.startActivity(intent);
    }

    public static void createDocument(
            Context context, String defaultName, String mimeType, String srcPath) {
        Intent intent = new Intent(context, FilePickerActivity.class);
        intent.setAction(FilePickerActivity.ACTION_CREATE);
        intent.putExtra(FilePickerActivity.EXTRA_DEFAULT_NAME, defaultName);
        intent.putExtra(FilePickerActivity.EXTRA_MIME_TYPE, mimeType);
        intent.putExtra(FilePickerActivity.EXTRA_SRC_PATH, srcPath);
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        context.startActivity(intent);
    }

    public static void startVpnService(
            Context context,
            int port,
            int mtu,
            boolean perAppEnable,
            boolean perAppWhitelist,
            String[] packages) {
        ClashLiteVpnService.dispatchStart(
                context, port, mtu, perAppEnable, perAppWhitelist, packages);
    }

    public static void stopVpnService(Context context) {
        ClashLiteVpnService.dispatchStop(context);
    }

    public static void updateNotification(Context context, String title, String subtitle) {
        ClashLiteVpnService.dispatchUpdateNotification(context, title, subtitle);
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

    public static void openUrl(Context context, String url) {
        if (url == null || !(url.startsWith("https://") || url.startsWith("http://"))) {
            return;
        }
        Intent intent = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        try {
            context.startActivity(intent);
        } catch (Exception ignored) {
            // No browser available.
        }
    }

    public static String listInstalledApps(Context context) {
        JSONArray array = new JSONArray();
        try {
            PackageManager pm = context.getPackageManager();
            List<ApplicationInfo> apps = pm.getInstalledApplications(0);
            for (ApplicationInfo info : apps) {
                JSONObject item = new JSONObject();
                item.put("package", info.packageName);
                CharSequence label = pm.getApplicationLabel(info);
                item.put("label", label == null ? info.packageName : label.toString());
                item.put("system", (info.flags & ApplicationInfo.FLAG_SYSTEM) != 0);
                array.put(item);
            }
        } catch (Exception ignored) {
            // Return whatever was collected.
        }
        return array.toString();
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
