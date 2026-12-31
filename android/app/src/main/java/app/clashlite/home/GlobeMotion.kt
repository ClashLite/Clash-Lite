package app.clashlite.home

import androidx.compose.animation.core.animate
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.geometry.Offset
import kotlin.coroutines.coroutineContext
import kotlin.math.roundToInt

private const val IdleSpinMillis = 45_000
private const val LookupSpinMillis = 10_000

// 缓慢的自转和呼吸共用同一组系统帧。按时间算相位，掉帧不补画，
// 高刷屏上不必为亚像素位移反复投影海岸线。定位过渡仍跟随系统刷新率。
internal suspend fun repeatHomeMotion(periodMillis: Int, lookup: Boolean = false, draw: (Float) -> Unit) {
    val scale = coroutineContext[MotionDurationScale]
    val interval = 1_000_000_000L / if (lookup) 60 else 30
    var previous = withFrameNanos { it }
    var phase = 0.0
    while (true) {
        val now = withFrameNanos { it }
        if (now / interval == previous / interval) continue
        val speed = scale?.scaleFactor ?: 1f
        if (speed == 0f) return
        phase = (phase + (now - previous) / (periodMillis * 1_000_000.0 * speed)) % 1.0
        previous = now
        draw(phase.toFloat())
    }
}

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

// 查到出口后沿当前方向滑行。三次 Hermite 曲线的起始经向速度延续当时的自转，
// 末端速度为零。纬度单独缓入缓出，接近同一条经线时不会突然上下跳动。
internal fun glideStep(delta: Offset, duration: Int, t: Float, period: Int = LookupSpinMillis): Offset {
    val smooth = t * t * (3f - 2f * t)
    val initial = minOf(360f * duration / period, 2f * delta.x)
    val coast = t * (1f - t) * (1f - t)
    return delta * smooth + Offset(initial * coast, 0f)
}

internal class GlobeMotion(initial: Offset) {
    private val camera = mutableStateOf(initial)
    val angles: State<Offset> = camera
    var settled by mutableStateOf<Offset?>(initial)
        private set
    private var spinPeriod = 0

    suspend fun move(target: Offset, lookup: Boolean, measured: Boolean, reducedMotion: Boolean) {
        if (reducedMotion) {
            spinPeriod = 0
            camera.value = target
            settled = target.takeIf { measured && !lookup }
            return
        }
        val current = camera.value
        if (lookup || !measured) {
            // 未授权、查询失败或缓存失效时只转动星图，不触发网络请求。
            spinPeriod = if (lookup) LookupSpinMillis else IdleSpinMillis
            settled = null
            val start = current.x % 360f
            repeatHomeMotion(spinPeriod, lookup) { turn ->
                camera.value = Offset(start + 360f * turn, current.y)
            }
            return
        }
        val previousPeriod = spinPeriod
        val finishing = previousPeriod != 0
        spinPeriod = 0
        val delta = globeDestination(current, target, finishing) - current
        val duration = globeTurnMillis(delta.getDistance(), finishing)
        if (duration != 0) {
            settled = null
            val easing = if (finishing) LinearEasing else FastOutSlowInEasing
            animate(0f, 1f, animationSpec = tween(duration, easing = easing)) { t, _ ->
                camera.value = current + if (finishing) glideStep(delta, duration, t, previousPeriod) else delta * t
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
    LaunchedEffect(target.takeIf { measured && !lookup }, lookup, measured, active) {
        if (active) motion.move(target, lookup, measured, coroutineContext[MotionDurationScale]?.scaleFactor == 0f)
    }
    return motion
}
