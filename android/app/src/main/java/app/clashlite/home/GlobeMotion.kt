package app.clashlite.home

import androidx.compose.animation.core.animate
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.geometry.Offset
import kotlin.math.roundToInt

private const val SpinMillis = 10_000

// 切节点跨越日期变更线时走短弧。查询结束则延续转向，避免突然反转。
internal fun globeDestination(current: Offset, target: Offset, forward: Boolean): Offset {
    val east = ((target.x - current.x) % 360f + 360f) % 360f
    val delta = if (!forward && east > 180f) east - 360f else east
    return Offset(current.x + delta, target.y)
}

internal fun globeTurnMillis(distance: Float, afterLookup: Boolean): Int = when {
    distance < .001f -> 0
    afterLookup -> (1250 + distance * 13.5f).roundToInt().coerceAtMost(6000)
    else -> (630 + distance * 5f).roundToInt().coerceAtMost(1650)
}

// 查到出口后沿当前方向滑行。三次 Hermite 曲线的起始经向速度与查询时一致，
// 末端速度为零。纬度单独缓入缓出，接近同一条经线时不会突然上下跳动。
internal fun glideStep(delta: Offset, duration: Int, t: Float): Offset {
    val smooth = t * t * (3f - 2f * t)
    val initial = minOf(360f * duration / SpinMillis, 2f * delta.x)
    val coast = t * (1f - t) * (1f - t)
    return delta * smooth + Offset(initial * coast, 0f)
}

internal class GlobeMotion(initial: Offset) {
    private val camera = mutableStateOf(initial)
    val angles: State<Offset> = camera
    var settled by mutableStateOf<Offset?>(initial)
        private set
    private var spinning = false

    suspend fun move(target: Offset, lookup: Boolean, measured: Boolean, reducedMotion: Boolean) {
        if (reducedMotion) {
            spinning = false
            camera.value = target
            settled = if (lookup) null else target
            return
        }
        val current = camera.value
        if (lookup) {
            spinning = true
            settled = null
            animate(0f, 360f, animationSpec = infiniteRepeatable(tween(SpinMillis, easing = LinearEasing))) { turn, _ ->
                camera.value = Offset(current.x + turn, current.y)
            }
            return
        }
        val finishing = spinning && measured
        spinning = false
        val delta = globeDestination(current, target, finishing) - current
        val duration = globeTurnMillis(delta.getDistance(), finishing)
        if (duration != 0) {
            settled = null
            val easing = if (finishing) LinearEasing else FastOutSlowInEasing
            animate(0f, 1f, animationSpec = tween(duration, easing = easing)) { t, _ ->
                camera.value = current + if (finishing) glideStep(delta, duration, t) else delta * t
            }
        }
        // 两个朝向投影相同，归一化避免多次切换后累积精度损失。
        camera.value = target
        settled = target
    }
}

@Composable
internal fun rememberGlobeMotion(target: Offset, lookup: Boolean, measured: Boolean, active: Boolean): GlobeMotion {
    val motion = remember { GlobeMotion(target) }
    LaunchedEffect(if (lookup) null else target, lookup, measured, active) {
        if (active) motion.move(target, lookup, measured, coroutineContext[MotionDurationScale]?.scaleFactor == 0f)
    }
    return motion
}
