package app.clashlite.ui

import androidx.compose.animation.core.animate
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

@Composable
internal fun SheetGrip(modifier: Modifier = Modifier, opacity: Float = .40f) {
    Spacer(modifier.size(36.dp, 4.dp).background(palette.onSurfaceVariant.copy(opacity), CircleShape))
}

internal fun pickerOffset(offset: Float, delta: Float, height: Int): Float =
    (offset + delta).coerceIn(0f, height.toFloat())

internal fun dismissByPull(distanceDp: Float, speedDp: Float, heightDp: Float): Boolean {
    if (distanceDp < 8f || speedDp <= -650f) return false
    val threshold = (heightDp * .32f).coerceIn(32f, 112f).coerceAtMost(heightDp)
    return speedDp >= 650f || distanceDp >= threshold
}

@Composable
internal fun FloatingPicker(
    closeLabel: String, close: () -> Unit, content: @Composable ColumnScope.() -> Unit
) {
    val density = LocalDensity.current.density
    var pull by remember(density) { mutableFloatStateOf(0f) }
    var height by remember { mutableIntStateOf(0) }
    val scope = rememberCoroutineScope()
    var rebound by remember { mutableStateOf<Job?>(null) }
    val drag = rememberDraggableState { delta -> pull = pickerOffset(pull, delta, height) }
    // 仅横柄接收拖动。位移在图层读取，拖动不会重排节点或遮住下方胶囊。
    val offset = Modifier.fillMaxWidth().onSizeChanged {
        height = it.height
        pull = pickerOffset(pull, 0f, height)
    }.graphicsLayer { translationY = pull }
    LiteOverlay(if (glassComponents) offset else offset.panelShadow(floating = true), shape = panelShape) {
        Column {
            Box(Modifier.fillMaxWidth().height(32.dp)
                .semantics { contentDescription = closeLabel }
                .draggable(drag, Orientation.Vertical,
                    startDragImmediately = rebound?.isActive == true,
                    onDragStarted = { rebound?.cancel(); rebound = null },
                    onDragStopped = { velocity ->
                        if (dismissByPull(pull / density, velocity / density, height / density)) {
                            close()
                        } else if (pull > 0f) {
                            rebound = scope.launch {
                                animate(pull, 0f, animationSpec = spring(dampingRatio = 1f, stiffness = 560f)) { value, _ ->
                                    pull = value
                                }
                                rebound = null
                            }
                        }
                    })
                .clickable(remember { MutableInteractionSource() }, null, role = Role.Button, onClick = close),
                contentAlignment = Alignment.Center) {
                SheetGrip()
            }
            Column(Modifier.padding(start = 14.dp, end = 14.dp, bottom = 14.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp), content = content)
        }
    }
}
