package app.clashlite.android;

import java.lang.ref.WeakReference;
import java.util.concurrent.Executor;
import java.util.function.Consumer;

/** One VpnService can replace its descriptor while a Rust failure is queued. */
final class VpnOwner<T> {
    private static final class Lease<T> extends WeakReference<T> {
        final long generation;
        final Executor main;

        Lease(T service, long generation, Executor main) {
            super(service);
            this.generation = generation;
            this.main = main;
        }
    }

    private volatile Lease<T> current;
    private volatile int lastStop;

    // Bind and clear only on the service main thread.
    void bind(T service, long generation, Executor main) {
        current = new Lease<>(service, generation, main);
    }

    void clear(T service, String reason, boolean engineExiting) {
        Lease<T> lease = current;
        if (lease == null || lease.get() != service) return;
        // Share only closed categories with logs.rs. Never export a raw callback.
        if (engineExiting) lastStop = 1;
        else if ("revoked".equals(reason)) lastStop = 2;
        else if ("stopped".equals(reason)) lastStop = 3;
        else if ("backend_stop".equals(reason)) lastStop = 4;
        else if ("destroyed".equals(reason)) lastStop = 5;
        else lastStop = 6;
        current = null;
    }

    // Bits 0 and 1 are the current interface and ready forwarder, respectively.
    int diagnostic(boolean running) {
        return (current == null ? 0 : 1) | (running ? 2 : 0) | (lastStop << 2);
    }

    // Called on the Rust worker. Never start another service to shut an old one down.
    void failed(long generation, Consumer<T> stop) {
        Lease<T> lease = current;
        if (lease == null || generation == 0 || generation != lease.generation) return;
        lease.main.execute(() -> {
            if (current != lease) return;
            T service = lease.get();
            if (service != null) stop.accept(service);
        });
    }
}
