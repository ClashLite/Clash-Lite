package app.clashlite.android;

import android.os.ParcelFileDescriptor;
import java.lang.reflect.Method;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * Lightweight JNI bridge to {@code hev.htproxy.TProxyService} bundled inside
 * {@code android/libs/hev-socks5-tunnel.aar}.
 *
 * <p>All start/stop calls serialize on a single daemon thread so the main
 * thread never blocks and a stop queued immediately after start always wins.
 * The tunnel receives its own {@link ParcelFileDescriptor#dup()} duplicate,
 * closed only after {@code TProxyStopService} returns.</p>
 */
public final class Tun2SocksBridge {
    private static final String TPROXY_CLASS = "hev.htproxy.TProxyService";

    private static final ExecutorService EXECUTOR = Executors.newSingleThreadExecutor(r -> {
        Thread t = new Thread(r, "clashlite-tun2socks");
        t.setDaemon(true);
        return t;
    });

    private static volatile boolean running;
    private static Boolean availableCache;
    private static ParcelFileDescriptor tunnelFd;

    private Tun2SocksBridge() {}

    public static synchronized boolean isAvailable() {
        if (availableCache != null) {
            return availableCache;
        }
        try {
            Class.forName(TPROXY_CLASS, false, Tun2SocksBridge.class.getClassLoader());
            availableCache = Boolean.TRUE;
        } catch (Throwable ignored) {
            availableCache = Boolean.FALSE;
        }
        return availableCache;
    }

    public static boolean isRunning() {
        return running;
    }

    private static Class<?> loadTProxyClass() {
        if (!isAvailable()) {
            return null;
        }
        try {
            return Class.forName(TPROXY_CLASS);
        } catch (Throwable ignored) {
            return null;
        }
    }

    public static void startAsync(
            String configPath,
            ParcelFileDescriptor tun,
            Runnable onStarted,
            Runnable onFailure) {
        final ParcelFileDescriptor dup;
        try {
            dup = tun.dup();
        } catch (Throwable ignored) {
            onFailure.run();
            return;
        }
        EXECUTOR.execute(() -> {
            stopOnExecutor();
            Class<?> cls = loadTProxyClass();
            if (cls == null) {
                closeQuietly(dup);
                onFailure.run();
                return;
            }
            boolean started;
            try {
                Method start = cls.getMethod("TProxyStartService", String.class, int.class);
                Object result = start.invoke(null, configPath, dup.getFd());
                started = !Boolean.FALSE.equals(result);
            } catch (Throwable ignored) {
                started = false;
            }
            if (!started) {
                closeQuietly(dup);
                onFailure.run();
                return;
            }
            tunnelFd = dup;
            running = true;
            try {
                Thread.sleep(300L);
            } catch (InterruptedException ignored) {
                Thread.currentThread().interrupt();
            }
            if (Boolean.FALSE.equals(isRunningNative(cls))) {
                stopOnExecutor();
                onFailure.run();
                return;
            }
            onStarted.run();
        });
    }

    public static void stopAsync() {
        if (!isAvailable()) {
            return;
        }
        EXECUTOR.execute(Tun2SocksBridge::stopOnExecutor);
    }

    private static void stopOnExecutor() {
        ParcelFileDescriptor fd = tunnelFd;
        if (fd == null) {
            return;
        }
        tunnelFd = null;
        running = false;
        try {
            Class<?> cls = loadTProxyClass();
            if (cls != null) {
                cls.getMethod("TProxyStopService").invoke(null);
            }
        } catch (Throwable ignored) {
            // Best-effort shutdown.
        }
        closeQuietly(fd);
    }

    private static Boolean isRunningNative(Class<?> cls) {
        try {
            Object val = cls.getMethod("TProxyIsRunning").invoke(null);
            return val instanceof Boolean ? (Boolean) val : null;
        } catch (Throwable ignored) {
            return null;
        }
    }

    private static void closeQuietly(ParcelFileDescriptor fd) {
        try {
            fd.close();
        } catch (Throwable ignored) {
            // Ignore close failures during teardown.
        }
    }
}
