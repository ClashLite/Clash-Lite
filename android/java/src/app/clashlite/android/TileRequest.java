package app.clashlite.android;

/** Short-lived UI-process handoff. Never persisted or kept across a reboot. */
final class TileRequest {
    private long issued;

    synchronized void arm(long now) { issued = now; }
    synchronized void cancel() { issued = 0; }

    // Some launchers deliver the same tile tap to MainActivity twice while
    // restoring its task. An empty duplicate must not consume the first request.
    static long merge(long pending, long issued, boolean launcher) {
        if (!launcher) return 0;
        return issued > 0 ? issued : pending;
    }

    synchronized long take(long now) {
        long id = issued;
        issued = 0;
        return id > 0 && now >= id && now - id <= 10000 ? id : 0;
    }
}
