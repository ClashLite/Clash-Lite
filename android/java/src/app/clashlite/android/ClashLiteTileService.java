package app.clashlite.android;

import android.content.Intent;
import android.os.Build;
import android.service.quicksettings.Tile;
import android.service.quicksettings.TileService;

/** Quick Settings tile that reflects and toggles the Clash Lite VPN state. */
public final class ClashLiteTileService extends TileService {
    @Override
    public void onStartListening() {
        super.onStartListening();
        syncTile();
    }

    @Override
    public void onClick() {
        super.onClick();
        boolean requestedStop = ClashLiteVpnService.isRunning();
        if (isLocked()) {
            unlockAndRun(() -> perform(requestedStop));
        } else {
            perform(requestedStop);
        }
    }

    private void perform(boolean requestedStop) {
        try {
            // An unlock callback can race a notification or an app action.
            // Never invert a newer decision by issuing a blind toggle.
            if (requestedStop != ClashLiteVpnService.isRunning()) return;
            if (requestedStop) {
                startService(new Intent(this, ClashLiteVpnService.class)
                        .setAction(ClashLiteVpnService.ACTION_STOP));
                return;
            }
            if (AndroidBridge.isVpnPrepared(this) && NativeBridge.connectVpn(false)) return;
            // A cold service cannot call JNI yet. The private activity forwards
            // the tap to the same consent flow as the Compose power button.
            Intent launch = new Intent(this, TileEntryActivity.class);
            if (launch.resolveActivityInfo(getPackageManager(), 0) == null) {
                // The legacy comparison build has no Compose activity.
                launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
            }
            if (launch != null) launchActivity(launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        } catch (RuntimeException ignored) {
            // The device can revoke tile/foreground privileges while unlocking.
        } finally {
            syncTile();
        }
    }

    private void launchActivity(Intent launch) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            android.app.PendingIntent pi = android.app.PendingIntent.getActivity(
                    this,
                    0,
                    launch,
                    android.app.PendingIntent.FLAG_UPDATE_CURRENT
                            | android.app.PendingIntent.FLAG_IMMUTABLE);
            startActivityAndCollapse(pi);
        } else {
            launchBeforeAndroid14(launch);
        }
    }

    // The PendingIntent overload does not exist before API 34. Never call the old overload on 34+.
    @android.annotation.SuppressLint("StartActivityAndCollapseDeprecated")
    @SuppressWarnings("deprecation")
    private void launchBeforeAndroid14(Intent launch) {
        startActivityAndCollapse(launch);
    }

    private void syncTile() {
        Tile tile = getQsTile();
        if (tile == null) {
            return;
        }
        tile.setState(ClashLiteVpnService.isRunning() ? Tile.STATE_ACTIVE : Tile.STATE_INACTIVE);
        tile.setLabel(getApplicationInfo().loadLabel(getPackageManager()));
        tile.updateTile();
    }
}
