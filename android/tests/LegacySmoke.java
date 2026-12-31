package app.clashlite.android;

import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Base64;

import javax.crypto.AEADBadTagException;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;

/** Host-side compatibility test, only with ephemeral synthetic data. */
public final class LegacySmoke {
    private LegacySmoke() {}

    public static void main(String[] args) throws Exception {
        KeyGenerator generator = KeyGenerator.getInstance("AES");
        generator.init(256);
        SecretKey key = generator.generateKey();
        for (String expected : new String[] {"https://example.invalid/a", "proxies:\n  - name: 合成节点"}) {
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.ENCRYPT_MODE, key);
            byte[] data = cipher.doFinal(expected.getBytes(StandardCharsets.UTF_8));
            byte[] envelope = ByteBuffer.allocate(12 + data.length).put(cipher.getIV()).put(data).array();
            if (!LegacyProfiles.decode(Base64.getEncoder().encodeToString(envelope), key).equals(expected))
                throw new AssertionError("round trip failed");
            envelope[envelope.length - 1] ^= 1;
            try {
                LegacyProfiles.decode(Base64.getEncoder().encodeToString(envelope), key);
                throw new AssertionError("corrupt legacy data accepted");
            } catch (AEADBadTagException expectedFailure) {
                // The migration must fail, never substitute an empty profile.
            }
        }
        System.out.println("PASS Android legacy envelope");
    }
}
