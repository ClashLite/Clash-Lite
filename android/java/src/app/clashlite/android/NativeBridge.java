package app.clashlite.android;

/**
 * JNI callbacks implemented in {@code crates/clashlite-android-ffi}.
 *
 * <p>All methods are safe to call only after the Rust runtime has loaded. Calls before initialization are caught and ignored so
 * system-triggered service or tile events never crash a cold process.</p>
 */
public final class NativeBridge {
    private NativeBridge() {}

    static native void nativeOnEmbeddedStopped(long generation);
    public static native void nativeOnVpnStarted(long generation, boolean ok, String error);
    public static native void nativeOnVpnStopped(long generation, String reason);
    public static native void nativeOnVpnPermissionResult(long generation, boolean granted);
    public static native void nativeToggleVpnFromTile();
    private static native boolean nativeConnectVpn(boolean reconnect);

    static boolean connectVpn(boolean reconnect) {
        try {
            return nativeConnectVpn(reconnect);
        } catch (UnsatisfiedLinkError ignored) {
            return false;
        }
    }

    static native boolean nativeExpandGeo(String path);
    static native String nativeBackgroundUpdate(String cacheDir, boolean preview);
    public static native void nativeUiState(boolean visible, boolean nodes);

    static void uiState(boolean visible, boolean nodes) {
        try {
            nativeUiState(visible, nodes);
        } catch (UnsatisfiedLinkError ignored) {
            // Cold start: the NSH runtime has not yet mounted its activity.
        }
    }
    public static native void nativeOnFilePickerResult(long generation, boolean ok, String path);

    public static void notifyVpnPermissionResult(long generation, boolean granted) {
        try {
            nativeOnVpnPermissionResult(generation, granted);
        } catch (UnsatisfiedLinkError ignored) {
            // Runtime not yet loaded.
        }
    }

    public static void notifyVpnStarted(long generation, boolean ok, String error) {
        try {
            nativeOnVpnStarted(generation, ok, error == null ? "" : error);
        } catch (UnsatisfiedLinkError ignored) {
            // Runtime not yet loaded.
        }
    }

    public static void notifyVpnStopped(long generation, String reason) {
        try {
            nativeOnVpnStopped(generation, reason == null ? "" : reason);
        } catch (UnsatisfiedLinkError ignored) {
            // Runtime not yet loaded.
        }
    }

    public static boolean toggleVpnFromTile() {
        try {
            nativeToggleVpnFromTile();
            return true;
        } catch (UnsatisfiedLinkError ignored) {
            return false;
        }
    }

    public static void notifyFilePickerResult(long generation, boolean ok, String path) {
        try {
            nativeOnFilePickerResult(generation,ok, path == null ? "" : path);
        } catch (UnsatisfiedLinkError ignored) {
            // Runtime not yet loaded.
        }
    }
}
