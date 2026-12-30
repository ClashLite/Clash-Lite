package app.clashlite.android;

import java.io.File;
import java.io.InputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;

/** Standalone JVM or ADB check using synthetic streams. */
public final class DocumentSmoke {
    private static void check(boolean ok, String test) {
        if (!ok) throw new AssertionError(test);
    }

    public static void main(String[] args) throws Exception {
        File dir = new File(args[0]);
        StringBuilder name = new StringBuilder();
        for (int n = 0; n < 120; n++) name.append("配置🌐");
        String clean = DocumentCache.sanitizeFileName(name + "/../测试.yaml");
        check(clean.endsWith("测试.yaml") && !clean.contains("/") && !clean.contains("..")
                && clean.getBytes(StandardCharsets.UTF_8).length <= 230
                && !Character.isLowSurrogate(clean.charAt(0)), "long filename");
        check("document".equals(DocumentCache.sanitizeFileName(null)), "missing name");
        File broken = File.createTempFile("broken", ".tmp", dir);
        boolean[] large = {false};
        InputStream bad = new InputStream() {
            public int read() throws IOException { throw new IOException("test"); }
        };
        check(DocumentCache.stage(bad, broken, large) == null && !large[0] && !broken.exists(), "read failure");
        System.out.println("PASS missing name, UTF-8 filename and read failure");
        int max = 32 * 1024 * 1024;
        for (int size = max - 1; size <= max + 1; size++) {
            final int count = size;
            File file = File.createTempFile("stage", ".tmp", dir);
            try (InputStream source = new InputStream() {
                int left = count;
                public int read() { return left-- > 0 ? 0 : -1; }
                public int read(byte[] b, int off, int len) {
                    if (left == 0) return -1;
                    int n = Math.min(left, len);
                    left -= n;
                    return n;
                }
            }) {
                boolean[] oversized = {false};
                File result = DocumentCache.stage(source, file, oversized);
                check(oversized[0] == (size > max), "size classification");
                check(size > max ? result == null && !file.exists()
                    : file.equals(result) && file.length() == size, "stage " + size);
                System.out.println("PASS stage " + size);
            } finally {
                file.delete();
            }
        }
    }
}
