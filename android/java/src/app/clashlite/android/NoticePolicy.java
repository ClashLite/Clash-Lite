package app.clashlite.android;

/** Android-independent policy shared by the live service and boot receiver. */
final class NoticePolicy {
    private NoticePolicy() {}

    static boolean useChinese(int language, String system) {
        return language == 1 || (language != 2 && "zh".equals(system));
    }

    static boolean mayRemind(boolean optedIn, boolean prepared, boolean running, boolean allowed) {
        return optedIn && prepared && !running && allowed;
    }
}
