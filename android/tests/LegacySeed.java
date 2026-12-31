package qa.fixture;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Context;
import android.content.SharedPreferences;
import android.os.Bundle;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import java.util.Base64;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;

/** A fresh, independent 0.1.x data fixture. It cannot read or overwrite the installed app. */
public final class LegacySeed extends Instrumentation {
    private static final String ID = "app.clashlite.qa.migration";
    private static final String ALIAS = "ClashLite.subscription.v1";
    private String scenario;

    @Override public void onCreate(Bundle args) {
        super.onCreate(args);
        scenario = args == null ? "normal" : args.getString("scenario", "normal");
        start();
    }

    @Override public void onStart() {
        Bundle status = new Bundle();
        try {
            Context context = getTargetContext();
            if (!ID.equals(context.getPackageName()) || !ID.equals(getContext().getPackageName())
                    || !("normal".equals(scenario) || "history".equals(scenario))) {
                throw new IllegalArgumentException();
            }
            seed(context);
            status.putString("fixture", "created " + scenario);
            finish(Activity.RESULT_OK, status);
        } catch (Exception failure) {
            status.putString("failure", failure.getClass().getSimpleName());
            finish(Activity.RESULT_CANCELED, status);
        }
    }

    private static String asset(Context context, String name) throws Exception {
        try (InputStream in = context.getAssets().open(name)) {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buf = new byte[4096];
            for (int n; (n = in.read(buf)) != -1; ) out.write(buf, 0, n);
            return out.toString("UTF-8");
        }
    }

    private static String seal(SecretKey key, String value) throws Exception {
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.ENCRYPT_MODE, key);
        byte[] payload = cipher.doFinal(value.getBytes(StandardCharsets.UTF_8));
        byte[] iv = cipher.getIV();
        if (iv.length != 12) throw new IllegalStateException();
        return Base64.getEncoder().encodeToString(
                ByteBuffer.allocate(iv.length + payload.length).put(iv).put(payload).array());
    }

    private void seed(Context context) throws Exception {
        SharedPreferences prefs = context.getSharedPreferences("demo", Context.MODE_PRIVATE);
        SharedPreferences appearance = context.getSharedPreferences("appearance", Context.MODE_PRIVATE);
        KeyStore store = KeyStore.getInstance("AndroidKeyStore");
        store.load(null);
        if (store.containsAlias(ALIAS) || !prefs.getAll().isEmpty() || !appearance.getAll().isEmpty()) {
            throw new IllegalStateException("fixture already exists");
        }
        KeyGenerator gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
        gen.init(new KeyGenParameterSpec.Builder(ALIAS,
                KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setKeySize(256).setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build());
        SecretKey key = gen.generateKey();
        JSONObject input = new JSONObject(asset(context, "legacy-profiles.json"));
        JSONArray rows = input.getJSONArray("profiles");
        for (int i = 0; i < rows.length(); i++) {
            JSONObject row = rows.getJSONObject(i);
            String profile = row.getString("config").replace("19181", "19281").replace("19182", "19282");
            row.remove("config");
            row.remove("url");
            row.put("interval", 0).put("dns", "");
            if (row.getInt("source") == 0) {
                row.put("payload", seal(key, profile));
                row.put("sealed", seal(key, "https://127.0.0.1:19285/legacy.yaml"));
            } else {
                row.put("sealed", seal(key, profile));
            }
            // Keep a provider unavailable at first launch. No public hosts or credentials.
            JSONArray sets = row.getJSONArray("ruleSets");
            for (int j = 0; j < sets.length(); j++) {
                JSONObject set = sets.getJSONObject(j);
                set.remove("url");
                set.put("link", seal(key, "https://127.0.0.1:19285/sample.txt"));
            }
        }
        JSONArray history = new JSONArray(asset(context, "legacy-history.json"));
        for (int i = 0; i < history.length(); i++) {
            JSONObject row = history.getJSONObject(i);
            String body = row.getString("config");
            row.remove("config");
            row.put("id", "history".equals(scenario) && i == 1 ? 4 : 3)
                    .put("source", 3).put("entries", new JSONArray().put(new JSONArray().put("fixture")))
                    .put(i == 0 ? "sealed" : "payload", seal(key, body));
        }
        if (!prefs.edit().putString("samples", rows.toString()).putString("versions.3", history.toString())
                .putInt("current", input.getInt("current")).putInt("mode", input.getInt("mode"))
                .putInt("lanPort", input.getInt("port")).putBoolean("ipv6", input.getBoolean("ipv6"))
                .putInt("sniff", input.getInt("sniff")).putInt("target", input.getInt("target"))
                .putInt("timeout", input.getInt("timeout")).putBoolean("app.auto", false)
                .putBoolean("app.beta", input.getBoolean("preview")).putString("app.mirror", input.getString("mirror"))
                .commit() || !appearance.edit().putInt("theme", input.getInt("theme"))
                .putInt("accent", input.getInt("accent")).putInt("language", input.getInt("language"))
                .putBoolean("minimalHome", input.getBoolean("minimal")).commit()) {
            throw new IllegalStateException();
        }
    }
}
