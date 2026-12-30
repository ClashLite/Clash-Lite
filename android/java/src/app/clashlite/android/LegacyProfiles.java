package app.clashlite.android;

import android.content.Context;
import android.content.SharedPreferences;

import org.json.JSONArray;
import org.json.JSONObject;

import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import java.util.Base64;
import java.util.concurrent.Callable;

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
        return snapshot(old, appearance, LegacyProfiles::existingKey);
    }

    private static SecretKey existingKey() throws Exception {
        KeyStore store = KeyStore.getInstance("AndroidKeyStore");
        store.load(null);
        return (SecretKey) store.getKey("ClashLite.subscription.v1", null);
    }

    // History is pulled one body at a time. Including all five versions of
    // every profile in the startup snapshot would multiply its peak memory.
    static String history(Context context, int id, int index) throws Exception {
        if (!"app.clashlite".equals(context.getPackageName())) return "";
        return history(context.getSharedPreferences("demo", Context.MODE_PRIVATE),
                id, index, LegacyProfiles::existingKey);
    }

    static String history(SharedPreferences old, int id, int index,
            Callable<SecretKey> readKey) throws Exception {
        if (index < 0 || index >= 5) throw new IllegalArgumentException("version index");
        String raw = old.getString("versions." + id, "");
        if (raw == null || raw.isEmpty()) return "";
        JSONArray prior = new JSONArray(raw);
        if (index >= prior.length()) return "";
        JSONObject item = prior.getJSONObject(index);
        if (item.getInt("id") != id) throw new IllegalArgumentException("version owner");
        SecretKey key = readKey.call();
        if (key == null) throw new IllegalStateException("legacy key unavailable");
        String body = payload(item, item.getInt("source"));
        if (body.length() > 12 * 1024 * 1024) throw new IllegalArgumentException("version too large");
        return new JSONObject().put("updated", item.optLong("updated", 0))
                .put("nodes", item.getJSONArray("entries").length())
                .put("config", decode(body, key)).toString();
    }

    private static String payload(JSONObject item, int source) {
        String body = item.optString("payload", "");
        if (body.isEmpty() && (source == 2 || source == 3)) return item.optString("sealed", "");
        return body;
    }

    // Read the key lazily. Devices with settings but no subscriptions have
    // never needed a key, and must not create one for this read.
    static String snapshot(SharedPreferences old, SharedPreferences appearance,
            Callable<SecretKey> readKey) throws Exception {
        if (old.getAll().isEmpty() && appearance.getAll().isEmpty()) return "";
        JSONArray items = new JSONArray(old.getString("samples", "[]"));
        JSONArray profiles = new JSONArray();
        SecretKey key = null;
        int total = 0;
        for (int i = 0; i < items.length(); i++) {
            JSONObject item = items.getJSONObject(i);
            if (!item.has("entries")) continue; // Legacy demo cards.
            if (key == null) {
                key = readKey.call();
                if (key == null) throw new IllegalStateException("legacy key unavailable");
            }
            int source = item.getInt("source");
            String body = payload(item, source);
            String link = source == 0 ? item.optString("sealed", "") : "";
            total = Math.addExact(total, Math.addExact(body.length(), link.length()));
            if (total > 48 * 1024 * 1024) throw new IllegalStateException("legacy snapshot too large");
            item.remove("grants");
            item.remove("inventory");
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
                .put("port", old.getInt("lanPort", 0))
                .put("ipv6", old.getBoolean("ipv6", false))
                .put("sniff", old.getInt("sniff", 0))
                .put("target", old.getInt("target", 0))
                .put("timeout", old.getInt("timeout", 3500))
                .put("updateAuto", old.getBoolean("app.auto", true))
                .put("preview", old.getBoolean("app.beta", false))
                .put("mirror", old.getString("app.mirror", ""))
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
