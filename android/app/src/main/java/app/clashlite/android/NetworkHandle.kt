package app.clashlite.android

import android.net.ConnectivityManager
import android.net.Network
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext

// 只观察当前默认网络的标识，不读取 Wi-Fi 名称或其他应用的信息。
@Composable
internal fun networkHandle(): Long {
    val manager = LocalContext.current.getSystemService(ConnectivityManager::class.java)
    var handle by remember(manager) { mutableLongStateOf(0L) }
    StartedEffect(manager) {
        handle = runCatching { manager?.activeNetwork?.networkHandle }.getOrNull() ?: 0L
        var active = true
        val observer = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                if (active) handle = network.networkHandle
            }
            override fun onLost(network: Network) {
                if (active && handle == network.networkHandle) handle = 0L
            }
        }
        val watching = manager != null && runCatching {
            manager.registerDefaultNetworkCallback(observer, Handler(Looper.getMainLooper()))
        }.isSuccess
        val unregister: () -> Unit = {
            active = false
            if (watching) runCatching { manager?.unregisterNetworkCallback(observer) }
        }
        unregister
    }
    return handle
}
