package app.clashlite.android

import androidx.activity.ComponentActivity
import androidx.activity.compose.LocalActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.rememberUpdatedState
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver

// ON_STOP can run after the frame clock has paused. Release IPC and callbacks
// directly from the lifecycle, without waiting for another recomposition.
internal class StartedResource(private val attach: () -> (() -> Unit)) {
    private var detach: (() -> Unit)? = null
    private var disposed = false

    fun event(event: Lifecycle.Event) {
        when (event) {
            Lifecycle.Event.ON_START -> if (!disposed && detach == null) detach = attach()
            Lifecycle.Event.ON_STOP -> release()
            Lifecycle.Event.ON_DESTROY -> dispose()
            else -> Unit
        }
    }

    private fun release() {
        val stop = detach
        detach = null
        stop?.invoke()
    }

    fun dispose() {
        disposed = true
        release()
    }
}

@Composable
internal fun StartedEffect(key: Any?, attach: () -> (() -> Unit)) {
    val lifecycle = (LocalActivity.current as ComponentActivity).lifecycle
    val current = rememberUpdatedState(attach)
    DisposableEffect(key, lifecycle) {
        val resource = StartedResource { current.value() }
        val observer = LifecycleEventObserver { _, event -> resource.event(event) }
        lifecycle.addObserver(observer)
        onDispose {
            lifecycle.removeObserver(observer)
            resource.dispose()
        }
    }
}
