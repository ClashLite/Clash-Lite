package app.clashlite.android

import android.app.Service
import android.content.Intent
import android.os.Binder
import android.os.Process
import java.util.concurrent.atomic.AtomicBoolean

/** Binder service and VpnService share :vpn. Only the latter owns the foreground notification. */
class CoreService : Service() {
    @Volatile private var bound = false
    private val online = AtomicBoolean(false)
    private var language: Boolean? = null

    private val port = object : RuntimePort.Stub() {
        override fun scanQr(luma: ByteArray?, side: Int): String? {
            if (Binder.getCallingUid() != Process.myUid() || !bound || !online.get() ||
                side !in 96..448 || luma == null || luma.size != side * side) return null
            return try {
                RustRuntime.scanQr(luma, side)
            } catch (_: LinkageError) {
                null
            }
        }

        @Synchronized
        override fun exchange(request: String, chinese: Boolean): String {
            if (Binder.getCallingUid() != Process.myUid() || !bound || request.length > 65536) {
                return """{"failure":"invalid"}"""
            }
            // Keep disk and native startup off both the UI thread and the service main thread.
            val identity = Binder.clearCallingIdentity()
            return try {
                if (language != chinese) {
                    if (!RustRuntime.start(applicationContext, chinese)) return """{"failure":"runtime"}"""
                    VpnNotice.bindLanguage(chinese)
                    language = chinese
                    online.set(true)
                    NativeBridge.uiState(bound, false)
                }
                RustRuntime.exchange(request) ?: """{"failure":"runtime"}"""
            } catch (_: LinkageError) {
                """{"failure":"runtime"}"""
            } finally {
                Binder.restoreCallingIdentity(identity)
            }
        }
    }

    override fun onBind(intent: Intent): Binder {
        bound = true
        if (officialBuild) UpdateJobService.visible(this, true)
        if (online.get()) NativeBridge.uiState(true, false)
        return port
    }

    override fun onUnbind(intent: Intent): Boolean {
        bound = false
        if (officialBuild) UpdateJobService.visible(this, false)
        if (online.get()) NativeBridge.uiState(false, false)
        return false
    }
}
