package app.clashlite.android;

import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Build;
import android.service.quicksettings.Tile;
import android.service.quicksettings.TileService;
import java.io.File;
import java.io.IOException;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;

/** Quick Settings tile that reflects and toggles the Clash Lite VPN state. */
public final class ClashLiteTileService extends TileService {
    public static final String PLACEMENT_CHANGED = "app.clashlite.tile.PLACEMENT_CHANGED";
    private static final ThreadPoolExecutor PLACEMENT = new ThreadPoolExecutor(
            0, 1, 5, TimeUnit.SECONDS, new LinkedBlockingQueue<>(), r -> new Thread(r, "tile-state"));

    // The UI and TileService live in different processes. A private, unbacked marker
    // avoids stale SharedPreferences caches and never needs the system's tile list.
    private static File marker(Context context) {
        return new File(context.getNoBackupFilesDir(), "qs-tile-added");
    }

    public static boolean isPlaced(Context context) {
        return isAvailable(context) && marker(context).isFile();
    }

    public static void recordPlacement(Context context, boolean added) {
        Context app = context.getApplicationContext();
        PLACEMENT.execute(() -> {
            try {
                File file = marker(app);
                boolean changed = added && isAvailable(app) ? file.createNewFile() : file.delete();
                if (changed) app.sendBroadcast(new Intent(PLACEMENT_CHANGED).setPackage(app.getPackageName()));
            } catch (IOException | RuntimeException ignored) {
                // A subsequent system callback can refresh the indicator.
            }
        });
    }

    public static boolean isAvailable(Context context) {
        int state = context.getPackageManager().getComponentEnabledSetting(
                new ComponentName(context, ClashLiteTileService.class));
        return state == PackageManager.COMPONENT_ENABLED_STATE_DEFAULT
                || state == PackageManager.COMPONENT_ENABLED_STATE_ENABLED;
    }

    // Only change this package's tile. The VPN runs in the same process as the tile.
    public static boolean setAvailable(Context context, boolean available) {
        if (isAvailable(context) != available) {
            context.getPackageManager().setComponentEnabledSetting(
                    new ComponentName(context, ClashLiteTileService.class),
                    available ? PackageManager.COMPONENT_ENABLED_STATE_DEFAULT
                              : PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                    PackageManager.DONT_KILL_APP);
        }
        boolean applied = isAvailable(context) == available;
        if (applied && !available) recordPlacement(context, false);
        return applied;
    }

    @Override public void onTileAdded() {
        super.onTileAdded();
        recordPlacement(this, true);
    }

    @Override public void onTileRemoved() {
        super.onTileRemoved();
        recordPlacement(this, false);
    }

    @Override
    public void onStartListening() {
        super.onStartListening();
        // Upgrades do not replay onTileAdded for a tile already on the panel.
        if (getQsTile() != null) recordPlacement(this, true);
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
            if (!isAvailable(this) || requestedStop != ClashLiteVpnService.isRunning()) return;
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
