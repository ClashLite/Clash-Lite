package app.clashlite.android;

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;

/** Bounded document staging shared by SAF, system sharing and clipboard imports. */
final class DocumentCache {
    private static final long MAX_IMPORT_BYTES = 32L * 1024L * 1024L;

    private DocumentCache() {}

    static String sanitizeFileName(String raw) {
        if (raw == null || raw.isEmpty()) {
            return "document";
        }
        String base = raw.replaceAll("[\\p{Cntrl}\\p{Cf}]", "_").replace('\\', '_').replace('/', '_').replace("..", "_").trim();
        if (base.isEmpty()) {
            return "document";
        }
        // Keep the extension and stay below Android's byte limit even for CJK names.
        int start = base.length();
        int bytes = 0;
        while (start > 0) {
            int cp = base.codePointBefore(start);
            bytes += cp < 0x80 ? 1 : cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4;
            if (bytes > 230) break;
            start -= Character.charCount(cp);
        }
        return base.substring(start);
    }

    static File stage(InputStream in, File dest, boolean[] oversized) {
        return stage(in, dest, oversized, MAX_IMPORT_BYTES);
    }

    static File stage(InputStream in, File dest, boolean[] oversized, long limit) {
        long total = 0;
        try (FileOutputStream out = new FileOutputStream(dest, false)) {
            byte[] buf = new byte[65536];
            int n;
            while ((n = in.read(buf)) != -1) {
                total += n;
                if (total > limit || total > MAX_IMPORT_BYTES) {
                    oversized[0] = true;
                    // Close the stream before deleting the partial file.
                    throw new java.io.IOException("document exceeds import limit");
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
}
