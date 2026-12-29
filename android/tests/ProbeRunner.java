package qa.fixture;

import android.app.Activity;
import android.app.Instrumentation;
import android.os.Bundle;

/** Runs only within the fixture APK itself, with its own application UID. */
public final class ProbeRunner extends Instrumentation {
    private String check;

    @Override public void onCreate(Bundle args) {
        super.onCreate(args);
        check = args == null ? "routes" : args.getString("check", "routes");
        start();
    }

    @Override public void onStart() {
        Bundle result = new Bundle();
        StringBuilder replies = new StringBuilder();
        RouteProbe.run(getTargetContext(), check, line -> {
            replies.append(line).append('\n');
            Bundle progress = new Bundle();
            progress.putString("observation", line);
            sendStatus(0, progress);
        });
        result.putString("observations", replies.toString());
        finish(Activity.RESULT_OK, result);
    }
}
