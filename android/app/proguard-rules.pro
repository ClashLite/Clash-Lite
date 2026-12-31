# Classes and callbacks resolved by name in src/platform/android.rs and native/concord.c.
-keep class app.clashlite.android.AndroidBridge { public static *; }
-keep class app.clashlite.android.NetworkProbe { public *; }
-keep class app.clashlite.android.Concord { *; }
-keep class app.clashlite.android.NativeBridge { native <methods>; }
-keep class app.clashlite.android.RustRuntime { native <methods>; }
-keep class hev.htproxy.TProxyService { *; }
