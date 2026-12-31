package app.clashlite.android;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;

/** Private notification destination. The user picks a node in the regular node list. */
public final class NodePickerActivity extends Activity {
    public static final String SHOW_NODES = "app.clashlite.android.showNodes";

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
        if (launch != null) {
            // The NSH host has a native UI. The Compose process reads only the intent.
            NativeBridge.uiState(true, true);
            launch.putExtra(SHOW_NODES, true);
            launch.addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP);
            startActivity(launch);
        }
        finish();
    }
}
