package qa.fixture;

import android.app.Activity;
import android.app.Instrumentation;
import android.net.ConnectivityManager;
import android.net.Network;
import android.os.Build;
import android.os.Bundle;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicReference;

/** Runs only within the fixture APK itself, with its own application UID. */
public final class ProbeRunner extends Instrumentation {
    private String check;

    @Override public void onCreate(Bundle args) {
        super.onCreate(args);
        check = args == null ? "routes" : args.getString("check", "routes");
        start();
    }

    // A fresh instrumentation process may still have the cached UID's blocked
    // policy. Wait for Android's access decision *before* the first request.
    // Never retry a failed lookup or change the VPN or system network policy.
    private boolean awaitNetwork() throws InterruptedException {
        ConnectivityManager manager = getTargetContext().getSystemService(ConnectivityManager.class);
        CountDownLatch ready = new CountDownLatch(1);
        AtomicReference<Network> allowed = new AtomicReference<>();
        ConnectivityManager.NetworkCallback listener = new ConnectivityManager.NetworkCallback() {
            @Override public void onAvailable(Network network) {
                // API 26–28 do not deliver onBlockedStatusChanged. RouteProbe checks
                // the active network and VPN transport again before any request.
                if (Build.VERSION.SDK_INT < 29 && allowed.compareAndSet(null, network)) ready.countDown();
            }

            @Override public void onBlockedStatusChanged(Network network, boolean blocked) {
                if (!blocked && allowed.compareAndSet(null, network)) ready.countDown();
            }
        };
        manager.registerDefaultNetworkCallback(listener);
        try {
            return ready.await(5, TimeUnit.SECONDS) && allowed.get().equals(manager.getActiveNetwork());
        } finally {
            manager.unregisterNetworkCallback(listener);
        }
    }

    @Override public void onStart() {
        Bundle result = new Bundle();
        try {
            if (!awaitNetwork()) {
                result.putString("failure", "network not ready");
                finish(Activity.RESULT_CANCELED, result);
                return;
            }
        } catch (InterruptedException interrupted) {
            Thread.currentThread().interrupt();
            finish(Activity.RESULT_CANCELED, result);
            return;
        }
        StringBuilder replies = new StringBuilder();
        RouteProbe.run(getTargetContext(), check, line -> {
            replies.append(line).append('\n');
            Bundle progress = new Bundle();
            progress.putString("observation", line);
            sendStatus(0, progress);
        });
        result.putString("observations", replies.toString());
        finish(Activity.RESULT_OK, result);
    }
}
