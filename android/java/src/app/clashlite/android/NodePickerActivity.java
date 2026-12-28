package app.clashlite.android;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;

/** Private notification destination. The user picks a node in the regular node list. */
public final class NodePickerActivity extends Activity {
    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
        if (launch != null) {
            NativeBridge.uiState(true, true);
            launch.addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP);
            startActivity(launch);
        }
        finish();
    }
}
