package app.clashlite.android;

import java.lang.ref.WeakReference;

/** Mutations run under the Concord lock. Native callback threads only read service(). */
final class TunnelSession<S> {
    interface Command {
        void run() throws Exception;
    }

    private final Command stop;
    private final Command resume;
    private volatile WeakReference<S> service = new WeakReference<>(null);
    private Object owner;
    private boolean pendingStop;

    TunnelSession(Command stop, Command resume) {
        this.stop = stop;
        this.resume = resume;
    }

    S service() { return service.get(); }
    boolean needsStop() { return pendingStop; }

    void attach(Object token, S vpn, Command start) throws Exception {
        // A failed RPC leaves the native state unknown. Stop it before adopting
        // another descriptor, even if Android already destroyed the old service.
        if (pendingStop) shutdown();
        owner = token;
        service = new WeakReference<>(vpn);
        pendingStop = true;
        try {
            start.run();
        } catch (Exception failure) {
            try {
                detach(token);
            } catch (Exception cleanup) {
                if (cleanup != failure) failure.addSuppressed(cleanup);
            }
            throw failure;
        }
    }

    void detach(Object token) throws Exception {
        if (owner == null || owner != token) return;
        shutdown();
        // tun.stop ends the local mixed-port listeners as well.
        resume.run();
    }

    void shutdown() throws Exception {
        try {
            if (pendingStop) stop.run();
            pendingStop = false;
        } finally {
            owner = null;
            service.clear();
        }
    }
}
