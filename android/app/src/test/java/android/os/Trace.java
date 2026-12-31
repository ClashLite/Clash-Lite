package android.os;

// 仅供本机 JVM 的 Compose 测试。保留其他 Android 框架方法的未模拟错误。
public final class Trace {
    private Trace() {}
    public static void beginSection(String name) {}
    public static void endSection() {}
}
