package app.clashlite.android;

import android.net.ConnectivityManager;
import android.net.InetAddresses;
import android.net.VpnService;
import android.os.Build;
import android.os.ParcelFileDescriptor;
import android.util.Log;

import java.net.InetSocketAddress;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicLong;

import org.json.JSONArray;
import org.json.JSONObject;

/** Android TUN owner. Rust still builds the profile and drives the shared controller. */
final class Concord {
    private static volatile Concord current;
    private static final AtomicLong generations = new AtomicLong();
    final long generation = generations.incrementAndGet();
    private static final java.util.concurrent.ExecutorService tunnels =
            java.util.concurrent.Executors.newSingleThreadExecutor();

    static Concord current() {
        return current;
    }

    static synchronized long launch(String home, String profile, String address, String secret)
            throws Exception {
        if (current != null) throw new IllegalStateException("engine busy");
        System.loadLibrary("concord_mobile");
        System.loadLibrary("lite");
        Concord next = new Concord();
        try {
            next.start(home, profile, address, secret);
            current = next;
            return next.generation;
        } catch (Exception error) {
            next.close();
            throw error;
        }
    }

    static synchronized void shutdown(long generation) {
        Concord core = current;
        if (core == null || core.generation != generation) return;
        current = null;
        try {
            // The traffic subscription can outlive its engine. Invalidate only this run.
            NativeBridge.nativeOnEmbeddedStopped(generation);
        } finally {
            core.close();
        }
    }

    // Never wait for the Rust RPC on Android's main thread. A late stop must
    // not close a replacement tunnel, even when the service instance survives.
    private final TunnelSession<VpnService> tunnel = new TunnelSession<>(
            () -> call("tun.stop", obj()), () -> call("engine.start", obj()));

    void attach(VpnService vpn, ParcelFileDescriptor iface, int mtu, boolean ipv6,
            Runnable started, Runnable failed) {
        tunnels.execute(() -> {
            synchronized (Concord.class) {
                if (current != this) {
                    failed.run();
                    return;
                }
                try {
                    tunnel.attach(iface, vpn, () -> startTunnel(iface, mtu, ipv6));
                    started.run();
                } catch (Exception failure) {
                    failed.run();
                }
            }
        });
    }

    private void startTunnel(ParcelFileDescriptor iface, int mtu, boolean ipv6) throws Exception {
        try (ParcelFileDescriptor dup = ParcelFileDescriptor.dup(iface.getFileDescriptor())) {
            JSONArray addresses = new JSONArray().put(VpnAddresses.V4 + "/" + VpnAddresses.V4_PREFIX);
            if (ipv6) addresses.put(VpnAddresses.V6 + "/" + VpnAddresses.V6_PREFIX);
            long handle = adopt(dup.detachFd());
            if (handle == 0) throw new IllegalStateException("adopt");
            call("tun.start", obj("source", obj("kind", "inherited", "handle", handle),
                    "address", addresses, "mtu", mtu, "dns", new JSONArray().put("172.19.0.2")));
        }
    }

    void detach(ParcelFileDescriptor iface) {
        tunnels.execute(() -> {
            synchronized (Concord.class) {
                if (current != this) return;
                try {
                    tunnel.detach(iface);
                } catch (Exception failure) {
                    Log.w("ClashLite", "Concord tunnel stop failed");
                }
            }
        });
    }

    private native long open();
    private native boolean send(long session, byte[] bytes);
    private native long adopt(int fd);
    private native void closeSession(long session);

    private final AtomicLong seq = new AtomicLong();
    private final ConcurrentHashMap<Long, CompletableFuture<JSONObject>> replies = new ConcurrentHashMap<>();
    private long session;

    private boolean protectSocket(int fd) {
        VpnService vpn = tunnel.service();
        return vpn != null && vpn.protect(fd);
    }

    @android.annotation.TargetApi(29)
    private static InetSocketAddress socket(String addr) {
        int colon = addr.lastIndexOf(':');
        String host = addr.startsWith("[") ? addr.substring(1, colon - 1) : addr.substring(0, colon);
        return new InetSocketAddress(InetAddresses.parseNumericAddress(host),
                Integer.parseInt(addr.substring(colon + 1)));
    }

