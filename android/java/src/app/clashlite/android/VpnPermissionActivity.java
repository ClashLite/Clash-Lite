package app.clashlite.android;

import android.app.Activity;
import android.content.Intent;
import android.net.VpnService;
import android.os.Bundle;

/**
 * Translucent helper activity used to run {@link VpnService#prepare} and
 * report the user's answer back to Rust without relying on a hosting
 * Activity callback wrapper.
 */
public final class VpnPermissionActivity extends Activity {
    static final String GENERATION = "vpnPermissionGeneration";
    private static final int REQUEST_CODE_VPN = 4101;
    private boolean finishedReported;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        if (savedInstanceState != null) return;
        try {
            Intent intent = VpnService.prepare(this);
            if (intent == null) {
                report(true);
                finish();
                return;
            }
            startActivityForResult(intent, REQUEST_CODE_VPN);
        } catch (RuntimeException e) {
            report(false);
            finish();
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == REQUEST_CODE_VPN) {
            report(resultCode == RESULT_OK && AndroidBridge.isVpnPrepared(this));
            finish();
        }
    }

    @Override
    protected void onDestroy() {
        if (!finishedReported && !isChangingConfigurations()) {
            report(false);
        }
        super.onDestroy();
    }

    private void report(boolean granted) {
        if (finishedReported) {
            return;
        }
        finishedReported = true;
        NativeBridge.notifyVpnPermissionResult(getIntent().getLongExtra(GENERATION, 0L), granted);
    }
}
