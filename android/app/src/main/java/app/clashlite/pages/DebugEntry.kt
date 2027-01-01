package app.clashlite.pages

import android.os.SystemClock
import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import app.clashlite.BuildConfig
import app.clashlite.R
import app.clashlite.android.Notice
import app.clashlite.android.NoticeKind
import app.clashlite.android.StartedEffect
import app.clashlite.ui.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.security.MessageDigest
import java.util.Base64
import javax.crypto.SecretKeyFactory
import javax.crypto.spec.PBEKeySpec

internal class DebugTaps {
    private var last = 0L
    private var count = 0

    fun tap(now: Long): Boolean {
        if (now - last !in 0L..1200L) count = 0
        last = now
        if (++count < 5) return false
        count = 0
        return true
    }
}

// 仅保护本地组件预览。沿用旧客户端的盐与派生值格式，不涉及账号或应用签名。
internal fun verifyDebugAccess(input: CharArray, verifier: String): Boolean {
    try {
        if (input.isEmpty() || verifier.isEmpty()) return false
        val decoder = Base64.getDecoder()
        val salt = decoder.decode(verifier.substringBefore('.'))
        val expected = decoder.decode(verifier.substringAfter('.'))
        if (salt.size != 16 || expected.size != 32) return false
        val spec = PBEKeySpec(input, salt, 600_000, 256)
        try {
            val actual = SecretKeyFactory.getInstance("PBKDF2WithHmacSHA256").generateSecret(spec).encoded
            return try { MessageDigest.isEqual(expected, actual) } finally { actual.fill(0) }
        } finally { spec.clearPassword() }
    } catch (_: IllegalArgumentException) {
        return false
    } catch (_: java.security.GeneralSecurityException) {
        return false
    } finally { input.fill('\u0000') }
}

internal class DebugAttempts {
    private var failures = 0
    private var until = 0L

    fun blocked(now: Long) = now < until
    fun record(success: Boolean, now: Long) {
        if (success) {
            failures = 0
            until = 0
        } else if (++failures >= 5) {
            until = now + 30_000L
            failures = 0
        }
    }
}

private val attempts = DebugAttempts()

@Composable
internal fun DebugEntry(modifier: Modifier, open: () -> Unit, brand: @Composable RowScope.() -> Unit) {
    var asking by remember { mutableStateOf(false) }
    val taps = remember { DebugTaps() }
    val entry = if (BuildConfig.PREVIEW_VERIFIER.isBlank()) modifier else modifier.settingClick {
        if (taps.tap(SystemClock.elapsedRealtime())) asking = true
    }
    Row(entry, verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp), content = brand)
    if (!asking) return
    val close = { asking = false }
    StartedEffect(Unit) { close }
    val scope = rememberCoroutineScope()
    val notices = LocalNotice.current
    val invalid = tr(R.string.debug_wrong)
    val wait = tr(R.string.debug_wait)
    var password by remember { mutableStateOf("") }
    var checking by remember { mutableStateOf(false) }
    LiteDialog(tr(R.string.debug_title), close, secure = true, actions = {
        DialogAction(close, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
        DialogAction({
            if (checking) return@DialogAction
            if (attempts.blocked(SystemClock.elapsedRealtime())) {
                notices.value = Notice(wait, NoticeKind.Failure)
                return@DialogAction
            }
            checking = true
            val input = password.toCharArray()
            password = ""
            scope.launch {
                try {
                    val ok = withContext(Dispatchers.Default) { verifyDebugAccess(input, BuildConfig.PREVIEW_VERIFIER) }
                    if (!asking) return@launch
                    val now = SystemClock.elapsedRealtime()
                    attempts.record(ok, now)
                    if (ok) {
                        close()
                        open()
                    } else notices.value = Notice(if (attempts.blocked(now)) wait else invalid, NoticeKind.Failure)
                } finally {
                    input.fill('\u0000')
                    checking = false
                }
            }
        }, enabled = password.isNotEmpty() && !checking) {
            if (checking) LiteLoader(Modifier.size(16.dp)) else Text(tr(R.string.debug_enter))
        }
    }) {
        LiteField(password, tr(R.string.debug_password), secret = true, keyboard = KeyboardType.NumberPassword) {
            if (!checking) password = it.take(64)
        }
    }
}
