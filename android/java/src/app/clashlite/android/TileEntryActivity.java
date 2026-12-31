package app.clashlite.android;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;
import android.os.SystemClock;

/** Only the private tile destination can arm a one-shot connect request.
 * No extra on the exported launcher activity can turn the VPN on. */
public final class TileEntryActivity extends Activity {
    private static final TileRequest request = new TileRequest();

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        try {
            if (state != null || !ClashLiteTileService.isAvailable(this)) return;
            Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
            if (launch == null) return;
            request.arm(SystemClock.elapsedRealtime());
            launch.addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP);
            startActivity(launch);
        } catch (RuntimeException ignored) {
            request.cancel();
        } finally {
            finish();
        }
    }

    public static long takeRequest(long pending, boolean launcher) {
        return TileRequest.merge(pending, request.take(SystemClock.elapsedRealtime()), launcher);
    }
}
