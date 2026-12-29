package app.clashlite.android;

import java.util.HashSet;
import java.util.Set;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

/** Structural preflight only. The provider also verifies platform signatures and version codes. */
final class UpdateArchive {
    private UpdateArchive() {}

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
