package app.clashlite.android;

import android.content.Context;
import android.provider.Settings;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.AtomicFile;
import java.io.File;
import java.io.FileOutputStream;
import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/** One private, encrypted exit result. Neither a route description nor a plaintext fallback is stored. */
final class ExitCache {
    private static final String ALIAS = "clashlite.exit.v1";
    private static final int MAX_BYTES = 16 * 1024;
    private static final int IV_BYTES = 12;

    private ExitCache() {}

    private static SecretKey key(boolean create) throws Exception {
        KeyStore store = KeyStore.getInstance("AndroidKeyStore");
        store.load(null);
        SecretKey existing = (SecretKey) store.getKey(ALIAS, null);
        if (existing != null || !create) return existing;
        KeyGenerator gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
        gen.init(new KeyGenParameterSpec.Builder(ALIAS,
                KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build());
        return gen.generateKey();
    }

    static synchronized String access(Context context, String scope, String value) {
        AtomicFile cache = new AtomicFile(new File(context.getCacheDir(), "exit-v1"));
        if (value != null && value.isEmpty()) {
            cache.delete();
            return null;
        }
        boolean writing = value != null;
        if (!writing && !cache.getBaseFile().isFile()) return null;
        try {
            int boot = Settings.Global.getInt(context.getContentResolver(), Settings.Global.BOOT_COUNT);
            byte[] aad = (boot + "|" + scope).getBytes(StandardCharsets.UTF_8);
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            SecretKey secret = key(writing);
            if (secret == null) return null;
            if (!writing) {
                if (cache.getBaseFile().length() > MAX_BYTES) return null;
                byte[] bytes = cache.readFully();
                if (bytes.length < IV_BYTES + 16 || bytes.length > MAX_BYTES) return null;
                cipher.init(Cipher.DECRYPT_MODE, secret, new GCMParameterSpec(128, bytes, 0, IV_BYTES));
                cipher.updateAAD(aad);
                return new String(cipher.doFinal(bytes, IV_BYTES, bytes.length - IV_BYTES), StandardCharsets.UTF_8);
            }
            cipher.init(Cipher.ENCRYPT_MODE, secret);
            cipher.updateAAD(aad);
            byte[] iv = cipher.getIV();
            byte[] bytes = cipher.doFinal(value.getBytes(StandardCharsets.UTF_8));
            if (iv.length != IV_BYTES || iv.length + bytes.length > MAX_BYTES) return null;
            FileOutputStream stream = cache.startWrite();
            try {
                stream.write(iv);
                stream.write(bytes);
                cache.finishWrite(stream);
            } catch (Exception failure) {
                cache.failWrite(stream);
            }
        } catch (Exception ignored) {
            // A network change or an unavailable Keystore is a cache miss. Never log the input.
        }
        return null;
    }
}
