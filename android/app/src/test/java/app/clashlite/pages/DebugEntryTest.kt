package app.clashlite.pages

import java.util.Base64
import javax.crypto.SecretKeyFactory
import javax.crypto.spec.PBEKeySpec
import org.junit.Assert.*
import org.junit.Test

class DebugEntryTest {
    @Test fun projectLinksUseCompleteHttpsAddressesAndEndWithTheGlassRepository() {
        val items = ProjectLink.entries
        assertEquals(ProjectLink.Glass, items.last())
        assertEquals("https://github.com/ershisiqiaomingyue/liquid-glass-compose", items.last().url)
        assertEquals(items.size, items.map { it.url }.distinct().size)
        assertTrue(items.all { link ->
            val uri = java.net.URI(link.url)
            uri.scheme == "https" && uri.host != null && uri.userInfo == null && uri.path.isNotBlank()
        })
    }

    @Test fun fiveConsecutiveTapsResetOnPauseAndOnUnlock() {
        val taps = DebugTaps()
        repeat(4) { assertFalse(taps.tap(it * 100L)) }
        repeat(4) { assertFalse(taps.tap(2000L + it * 100L)) }
        assertTrue(taps.tap(2400L))
        assertFalse(taps.tap(2500L))
    }

    @Test fun failedAttemptsThrottleAndSuccessfulEntryResets() {
        val attempts = DebugAttempts()
        repeat(4) { attempts.record(false, 100) }
        assertFalse(attempts.blocked(100))
        attempts.record(true, 100)
        attempts.record(false, 100)
        assertFalse(attempts.blocked(100))
        repeat(4) { attempts.record(false, 200) }
        assertTrue(attempts.blocked(30_199))
        assertFalse(attempts.blocked(30_200))
    }

    @Test fun onlyTheMatchingLocalVerifierOpensPreviewsAndInputIsCleared() {
        val salt = ByteArray(16) { it.toByte() }
        val spec = PBEKeySpec("synthetic-only".toCharArray(), salt, 600_000, 256)
        val bytes = SecretKeyFactory.getInstance("PBKDF2WithHmacSHA256").generateSecret(spec).encoded
        val encoder = Base64.getEncoder()
        val verifier = encoder.encodeToString(salt) + "." + encoder.encodeToString(bytes)
        val input = "synthetic-only".toCharArray()
        assertTrue(verifyDebugAccess(input, verifier))
        assertTrue(input.all { it.code == 0 })
        assertFalse(verifyDebugAccess("incorrect".toCharArray(), verifier))
        assertFalse(verifyDebugAccess("synthetic-only".toCharArray(), ""))
        assertFalse(verifyDebugAccess("synthetic-only".toCharArray(), "bad!"))
    }
}
