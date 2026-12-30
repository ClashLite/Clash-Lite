package app.clashlite.android;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.widget.Toast;
import java.io.File;
import java.util.Locale;
import java.util.concurrent.atomic.AtomicReference;

/** Ask before reading a shared document or making a subscription request. */
public final class ShareActivity extends Activity {
    // Single-use handoff also works when the NSH library has not loaded yet.
    private static final AtomicReference<String> pending = new AtomicReference<>();
    private final boolean zh = "zh".equals(Locale.getDefault().getLanguage());

    static String take() {
        String value = pending.getAndSet(null);
        return value == null ? "" : value;
    }

    @SuppressWarnings("deprecation")
    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        try {
            Intent input = getIntent();
            if (!Intent.ACTION_SEND.equals(input.getAction())) { finish(); return; }
            Uri uri = input.getParcelableExtra(Intent.EXTRA_STREAM);
            CharSequence extra = input.getCharSequenceExtra(Intent.EXTRA_TEXT);
            String text = extra == null ? "" : extra.toString().trim();
            if (uri == null ? text.isEmpty() || text.length() > 512 * 1024
                    : !"content".equals(uri.getScheme()) || uri.getAuthority() == null
                    || uri.getAuthority().startsWith(getPackageName() + ".")
                    || (input.getFlags() & Intent.FLAG_GRANT_READ_URI_PERMISSION) == 0) {
                fail();
                return;
            }
            boolean image = input.getType() != null && input.getType().startsWith("image/");
            String question = uri == null
                    ? (zh ? "导入分享的文本？订阅链接会发起网络请求。" : "Import shared text? Subscription URLs will be fetched.")
                    : (zh ? "读取分享的文件并导入订阅？" : "Read the shared file and import a subscription?");
            new AlertDialog.Builder(this)
                    .setTitle(zh ? "导入到 Clash Lite" : "Import into Clash Lite")
                    .setMessage(question)
                    .setNegativeButton(android.R.string.cancel, (d, w) -> finish())
                    .setOnCancelListener(d -> finish())
                    .setPositiveButton(zh ? "导入" : "Import", (d, w) -> {
                        if (uri == null) {
                            deliver("text:" + text, null);
                            return;
                        }
                        new Thread(() -> {
                            File file = FilePickerActivity.copyIncomingToCache(this, uri);
                            runOnUiThread(() -> {
                                if (file == null) { fail(); return; }
                                deliver((image ? "image:" : "file:") + file.getAbsolutePath(), file);
                            });
                        }, "clashlite-share").start();
                    }).show();
        } catch (RuntimeException invalid) {
            fail();
        }
    }

    private void deliver(String value, File file) {
        Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
        if (isFinishing() || isDestroyed() || launch == null || !pending.compareAndSet(null, value)) {
            if (file != null) file.delete();
            fail();
            return;
        }
        launch.addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        try {
            startActivity(launch);
            NativeBridge.uiState(true, false);
            finish();
        } catch (RuntimeException failed) {
            if (pending.compareAndSet(value, null) && file != null) file.delete();
            fail();
        }
    }

    private void fail() {
        Toast.makeText(this, zh ? "无法导入分享内容" : "Unable to import shared content", Toast.LENGTH_SHORT).show();
        finish();
    }
}
