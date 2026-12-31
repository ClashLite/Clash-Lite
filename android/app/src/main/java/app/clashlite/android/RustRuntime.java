package app.clashlite.android;

import android.content.Context;

/** Loaded by CoreService in :vpn only. No view or Activity may hold this class. */
final class RustRuntime {
    private RustRuntime() {}
    static {
        System.loadLibrary("clashlite_android_ffi");
    }
    static native boolean start(Context application, boolean chinese);
    static native String exchange(String request);
    static native String scanQr(byte[] luma, int side);
}
