package app.clashlite.android;

/** Android-independent policy shared by the live service and boot receiver. */
final class NoticePolicy {
    private NoticePolicy() {}

    static boolean useChinese(int language, String system) {
        return language == 1 || (language != 2 && "zh".equals(system));
    }

    enum Update { SKIP, SEEN, POST }

    static Update offer(boolean automatic, boolean visible, boolean permitted, String version, String last) {
        if (!automatic || version == null || version.isEmpty() || version.equals(last)) return Update.SKIP;
        if (visible) return Update.SEEN;
        return permitted ? Update.POST : Update.SKIP;
    }

    static boolean mayRemind(boolean optedIn, boolean prepared, boolean running, boolean allowed) {
        return optedIn && prepared && !running && allowed;
    }
}
