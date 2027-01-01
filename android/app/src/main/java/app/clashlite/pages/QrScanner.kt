package app.clashlite.pages

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.channels.Channel

@Composable
internal fun QrScanner(client: ServiceClient, close: () -> Unit, album: () -> Unit, draft: (String) -> Unit) {
    val context = LocalContext.current
    val resources = LocalResources.current
    val activity = LocalActivity.current as ComponentActivity
    fun allowed() = context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
    var granted by remember { mutableStateOf(allowed()) }
    var resumed by remember { mutableStateOf(false) }
    var session by remember { mutableIntStateOf(0) }
    val camera = remember { java.util.concurrent.atomic.AtomicReference<QrPreview?>() }
    var failed by remember { mutableStateOf(false) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted = it }
    LaunchedEffect(Unit) { if (!granted) permission.launch(Manifest.permission.CAMERA) }
    DisposableEffect(activity) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                granted = allowed()
                resumed = true
            } else if (event == Lifecycle.Event.ON_PAUSE) {
                // Closing must not depend on a future frame after the activity has paused.
                resumed = false
                session++
                camera.getAndSet(null)?.close()
            }
        }
        activity.lifecycle.addObserver(observer)
        onDispose {
            activity.lifecycle.removeObserver(observer)
            camera.getAndSet(null)?.close()
        }
    }
    LiteDialog(tr(R.string.mobile_qr_scan), close, tr(R.string.cancel), secure = true) {
        when {
            !granted -> {
                Caption(tr(R.string.mobile_qr_permission))
                LiteTool({
                    if (activity.shouldShowRequestPermissionRationale(Manifest.permission.CAMERA)) {
                        permission.launch(Manifest.permission.CAMERA)
                    } else {
                        runCatching { activity.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                            Uri.fromParts("package", context.packageName, null))) }
                            .onFailure { client.problem(resources.getString(R.string.vpn_settings_missing)) }
                    }
                }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_grant_camera)) }
            }
            failed -> {
                Caption(tr(R.string.mobile_qr_unavailable))
                LiteTool({ failed = false }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_retry)) }
            }
            else -> {
                Box(Modifier.fillMaxWidth().aspectRatio(1f).clip(panelShape).background(palette.surfaceContainerLow),
                    contentAlignment = Alignment.Center) {
                    if (resumed && client.ready) key(session, client.generation) {
                        val active = session
                        // 不排队缓存相机帧。上一帧未处理完时，丢弃新帧。
                        val frames = remember { Channel<QrFrame>(Channel.RENDEZVOUS) }
                        DisposableEffect(frames) { onDispose { frames.cancel() } }
                        AndroidView(factory = {
                            QrPreview(it, { frame -> frames.trySend(frame) }, {
                                if (active == session) failed = true
                            }).also(camera::set)
                        }, modifier = Modifier.matchParentSize(), onRelease = {
                            camera.compareAndSet(it, null)
                            it.close()
                        })
                        LaunchedEffect(frames) {
                            for (frame in frames) {
                                if (!resumed || session != active) break
                                val result = client.scanQr(frame)
                                if (!resumed || session != active || !client.ready) break
                                if (result == null) {
                                    failed = true
                                    break
                                }
                                if (result.isNotBlank()) {
                                    draft(result)
                                    break
                                }
                            }
                        }
                    } else LiteLoader(Modifier.size(24.dp), strokeWidth = 4.dp)
                }
                Caption(tr(R.string.mobile_qr_instructions))
            }
        }
        LiteTool(album, Modifier.fillMaxWidth(), icon = R.drawable.ic_qr_code) { Text(tr(R.string.mobile_qr_pick)) }
    }
}
