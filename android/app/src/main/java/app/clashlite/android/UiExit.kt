package app.clashlite.android

import android.os.Handler
import android.os.Looper
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.system.exitProcess

// 只由主线程调用。延迟任务只持有窗口序号，不保留 Activity 或 Compose 树。
internal class UiExit(
    private val defer: (() -> Unit) -> Unit,
    private val release: () -> Unit
) {
    private var generation = 0L
    private var closing = false
    private var writers = 0

    fun open(): Long {
        closing = false
        return ++generation
    }

    fun close(window: Long, finishing: Boolean, changing: Boolean, connected: Boolean) {
        if (window != generation || !finishing || changing || !connected) return
        closing = true
        schedule()
    }

    private fun schedule() {
        if (!closing || writers != 0) return
        val window = generation
        defer {
            if (window == generation && closing && writers == 0) {
                closing = false
                release()
            }
        }
    }

    suspend fun <T> writing(block: suspend () -> T): T {
        writers++
        try {
            return block()
        } finally {
            writers--
            schedule()
        }
    }
}

internal val uiExit = UiExit(
    // 等系统完成窗口移除，让快速重开、通知和磁贴入口先认领新窗口。
    defer = { task -> Handler(Looper.getMainLooper()).postDelayed({ task() }, 700L) },
    release = { exitProcess(0) }
)

// SAF 的同步写入在协程取消后仍可能继续，必须等 use 关闭流再退出。
internal suspend fun <T> writeDocument(block: () -> T): T =
    uiExit.writing { withContext(Dispatchers.IO) { block() } }
