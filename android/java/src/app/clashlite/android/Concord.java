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
    private static final java.util.concurrent.ExecutorService tunnels =
            java.util.concurrent.Executors.newSingleThreadExecutor();

    static Concord current() {
        return current;
    }

    static synchronized void launch(String home, String profile, String address, String secret)
            throws Exception {
        if (current != null) throw new IllegalStateException("engine busy");
        System.loadLibrary("concord_mobile");
        System.loadLibrary("lite");
        Concord next = new Concord();
        try {
            next.start(home, profile, address, secret);
            current = next;
        } catch (Exception error) {
            next.close();
            throw error;
        }
    }

    static synchronized void shutdown() {
        Concord core = current;
        current = null;
        if (core != null) core.close();
    }

    // Never wait for the Rust RPC on Android's main thread. A late stop must
    // not close a replacement tunnel, even when the service instance survives.
    private ParcelFileDescriptor owner;

    void attach(VpnService vpn, ParcelFileDescriptor iface, int mtu, boolean ipv6,
            Runnable started, Runnable failed) {
        tunnels.execute(() -> {
            synchronized (Concord.class) {
                if (current != this) {
                    failed.run();
                    return;
                }
                try (ParcelFileDescriptor dup = ParcelFileDescriptor.dup(iface.getFileDescriptor())) {
                    if (owner != null) call("tun.stop", obj());
                    service = vpn;
                    owner = iface;
                    JSONArray addresses = new JSONArray().put("172.19.0.1/30");
                    if (ipv6) addresses.put("fdfe:dcba:9876::1/126");
                    long handle = adopt(dup.detachFd());
                    if (handle == 0) throw new IllegalStateException("adopt");
                    call("tun.start", obj("source", obj("kind", "inherited", "handle", handle),
                            "address", addresses, "mtu", mtu, "dns", new JSONArray().put("172.19.0.2")));
                    started.run();
                } catch (Exception failure) {
                    failed.run();
                }
            }
        });
    }

    void detach(ParcelFileDescriptor iface) {
        tunnels.execute(() -> {
            synchronized (Concord.class) {
                if (current != this || owner != iface) return;
                try {
                    call("tun.stop", obj());
                    service = null;
                    owner = null;
                    // tun.stop also ends local mixed-port listeners.
                    call("engine.start", obj());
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
    private volatile VpnService service;
    private long session;

    private boolean protectSocket(int fd) {
        VpnService vpn = service;
        return vpn != null && vpn.protect(fd);
    }

    private static InetSocketAddress socket(String addr) {
        int colon = addr.lastIndexOf(':');
        String host = addr.startsWith("[") ? addr.substring(1, colon - 1) : addr.substring(0, colon);
        return new InetSocketAddress(InetAddresses.parseNumericAddress(host),
                Integer.parseInt(addr.substring(colon + 1)));
    }

    private int resolveUid(int protocol, String source, String target) {
        VpnService vpn = service;
        if (Build.VERSION.SDK_INT < 29 || vpn == null || (protocol != 6 && protocol != 17)) return -1;
        try {
            return vpn.getSystemService(ConnectivityManager.class)
                    .getConnectionOwnerUid(protocol, socket(source), socket(target));
        } catch (RuntimeException ignored) {
            return -1;
        }
    }

    private byte[] resolvePackage(int uid) {
        VpnService vpn = service;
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
            if (reply.has("error")) throw new IllegalStateException(method + " " +
                    reply.getJSONObject("error").optInt("code"));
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
        if (!result.has("digest")) throw new IllegalStateException("profile rejected");
        call("engine.start", obj());
    }

    void close() {
        if (session == 0) return;
        try {
            call(service == null ? "engine.stop" : "tun.stop", obj());
        } catch (Exception ignored) {
            Log.w("ClashLite", "Concord stop failed");
        } finally {
            service = null;
            closeSession(session);
            session = 0;
        }
    }
}
