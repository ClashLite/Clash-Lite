package qa.fixture;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;

/** Test-only read-only streams. No file paths, real subscriptions or external requests. */
public final class FixtureProvider extends ContentProvider {
    static boolean permitted(String sample) {
        return sample != null && sample.matches("yaml|qr|empty|expired|timeout|large|unknown|txt");
    }

    static String mime(String sample) {
        if ("qr".equals(sample) || "empty".equals(sample)) return "image/png";
        if ("txt".equals(sample)) return "text/plain";
        return "application/yaml";
    }

    @Override public boolean onCreate() { return true; }

    @Override public String getType(Uri uri) { return mime(uri.getLastPathSegment()); }

    @Override public Cursor query(Uri uri, String[] projection, String where, String[] args, String order) {
        String sample = uri.getLastPathSegment();
        if (!permitted(sample)) return null;
        String extension = mime(sample).equals("image/png") ? ".png" : "txt".equals(sample) ? ".txt" : ".yaml";
        String label = "QA-" + sample + extension;
        MatrixCursor rows = new MatrixCursor(new String[]{OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE});
        rows.addRow(new Object[]{label, "large".equals(sample) ? 8388609L : null});
        return rows;
    }

    @Override public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        String sample = uri.getLastPathSegment();
        if (!permitted(sample) || !"r".equals(mode) || "expired".equals(sample)) {
            throw new FileNotFoundException();
        }
        try {
            ParcelFileDescriptor[] pipe = ParcelFileDescriptor.createPipe();
            new Thread(() -> {
                try (OutputStream out = new ParcelFileDescriptor.AutoCloseOutputStream(pipe[1])) {
                    switch (sample) {
                        case "timeout":
                            // Hold the pipe past the 30 s UI deadline, then exit without retrying.
                            Thread.sleep(33000);
                            break;
                        case "empty": break;
                        case "large":
                        case "unknown":
                            byte[] padding = new byte[65536];
                            for (int i = 0; i < 128; i++) out.write(padding);
                            out.write(0);
                            break;
                        case "qr": qr(out); break;
                        case "txt":
                            out.write("http://127.0.0.1:19280/select-a.yaml".getBytes(StandardCharsets.UTF_8));
                            break;
                        case "yaml":
                            out.write(asset("combined.yaml").getBytes(StandardCharsets.UTF_8));
                            break;
                        default: throw new AssertionError();
                    }
                } catch (InterruptedException ex) {
                    Thread.currentThread().interrupt();
                } catch (IOException ignored) {
                    // The receiving app can cancel the stream, including on oversize.
                }
            }, "fixture-writer").start();
            return pipe[0];
        } catch (IOException ignored) {
            throw new FileNotFoundException();
        }
    }

    private String asset(String name) throws IOException {
        try (InputStream in = getContext().getAssets().open(name)) {
            java.io.ByteArrayOutputStream bytes = new java.io.ByteArrayOutputStream();
            byte[] buf = new byte[4096];
            int count;
            while ((count = in.read(buf)) != -1) bytes.write(buf, 0, count);
            return bytes.toString("UTF-8");
        }
    }

    private void qr(OutputStream out) throws IOException {
        String[] grid = asset("select-a.qr").trim().split("\\r?\\n");
        int side = 6 * (grid.length + 8);
        Bitmap image = Bitmap.createBitmap(side, side, Bitmap.Config.ARGB_8888);
        try {
            image.eraseColor(Color.WHITE);
            for (int y = 0; y < grid.length; y++) {
                for (int x = 0; x < grid[y].length(); x++) {
                    if (grid[y].charAt(x) == '#') {
                        for (int dy = 0; dy < 6; dy++) for (int dx = 0; dx < 6; dx++) {
                            image.setPixel(6 * (x + 4) + dx, 6 * (y + 4) + dy, Color.BLACK);
                        }
                    }
                }
            }
            if (!image.compress(Bitmap.CompressFormat.PNG, 100, out)) throw new IOException();
        } finally {
            image.recycle();
        }
    }

    @Override public Uri insert(Uri u, ContentValues v) { throw new UnsupportedOperationException(); }
    @Override public int delete(Uri u, String w, String[] a) { throw new UnsupportedOperationException(); }
    @Override public int update(Uri u, ContentValues v, String w, String[] a) { throw new UnsupportedOperationException(); }
}
