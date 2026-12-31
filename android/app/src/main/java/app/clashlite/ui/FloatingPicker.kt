package app.clashlite.ui

import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Surface
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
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

internal fun dismissByPull(distanceDp: Float, speedDp: Float): Boolean =
    distanceDp >= 32f || (distanceDp >= 8f && speedDp >= 650f)

@Composable
internal fun FloatingPicker(
    closeLabel: String, close: () -> Unit, content: @Composable ColumnScope.() -> Unit
) {
    val density = LocalDensity.current.density
    val pull = remember { mutableFloatStateOf(0f) }
    val scope = rememberCoroutineScope()
    var rebound by remember { mutableStateOf<Job?>(null) }
    val drag = rememberDraggableState { delta ->
        pull.floatValue = (pull.floatValue + delta).coerceIn(0f, 48f * density)
    }
    // 拖动只在顶部横柄区域生效。跟手位移限制在面板与节点胶囊之间的间距内。
    Surface(Modifier.fillMaxWidth().graphicsLayer { translationY = pull.floatValue * .25f }
        .panelShadow(floating = true), shape = panelShape, color = palette.surface) {
        Column {
            Box(Modifier.fillMaxWidth().height(26.dp)
                .semantics { contentDescription = closeLabel }
                .draggable(drag, Orientation.Vertical,
                    onDragStarted = { rebound?.cancel() },
                    onDragStopped = { velocity ->
                        if (dismissByPull(pull.floatValue / density, velocity / density)) close()
                        else rebound = scope.launch {
                            animate(pull.floatValue, 0f, animationSpec = tween(145)) { value, _ ->
                                pull.floatValue = value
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
