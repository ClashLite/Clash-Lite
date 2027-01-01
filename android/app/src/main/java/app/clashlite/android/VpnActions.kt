package app.clashlite.android

import android.Manifest
import android.app.Activity
import android.content.pm.PackageManager
import android.net.VpnService
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import app.clashlite.R

// Cold launch must not turn a completed or pending connection off. A missing
// profile uses the power button's existing message and subscription entry.
internal fun Overview.canStartFromTile(request: Long, now: Long) =
    request > 0 && now >= request && now - request <= 30_000 &&
        canRequestVpn && !connected

/** 授权窗口可能导致 Activity 解绑。只有原订阅仍然有效才继续执行。 */
@Composable
internal fun rememberVpnToggle(client: ServiceClient): () -> Unit {
    val context = LocalContext.current
    val resources = LocalResources.current
    var pending by rememberSaveable { mutableStateOf("") }
    var granted by rememberSaveable { mutableStateOf(false) }
    fun rejected() {
        pending = ""
        granted = false
        client.problem(resources.getString(R.string.mobile_denied))
    }
    val consent = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) {
        if (it.resultCode == Activity.RESULT_OK) granted = true else rejected()
    }
    fun prepare() {
        try {
            val intent = VpnService.prepare(context)
            if (intent != null) consent.launch(intent) else granted = true
        } catch (_: Exception) { rejected() }
    }
    val notification = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        // 通知权限可选，拒绝后仍交由系统询问是否允许建立 VPN。
        prepare()
    }
    LaunchedEffect(granted, client.ready, pending) {
        if (!granted || !client.ready || pending.isEmpty()) return@LaunchedEffect
        val active = pending
        granted = false
        pending = ""
        if (client.state.canResumeGrant(active)) {
            client.send("connect") { client.say(resources.getString(R.string.mobile_connecting)) }
        } else if (!client.state.connected) {
            client.say(resources.getString(R.string.mobile_busy))
        }
    }
    return {
        when {
            !client.ready -> client.say(resources.getString(R.string.mobile_service_start))
            client.state.connected -> client.send("stop")
            pending.isNotEmpty() || client.state.authorizing -> client.say(resources.getString(R.string.mobile_busy))
            client.state.id.isBlank() -> client.say(resources.getString(R.string.mobile_no_profile))
            else -> {
                pending = client.state.id
                if (Build.VERSION.SDK_INT >= 33 &&
                    context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED)
                    notification.launch(Manifest.permission.POST_NOTIFICATIONS)
                else prepare()
            }
        }
    }
}
