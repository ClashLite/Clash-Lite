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
        if (!ClashLiteVpnService.isRunning()
                && android.net.VpnService.prepare(this) != null) {
            Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
            if (launch != null) {
                launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                launchActivity(launch);
            }
            syncTile();
            return;
        }
        if (!NativeBridge.toggleVpnFromTile()) {
            Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
            if (launch != null) {
                launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                launchActivity(launch);
            }
        }
        syncTile();
    }

    @SuppressWarnings("deprecation")
    private void launchActivity(Intent launch) {
        if (Build.VERSION.SDK_INT >= 34) {
            android.app.PendingIntent pi = android.app.PendingIntent.getActivity(
                    this,
                    0,
                    launch,
                    android.app.PendingIntent.FLAG_UPDATE_CURRENT
                            | android.app.PendingIntent.FLAG_IMMUTABLE);
            startActivityAndCollapse(pi);
        } else {
            startActivityAndCollapse(launch);
        }
    }

    private void syncTile() {
        Tile tile = getQsTile();
        if (tile == null) {
            return;
        }
        tile.setState(ClashLiteVpnService.isRunning() ? Tile.STATE_ACTIVE : Tile.STATE_INACTIVE);
        tile.setLabel("Clash Lite");
        tile.updateTile();
    }
}
