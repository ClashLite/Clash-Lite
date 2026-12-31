package app.clashlite.android;

import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.nio.file.Files;
import java.util.HashSet;
import java.util.Set;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

/** Structural preflight only. The provider also verifies platform signatures and version codes. */
final class UpdateArchive {
    private UpdateArchive() {}

    static File resolve(File files, String name) throws IOException {
        if (name == null || !name.matches("ClashLite-[A-Za-z0-9.+_-]+-android-(arm64-v8a|armeabi-v7a|x86_64)\\.apk")) {
            throw new FileNotFoundException();
        }
        // Android can alias /data/user/0 to /data/data. Normalize only the
        // trusted root. A linked updates directory or APK must still fail.
        File directory = new File(files.getCanonicalFile(), "updates");
        File file = new File(directory, name);
        if (Files.isSymbolicLink(directory.toPath()) || Files.isSymbolicLink(file.toPath())
                || !file.isFile() || !file.getCanonicalFile().equals(file)) {
            throw new FileNotFoundException();
        }
        return file;
    }

    private static final String[] CORE = {
            "libconcord.so", "libconcord_mobile.so", "liblite.so", "libenhance.so"
    };

    static boolean supports(ZipFile archive, String name, String version, String[] deviceAbis) {
        if (version == null || version.isEmpty()) return false;
        for (String abi : deviceAbis) {
            if (!name.equals("ClashLite-" + version + "-android-" + abi + ".apk")) continue;
            String root = "lib/" + abi + "/";
            Set<String> libs = new HashSet<>();
            java.util.Enumeration<? extends ZipEntry> entries = archive.entries();
            while (entries.hasMoreElements()) {
                ZipEntry item = entries.nextElement();
                String path = item.getName();
                if (!path.startsWith(root) || !path.endsWith(".so")) continue;
                if (item.isDirectory() || item.getSize() <= 0) return false;
                if (!libs.add(path.substring(root.length()))) return false;
            }
            for (String lib : CORE) if (!libs.contains(lib)) return false;
            // Transition from the NSH host to the Compose client. Exactly one
            // matching runtime must be present, never a mix of both hosts.
            return libs.contains("libclashlite_android_ffi.so") != libs.contains("libnsh.so");
        }
        return false;
    }
}
