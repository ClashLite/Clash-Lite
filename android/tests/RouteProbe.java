package qa.fixture;

import android.app.Activity;
import android.content.Context;
import android.net.ConnectivityManager;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.os.Build;
import android.os.Bundle;
import android.util.Log;

import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.io.DataInputStream;
import java.io.OutputStream;
import java.util.Arrays;
import java.util.function.Consumer;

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
        boolean dual = getIntent().getBooleanExtra("dual", false);
        boolean resolver = getIntent().getBooleanExtra("resolver", false);
        boolean hold = getIntent().getBooleanExtra("hold", false);
        new Thread(() -> {
            try {
                run(this, resolver ? "resolver" : hold ? "hold" : dual ? "dual" : "routes",
                        text -> Log.i(TAG, text));
            } finally {
                runOnUiThread(this::finish);
            }
        }, "RouteProbe").start();
    }

    static void run(Context context, String check, Consumer<String> emit) {
        ConnectivityManager cm = context.getSystemService(ConnectivityManager.class);
        Network vpn = cm.getActiveNetwork();
        NetworkCapabilities caps = vpn == null ? null : cm.getNetworkCapabilities(vpn);
        if (vpn == null || caps == null || !vpn.equals(cm.getActiveNetwork())) {
            emit.accept(context.getPackageName() + " unavailable");
            return;
        }
        if (!caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) {
            emit.accept(context.getPackageName() + " bypass");
            return;
        }
        if ("resolver".equals(check)) {
            checkResolver(context, cm, vpn, emit);
            return;
        }
        if ("hold".equals(check)) {
            probe(context, cm, vpn, emit, "one.test", false, true);
            return;
        }
        if ("first".equals(check)) {
            probe(context, cm, vpn, emit, "one.test", false, false);
            return;
        }
        if ("traffic".equals(check)) {
            transfer(context, cm, vpn, emit);
            return;
        }
        if ("smart".equals(check)) {
            // Only the self-instrumentation runner can select this flow. The host
            // also checks the active profile and the closed loopback resolver.
            LinkProperties links = cm.getLinkProperties(vpn);
            if (links == null || (Build.VERSION.SDK_INT >= 28 && links.isPrivateDnsActive())
                    || links.getDnsServers().size() != 1
                    || !"172.19.0.2".equals(links.getDnsServers().get(0).getHostAddress())) {
                emit.accept(context.getPackageName() + " unexpected VPN resolver");
                return;
            }
            for (String name : new String[]{"qa-cn.bilibili.com", "qa-global.google.com"}) {
                probe(context, cm, vpn, emit, name, false, false);
            }
            return;
        }
        for (String host : new String[]{"one.test", "two.test", "direct.test"}) {
            probe(context, cm, vpn, emit, host, false, false);
        }
        if ("dual".equals(check)) {
            // Only documentation addresses. Never accept a target from an Intent.
            probe(context, cm, vpn, emit, "192.0.2.123", true, false);
            probe(context, cm, vpn, emit, "2001:db8::123", true, false);
        }
    }

    // Bounded synthetic traffic for the home graph. No retries, public server or user data.
    private static void transfer(Context context, ConnectivityManager cm, Network vpn, Consumer<String> emit) {
        String label = context.getPackageName() + " one.test ";
        try (Socket socket = vpn.getSocketFactory().createSocket()) {
            InetAddress target = fakeIp(vpn, "one.test");
            if (target == null || !vpn.equals(cm.getActiveNetwork())) {
                emit.accept(label + "no fixture address or VPN changed");
                return;
            }
            socket.connect(new InetSocketAddress(target, 443), 4000);
            socket.setSoTimeout(4000);
            socket.setTcpNoDelay(true);
            OutputStream out = socket.getOutputStream();
            DataInputStream in = new DataInputStream(socket.getInputStream());
            byte[] block = new byte[16384], reply = new byte[block.length];
            out.write('T');
            for (int i = 0; i < 128; ++i) {
                Arrays.fill(block, (byte)i);
                out.write(block);
                in.readFully(reply);
                if (!Arrays.equals(block, reply) || !vpn.equals(cm.getActiveNetwork())) {
                    emit.accept(label + "invalid payload or VPN changed");
                    return;
                }
            }
            int count = 128 * block.length;
            emit.accept(label + "sent=" + count + " received=" + count);
        } catch (Exception e) {
            emit.accept(label + e.getClass().getSimpleName());
        }
    }

    private static void checkResolver(Context context, ConnectivityManager cm, Network vpn, Consumer<String> emit) {
        // Use an excluded local name for real A/AAAA records. Normal .test
        // routes must still return fake addresses, as verified in probe().
        String label = context.getPackageName() + " resolver.home.arpa ";
        try {
            boolean v4 = false;
            boolean v6 = false;
            for (InetAddress ip : vpn.getAllByName("resolver.home.arpa")) {
                if (ip.equals(InetAddress.getByName("198.51.100.53"))) v4 = true;
                else if (ip.equals(InetAddress.getByName("2001:db8:53::1"))) v6 = true;
                else {
                    emit.accept(label + "unexpected answer");
                    return;
                }
            }
            emit.accept(label + (vpn.equals(cm.getActiveNetwork())
                    ? "A=" + v4 + " AAAA=" + v6 : "VPN changed"));
        } catch (Exception e) {
            emit.accept(label + e.getClass().getSimpleName());
        }
    }

    private static void probe(Context context, ConnectivityManager cm, Network vpn, Consumer<String> emit,
                              String host, boolean literal, boolean hold) {
        String label = context.getPackageName() + " " + host + " ";
        String phase = "dns";
        try {
            InetAddress target = literal ? InetAddress.getByName(host) : fakeIp(vpn, host);
            if (target == null || !vpn.equals(cm.getActiveNetwork())) {
                emit.accept(label + "no fixture address or VPN changed");
                return;
            }
            phase = "connect";
            try (Socket socket = vpn.getSocketFactory().createSocket()) {
                boolean direct = host.equals("direct.test") || host.startsWith("qa-");
                socket.connect(new InetSocketAddress(target, direct ? 19283 : 443), 4000);
                socket.setSoTimeout(4000);
                phase = "reply";
                socket.getOutputStream().write(hold ? 72 : 65);
                int marker = socket.getInputStream().read();
                if (!vpn.equals(cm.getActiveNetwork())) {
                    emit.accept(label + "VPN changed");
                    return;
                }
                boolean valid = (direct && marker == 92) || marker == 90 || marker == 91;
                if (!valid) {
                    emit.accept(label + (marker < 0 ? "closed" : "invalid reply"));
                    return;
                }
                emit.accept(label + "reply=" + marker);
                if (hold) {
                    phase = "hold";
                    for (int i = 0; i < 90 && vpn.equals(cm.getActiveNetwork()); ++i) {
                        if (socket.getInputStream().read() != marker) {
                            emit.accept(label + "closed after " + i + " pulses");
                            return;
                        }
                    }
                    emit.accept(label + "hold complete");
                }
            }
        } catch (Exception e) {
            String status = vpn.equals(cm.getActiveNetwork()) ? "same VPN" : "VPN changed";
            emit.accept(label + phase + " " + e.getClass().getSimpleName() + " " + status);
        }
    }

    private static InetAddress fakeIp(Network vpn, String host) throws java.net.UnknownHostException {
        for (InetAddress address : vpn.getAllByName(host)) {
            byte[] ip = address.getAddress();
            if (ip.length == 4 && (ip[0] & 255) == 198 && (ip[1] & 254) == 18) {
                return address;
            }
        }
        return null;
    }
}
