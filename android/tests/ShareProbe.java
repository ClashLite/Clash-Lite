package qa.fixture;

import android.app.Activity;
import android.content.ClipData;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;

/** Sends only fixed local fixtures and only to the independent Dev package. */
public final class ShareProbe extends Activity {
    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        String sample = getIntent().getStringExtra("sample");
        Intent share = new Intent(Intent.ACTION_SEND).setClassName(
            "app.clashlite.android", "app.clashlite.MainActivity");
        if ("text".equals(sample)) {
            share.setType("text/plain").putExtra(Intent.EXTRA_TEXT, "http://127.0.0.1:19280/select-a.yaml");
        } else if ("path".equals(sample)) {
            share.setType("text/plain").putExtra(Intent.EXTRA_TEXT, "file:/not-a-subscription.yaml");
        } else if (FixtureProvider.permitted(sample)) {
            Uri uri = Uri.parse("content://" + getPackageName() + ".fixtures/" + sample);
            share.setType(FixtureProvider.mime(sample));
            share.setClipData(ClipData.newRawUri("ClashLite QA", uri));
            share.putExtra(Intent.EXTRA_STREAM, uri);
            share.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        } else {
            finish();
            return;
        }
        startActivity(share);
        finish();
    }
}
