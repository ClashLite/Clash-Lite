package app.clashlite.android;

import android.app.Activity;
import android.content.Intent;
import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;

/**
 * Translucent helper activity bridging Android's Storage Access Framework
 * ({@link Intent#ACTION_OPEN_DOCUMENT} and {@link Intent#ACTION_CREATE_DOCUMENT})
 * back to Rust via {@link NativeBridge#notifyFilePickerResult}.
 */
public final class FilePickerActivity extends Activity {
    public static final String ACTION_OPEN = "app.clashlite.android.action.OPEN_DOCUMENT";
    public static final String ACTION_CREATE = "app.clashlite.android.action.CREATE_DOCUMENT";
    public static final String EXTRA_MIME_TYPE = "mime_type";
    public static final String EXTRA_DEFAULT_NAME = "default_name";
    public static final String EXTRA_SRC_PATH = "src_path";

    static final String EXTRA_GENERATION = "picker_generation";
    private long generation;
    private static final int REQUEST_OPEN = 4201;
    private static final int REQUEST_CREATE = 4202;
    private static final long MAX_IMPORT_BYTES = 32L * 1024L * 1024L;

    private boolean reported;
    private String srcPath;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        Intent incoming = getIntent();
        if (incoming == null) {
            report(false, "");
            finish();
            return;
        }
        generation = incoming.getLongExtra(EXTRA_GENERATION, 0);
        String action = incoming.getAction();
        String mime = incoming.getStringExtra(EXTRA_MIME_TYPE);
        if (mime == null || mime.isEmpty()) {
            mime = "*/*";
        }
        try {
            if (ACTION_OPEN.equals(action)) {
                Intent picker = new Intent(Intent.ACTION_OPEN_DOCUMENT);
                picker.addCategory(Intent.CATEGORY_OPENABLE);
                picker.setType(mime);
                startActivityForResult(picker, REQUEST_OPEN);
            } else if (ACTION_CREATE.equals(action)) {
                srcPath = incoming.getStringExtra(EXTRA_SRC_PATH);
                String defaultName = incoming.getStringExtra(EXTRA_DEFAULT_NAME);
                Intent saver = new Intent(Intent.ACTION_CREATE_DOCUMENT);
                saver.addCategory(Intent.CATEGORY_OPENABLE);
                saver.setType(mime);
                if (defaultName != null && !defaultName.isEmpty()) {
                    saver.putExtra(Intent.EXTRA_TITLE, defaultName);
                }
                startActivityForResult(saver, REQUEST_CREATE);
            } else {
                report(false, "");
                finish();
            }
        } catch (Exception ignored) {
            report(false, "io");
            finish();
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (resultCode != RESULT_OK || data == null || data.getData() == null) {
            report(false, "");
            finish();
            return;
        }
        Uri uri = data.getData();
        new Thread(() -> {
            boolean[] oversized = {false};
            File copied = requestCode == REQUEST_OPEN ? copyIncomingToCache(this, uri, oversized) : null;
            boolean saved = requestCode == REQUEST_CREATE && copySourceToUri(uri);
            runOnUiThread(() -> {
                if (copied != null) report(true, copied.getAbsolutePath());
                else if (saved) report(true, uri.toString());
                else report(false, oversized[0] ? "large" : "io");
                finish();
            });
        }, "clashlite-document").start();
    }

    @Override
    protected void onDestroy() {
        if (!reported) {
            report(false, "");
        }
        super.onDestroy();
    }

    static File copyIncomingToCache(Context context, Uri uri) {
        return copyIncomingToCache(context, uri, new boolean[1]);
    }

    private static File copyIncomingToCache(Context context, Uri uri, boolean[] oversized) {
        if (uri == null || !"content".equals(uri.getScheme())) return null;
        File dir = new File(context.getCacheDir(), "picked");
        if (!dir.exists() && !dir.mkdirs()) {
            return null;
        }
        String displayName = sanitizeFileName(resolveDisplayName(context, uri));
        File dest = new File(dir, System.currentTimeMillis() + "-" + displayName);
        try {
            if (!dest.createNewFile()) return null;
        } catch (Exception ignored) {
            return null;
        }
        try (InputStream in = context.getContentResolver().openInputStream(uri)) {
            if (in == null) { dest.delete(); return null; }
            return stage(in, dest, oversized);
        } catch (Exception ignored) {
            dest.delete();
            return null;
        }
    }

    static File stage(InputStream in, File dest) {
        return stage(in, dest, new boolean[1]);
    }

    private static File stage(InputStream in, File dest, boolean[] oversized) {
        long total = 0;
        try (FileOutputStream out = new FileOutputStream(dest, false)) {
            byte[] buf = new byte[65536];
            int n;
            while ((n = in.read(buf)) != -1) {
                total += n;
                if (total > MAX_IMPORT_BYTES) {
                    oversized[0] = true;
                    //noinspection ResultOfMethodCallIgnored
                    dest.delete();
                    return null;
                }
                out.write(buf, 0, n);
            }
            return dest;
        } catch (Exception ignored) {
            //noinspection ResultOfMethodCallIgnored
            dest.delete();
            return null;
        }
    }

    private boolean copySourceToUri(Uri uri) {
        if (srcPath == null || srcPath.isEmpty()) {
            return false;
        }
        File src = new File(srcPath);
        if (!src.isFile()) {
            return false;
        }
        try (InputStream in = new FileInputStream(src);
                OutputStream out = getContentResolver().openOutputStream(uri, "w")) {
            if (out == null) {
                return false;
            }
            byte[] buf = new byte[65536];
            int n;
            while ((n = in.read(buf)) != -1) {
                out.write(buf, 0, n);
            }
            return true;
        } catch (Exception ignored) {
            return false;
        }
    }

    private static String resolveDisplayName(Context context, Uri uri) {
        try (Cursor cursor = context.getContentResolver().query(
                uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (cursor != null && cursor.moveToFirst()) {
                int idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME);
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

    private static String sanitizeFileName(String raw) {
        if (raw == null || raw.isEmpty()) {
            return "document";
        }
        String base = raw.replace('\\', '_').replace('/', '_').replace("..", "_").trim();
        if (base.isEmpty()) {
            return "document";
        }
        return base.length() > 120 ? base.substring(base.length() - 120) : base;
    }

    private void report(boolean ok, String path) {
        if (reported) {
            return;
        }
        reported = true;
        NativeBridge.notifyFilePickerResult(generation, ok, path);
    }
}
