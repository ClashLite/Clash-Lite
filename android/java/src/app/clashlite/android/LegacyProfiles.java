package app.clashlite.android;

import android.content.Context;
import android.content.SharedPreferences;

import org.json.JSONArray;
import org.json.JSONObject;

import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import java.util.Base64;

import javax.crypto.Cipher;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/** Reads only this application's own 0.1.x preferences on an in-place upgrade. */
final class LegacyProfiles {
    private LegacyProfiles() {}

    static String snapshot(Context context) throws Exception {
        if (!"app.clashlite".equals(context.getPackageName())) return "";
        SharedPreferences old = context.getSharedPreferences("demo", Context.MODE_PRIVATE);
        SharedPreferences appearance = context.getSharedPreferences("appearance", Context.MODE_PRIVATE);
        if (!old.contains("samples") && appearance.getAll().isEmpty()) return "";
        JSONArray items = new JSONArray(old.getString("samples", "[]"));
        JSONArray profiles = new JSONArray();
        SecretKey key = null;
        int total = 0;
        for (int i = 0; i < items.length(); i++) {
            JSONObject item = items.getJSONObject(i);
            if (!item.has("entries")) continue; // Legacy demo cards.
            if (key == null) {
                KeyStore store = KeyStore.getInstance("AndroidKeyStore");
                store.load(null);
                key = (SecretKey) store.getKey("ClashLite.subscription.v1", null);
                if (key == null) throw new IllegalStateException("legacy key unavailable");
            }
            int source = item.getInt("source");
            String body = item.optString("payload", "");
            String link = item.optString("sealed", "");
            if (body.isEmpty() && (source == 2 || source == 3)) body = link;
            total = Math.addExact(total, Math.addExact(body.length(), link.length()));
            if (total > 48 * 1024 * 1024) throw new IllegalStateException("legacy snapshot too large");
            item.remove("sealed");
            item.remove("payload");
            item.remove("url");
            item.put("config", decode(body, key));
            if (source == 0 && !link.isEmpty()) item.put("url", decode(link, key));
            JSONArray sets = item.optJSONArray("ruleSets");
            if (sets != null) {
                for (int j = 0; j < sets.length(); j++) {
                    JSONObject set = sets.getJSONObject(j);
                    String sealed = set.getString("link");
                    total = Math.addExact(total, sealed.length());
                    if (total > 48 * 1024 * 1024) throw new IllegalStateException("legacy snapshot too large");
                    // The shared rule-provider loader verifies and refreshes the source.
                    // Never forward cached provider contents or an unsealed URL fallback.
                    set.remove("payload");
                    set.remove("link");
                    set.put("url", decode(sealed, key));
                }
            }
            profiles.put(item);
        }
        return new JSONObject().put("profiles", profiles)
                .put("current", old.getInt("current", 1))
                .put("mode", old.getInt("mode", 0))
                .put("theme", appearance.getInt("theme", 0))
                .put("accent", appearance.getInt("accent", 0))
                .put("language", appearance.getInt("language", 0))
                .put("minimal", appearance.getBoolean("minimalHome", false))
                .toString();
    }

    // Same authenticated envelope as 0.1.x LinkVault. Never create or replace
    // the legacy key on a read failure, and never log the exception payload.
    static String decode(String value, SecretKey key) throws Exception {
        byte[] bytes = Base64.getDecoder().decode(value);
        if (bytes.length < 28) throw new IllegalArgumentException("invalid legacy envelope");
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.DECRYPT_MODE, key, new GCMParameterSpec(128, bytes, 0, 12));
        byte[] clear = cipher.doFinal(bytes, 12, bytes.length - 12);
        try {
            return StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(clear)).toString();
        } finally {
            java.util.Arrays.fill(clear, (byte) 0);
        }
    }
}
