package app.clashlite.android;

import android.app.Activity;
import android.app.Application;
import android.content.Context;
import android.content.Intent;
import android.os.Bundle;

/** Observe only the launcher. Document and permission helpers are not NSH surfaces. */
final class UiLifecycle implements Application.ActivityLifecycleCallbacks {
    private static boolean registered;
    private final String launcher;

    private UiLifecycle(String launcher) {
        this.launcher = launcher;
    }

    static synchronized void install(Context context) {
        if (registered) return;
        Context app = context.getApplicationContext();
        if (!(app instanceof Application)) return;
        Intent launch = app.getPackageManager().getLaunchIntentForPackage(app.getPackageName());
        if (launch == null || launch.getComponent() == null) return;
        ((Application) app).registerActivityLifecycleCallbacks(
                new UiLifecycle(launch.getComponent().getClassName()));
        registered = true;
    }

    @Override public void onActivityResumed(Activity a) {
        if (launcher.equals(a.getComponentName().getClassName())) NativeBridge.uiState(true, false);
    }

    @Override public void onActivityStopped(Activity a) {
        if (launcher.equals(a.getComponentName().getClassName()) && !a.isChangingConfigurations()) {
            NativeBridge.uiState(false, false);
        }
    }

    @Override public void onActivityCreated(Activity a, Bundle b) {}
    @Override public void onActivityStarted(Activity a) {}
    @Override public void onActivityPaused(Activity a) {}
    @Override public void onActivitySaveInstanceState(Activity a, Bundle b) {}
    @Override public void onActivityDestroyed(Activity a) {}
}
