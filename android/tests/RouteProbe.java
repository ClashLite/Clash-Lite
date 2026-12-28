package qa.fixture;

import android.app.Activity;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.os.Bundle;
import android.util.Log;

import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.Socket;

/** Two independent QA package identities. Test names and payloads are fixed. */
public final class RouteProbe extends Activity {
    private static final String TAG = "ClashRouteQA";

    @Override
    public void onCreate(Bundle saved) {
        super.onCreate(saved);
        if (!getIntent().getBooleanExtra("probe", false)) {
            finish();
            return;
        }
        new Thread(() -> {
            try {
                ConnectivityManager cm = getSystemService(ConnectivityManager.class);
                Network vpn = cm.getActiveNetwork();
                NetworkCapabilities caps = vpn == null ? null : cm.getNetworkCapabilities(vpn);
                if (vpn == null || caps == null || !vpn.equals(cm.getActiveNetwork())) {
                    Log.i(TAG, getPackageName() + " unavailable");
                    return;
                }
                if (!caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) {
                    Log.i(TAG, getPackageName() + " bypass");
                    return;
                }
                for (String host : new String[]{"one.test", "two.test", "direct.test"}) {
                    probe(cm, vpn, host);
                }
            } finally {
                runOnUiThread(this::finish);
            }
        }, "RouteProbe").start();
    }

    private void probe(ConnectivityManager cm, Network vpn, String host) {
        String label = getPackageName() + " " + host + " ";
        String phase = "dns";
        try {
            InetAddress target = null;
            for (InetAddress address : vpn.getAllByName(host)) {
                byte[] ip = address.getAddress();
                if (ip.length == 4 && (ip[0] & 255) == 198 && (ip[1] & 254) == 18) {
                    target = address;
                    break;
                }
            }
            if (target == null || !vpn.equals(cm.getActiveNetwork())) {
                Log.i(TAG, label + "no fixture address or VPN changed");
                return;
            }
            phase = "connect";
            try (Socket socket = vpn.getSocketFactory().createSocket()) {
                boolean direct = host.equals("direct.test");
                socket.connect(new InetSocketAddress(target, direct ? 19283 : 443), 4000);
                socket.setSoTimeout(4000);
                phase = "reply";
                socket.getOutputStream().write(65);
                int marker = socket.getInputStream().read();
                if (!vpn.equals(cm.getActiveNetwork())) {
                    Log.i(TAG, label + "VPN changed");
                    return;
                }
                boolean valid = direct ? marker == 92 : marker == 90 || marker == 91;
                Log.i(TAG, label + (valid ? "reply=" + marker : "invalid reply"));
            }
        } catch (Exception e) {
            Log.i(TAG, label + phase + " " + e.getClass().getSimpleName());
        }
    }
}
