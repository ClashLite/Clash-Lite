package app.clashlite.android;

import android.content.SharedPreferences;
import org.json.JSONArray;
import org.json.JSONObject;

import java.lang.reflect.Proxy;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Base64;
import java.util.Map;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;

/** Only synthetic preferences and an ephemeral key. Rust consumes this same fixture. */
public final class LegacySnapshotSmoke {
    private LegacySnapshotSmoke() {}

    private static SharedPreferences prefs(Map<String, Object> values) {
        return (SharedPreferences) Proxy.newProxyInstance(LegacySnapshotSmoke.class.getClassLoader(),
            new Class<?>[] {SharedPreferences.class}, (obj, method, args) -> {
                switch (method.getName()) {
                    case "getAll": return values;
                    case "getInt": case "getString": case "getBoolean": case "getLong":
                        return values.getOrDefault(args[0], args[1]);
                    default: throw new AssertionError("unexpected preference access: " + method.getName());
                }
            });
    }

    private static String seal(SecretKey key, String text) throws Exception {
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.ENCRYPT_MODE, key);
        byte[] data = cipher.doFinal(text.getBytes(StandardCharsets.UTF_8));
        return Base64.getEncoder().encodeToString(ByteBuffer.allocate(12 + data.length)
                .put(cipher.getIV()).put(data).array());
    }

    public static void main(String[] args) throws Exception {
        SharedPreferences empty = prefs(Map.of());
        assert LegacyProfiles.snapshot(empty, empty, () -> {throw new AssertionError();}).isEmpty();
        String previous = LegacyProfiles.snapshot(prefs(Map.of("app.auto",false)), empty,
                () -> { throw new AssertionError("no key needed"); });
        assert !new JSONObject(previous).getBoolean("updateAuto");

        KeyGenerator generator = KeyGenerator.getInstance("AES");
        generator.init(256);
        SecretKey key = generator.generateKey();
        JSONObject fixture = new JSONObject(Files.readString(Path.of(args[0])));
        JSONArray records = new JSONArray(fixture.getJSONArray("profiles").toString());
        for (int i = 0; i < records.length(); i++) {
            JSONObject item = records.getJSONObject(i);
            String value = seal(key, item.getString("config"));
            item.remove("config");
            if (item.getInt("source") == 0) {
                item.put("payload", value).put("sealed", seal(key,item.getString("url")));
            } else {
                item.put("sealed",value);
            }
            item.put("grants", "ignored").put("inventory",new JSONArray().put("ignored"));
            item.put("url", "https://unused.invalid/");
            JSONArray sets = item.getJSONArray("ruleSets");
            for (int j=0;j<sets.length();j++) {
                JSONObject set = sets.getJSONObject(j);
                set.put("link",seal(key,set.getString("url"))).put("payload","ignored");
                set.remove("url");
            }
        }
        records.put(new JSONObject().put("name","excluded demo"));
        SharedPreferences profiles = prefs(Map.of("samples",records.toString(),"current",3,
                "lanPort",21888,"ipv6",true,"sniff",1,"target",2,"timeout",8000,
                "app.auto",false,"app.beta",true,"app.mirror","hk.gh-proxy.org"));
        SharedPreferences ui = prefs(Map.of("theme",2,"accent",-65536,"language",1,"minimalHome",true));
        int[] loads = {0};
        String output = LegacyProfiles.snapshot(profiles,ui,() -> { loads[0]++; return key; });
        assert loads[0] == 1;
        assert new JSONObject(output).similar(fixture) : "bridge disagrees with Rust fixture";
        try {
            LegacyProfiles.snapshot(profiles, ui, () -> null);
            throw new AssertionError("missing key accepted");
        } catch (IllegalStateException expected) {
            // Must retry migration instead of returning an empty catalog.
        }
        JSONArray expected = new JSONArray(Files.readString(Path.of(args[0]).resolveSibling("legacy-history.json")));
        JSONArray history = new JSONArray();
        for (int i = 0; i < expected.length(); i++) {
            JSONObject version = expected.getJSONObject(i);
            history.put(new JSONObject().put("id", 3).put("source", 3)
                .put("entries", new JSONArray().put(new JSONArray().put("fixture")))
                .put("updated", version.getLong("updated"))
                .put(i == 0 ? "sealed" : "payload", seal(key, version.getString("config")))
                .put("grants", "never-read").put("url", "https://unused.invalid/"));
        }
        SharedPreferences archive = prefs(Map.of("versions.3", history.toString(), "versions.7", history.toString()));
        assert LegacyProfiles.history(empty, 3, 0, () -> { throw new AssertionError(); }).isEmpty();
        for (int i = 0; i < expected.length(); i++) {
            String revision = LegacyProfiles.history(archive, 3, i, () -> key);
            assert new JSONObject(revision).similar(expected.getJSONObject(i));
        }
        assert LegacyProfiles.history(archive, 3, expected.length(), () -> key).isEmpty();
        try {
            LegacyProfiles.history(archive, 7, 0, () -> key);
            throw new AssertionError("different subscription accepted");
        } catch (IllegalArgumentException expectedFailure) {
            // Another card must never be assigned this history.
        }
        try {
            LegacyProfiles.history(archive, 3, 5, () -> key);
            throw new AssertionError("out-of-range history index");
        } catch (IllegalArgumentException expectedFailure) {
            // The old client retains at most five entries per card.
        }
        System.out.println("PASS legacy preferences, profile metadata, rule set, key failure, version ownership");
    }
}