    private int resolveUid(int protocol, String source, String target) {
        VpnService vpn = tunnel.service();
        if (Build.VERSION.SDK_INT < 29 || vpn == null || (protocol != 6 && protocol != 17)) return -1;
        try {
            return vpn.getSystemService(ConnectivityManager.class)
                    .getConnectionOwnerUid(protocol, socket(source), socket(target));
        } catch (RuntimeException ignored) {
            return -1;
        }
    }

    private byte[] resolvePackage(int uid) {
        VpnService vpn = tunnel.service();
        if (vpn == null || uid < 0) return null;
        String[] names = vpn.getPackageManager().getPackagesForUid(uid);
        return names != null && names.length == 1 ? names[0].getBytes(StandardCharsets.UTF_8) : null;
    }

    private void receive(byte[] bytes) {
        try {
            JSONObject reply = new JSONObject(new String(bytes, StandardCharsets.UTF_8));
            CompletableFuture<JSONObject> pending = replies.get(reply.optLong("id", -1));
            if (pending != null) pending.complete(reply);
        } catch (org.json.JSONException ignored) {
            // The RPC body may contain private data.
        }
    }

    private static JSONObject obj(Object... pairs) throws Exception {
        JSONObject o = new JSONObject();
        for (int i = 0; i < pairs.length; i += 2) o.put((String) pairs[i], pairs[i + 1]);
        return o;
    }

    private JSONObject call(String method, JSONObject params) throws Exception {
        long id = seq.incrementAndGet();
        CompletableFuture<JSONObject> pending = new CompletableFuture<>();
        replies.put(id, pending);
        try {
            JSONObject request = obj("jsonrpc", "2.0", "id", id, "method", method, "params", params);
            if (!send(session, request.toString().getBytes(StandardCharsets.UTF_8)))
                throw new IllegalStateException(method);
            JSONObject reply = pending.get(15, TimeUnit.SECONDS);
            if (reply.has("error")) {
                int code = reply.getJSONObject("error").optInt("code");
                // The RPC method is internal. Never log parameters or error bodies.
                Log.w("ClashLite", "Concord " + method + " failed (" + code + ")");
                throw new IllegalStateException(method + " " + code);
            }
            return reply.getJSONObject("result");
        } finally {
            replies.remove(id);
        }
    }

    void start(String home, String profile, String address, String secret) throws Exception {
        session = open();
        if (session == 0) throw new IllegalStateException("open");
        call("core.hello", obj("protocol", obj("min", 1, "max", 1),
                "client", obj("name", "ClashLite", "version", "1")));
        call("core.init", obj("home", home, "sdkInt", Build.VERSION.SDK_INT));
        JSONObject host = obj("externalController", address, "secret", secret);
        JSONObject result = call("config.apply", obj("source", obj("whole",
                obj("path", profile, "host", host))));
        // +5 removed the optional digest. A successful RPC alone is not proof
        // that the requested profile, rather than the empty fallback, is live.
        JSONObject active = call("config.general", obj());
        if (result.optJSONArray("warnings") == null
                || !AppliedProfile.accepts(active.opt("seq"), active.opt("ipv6"), active.opt("fellBack"))) {
            throw new IllegalStateException("profile rejected");
        }
        call("engine.start", obj());
    }

    // Keep the wire checks independent from the Android JSON and JNI runtime.
    static final class AppliedProfile {
        static boolean accepts(Object seq, Object ipv6, Object fellBack) {
            // Concord omits fellBack when false. JSON null is a separate sentinel.
            return (seq instanceof Long || seq instanceof Integer) && ((Number) seq).longValue() >= 0
                    && ipv6 instanceof Boolean && (fellBack == null || Boolean.FALSE.equals(fellBack));
        }
    }

    void close() {
        if (session == 0) return;
        try {
            if (tunnel.needsStop()) tunnel.shutdown();
            else call("engine.stop", obj());
        } catch (Exception ignored) {
            Log.w("ClashLite", "Concord stop failed");
        } finally {
            closeSession(session);
            session = 0;
        }
    }
}
