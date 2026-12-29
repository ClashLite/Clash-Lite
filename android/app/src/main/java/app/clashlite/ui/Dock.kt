package app.clashlite.ui

import android.os.Build
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.*
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.*
import app.clashlite.R
import kotlin.math.*

enum class Page(val title: Int, val icon: Int) {
    Home(R.string.home, R.drawable.ic_home_01),
    Nodes(R.string.nodes, R.drawable.ic_globe_02),
    Profiles(R.string.profiles, R.drawable.ic_rss),
    Rules(R.string.rules, R.drawable.ic_filter),
    More(R.string.mobile_more, R.drawable.ic_more)
}

@Composable
fun DockFrame(page: Page, go: (Page) -> Unit, body: @Composable (Dp) -> Unit) {
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val rail = maxWidth >= 600.dp && maxHeight >= 280.dp
        val layer = if (!rail && Build.VERSION.SDK_INT >= 31) rememberGraphicsLayer() else null
        val source = if (layer == null) Modifier else Modifier.drawWithContent {
            layer.record { this@drawWithContent.drawContent() }
            drawLayer(layer)
        }
        Box(Modifier.fillMaxSize().then(source).padding(start = if (rail) 80.dp else 0.dp),
            contentAlignment = Alignment.TopCenter) {
            body(if (rail) 16.dp else 92.dp)
        }
        val bounds = if (rail) Modifier.align(Alignment.CenterStart).padding(start = 12.dp).size(64.dp, minOf(340.dp, maxHeight - 20.dp))
            else Modifier.align(Alignment.BottomCenter).padding(bottom = 12.dp).width(minOf(360.dp, maxWidth - 32.dp)).height(62.dp)
        val dark = palette.isDark
        Box(bounds.shadow(
            elevation = if (dark) 10.dp else 8.dp,
            shape = CircleShape,
            ambientColor = if (dark) Color.Black.copy(.42f) else palette.primary.copy(.14f),
            spotColor = if (dark) Color.Black.copy(.55f) else palette.primary.copy(.24f)
        ).clip(CircleShape)) {
            // 只有导航尺寸的图层使用 RenderEffect，复用同一帧正文绘制指令。
            if (layer != null) {
                Spacer(Modifier.matchParentSize().blur(15.dp).drawBehind {
                    translate((size.width - layer.size.width) / 2, size.height + 12.dp.toPx() - layer.size.height) {
                        drawLayer(layer)
                    }
                })
            }
            Box(Modifier.fillMaxSize().background(palette.surface.copy(if (layer == null) .98f else if (dark) .82f else .86f))
                .border(1.dp, if (dark) palette.primary.copy(.24f) else palette.primary.copy(.16f), CircleShape).padding(5.dp)) {
                Track(page, rail, go)
            }
        }
    }
}

@Composable
private fun Track(page: Page, rail: Boolean, go: (Page) -> Unit) {
    val pages = Page.entries
    val select by rememberUpdatedState(go)
    var drag by remember(rail) { mutableStateOf<Float?>(null) }
    val position by animateFloatAsState(drag ?: page.ordinal.toFloat(),
        spring(.79f, if (drag == null) 490f else 1700f), label = "position")
    val stretch by animateFloatAsState(if (drag == null) 0f else 1f, spring(.58f, 420f), label = "stretch")
    val gestures = if (rail) Modifier else Modifier.pointerInput(Unit) {
        fun index(x: Float) = (x / size.width * pages.size - .5f).coerceIn(0f, pages.lastIndex.toFloat())
        detectHorizontalDragGestures(
            onDragStart = { drag = index(it.x) },
            onDragCancel = { drag = null },
            onDragEnd = { drag?.let { select(pages[it.roundToInt()]) }; drag = null }
        ) { change, _ -> change.consume(); drag = index(change.position.x) }
    }
    BoxWithConstraints(Modifier.fillMaxSize().then(gestures).selectableGroup()) {
        val w = if (rail) maxWidth else maxWidth / pages.size
        val h = if (rail) maxHeight / pages.size else maxHeight
        Spacer(Modifier.size(w, h).graphicsLayer {
            translationX = if (rail) 0f else position * w.toPx()
            translationY = if (rail) position * h.toPx() else 0f
            scaleX = 1f + stretch * .12f
            scaleY = 1f - stretch * .06f
        }.background(palette.primaryContainer, CircleShape))
        pages.forEachIndexed { i, item ->
            val selected = item == page
            val tint by animateColorAsState(if (selected) palette.onPrimaryContainer else palette.onSurfaceVariant,
                tween(160), label = "tabInk")
            Box(Modifier.offset(if (rail) 0.dp else w * i, if (rail) h * i else 0.dp)
                .size(w, h).clip(CircleShape).selectable(selected, role = Role.Tab) { go(item) }
                .graphicsLayer {
                    scaleX = 1f + .12f * stretch * (1f - abs(position - i)).coerceAtLeast(0f)
                    scaleY = scaleX
                }, contentAlignment = Alignment.Center) {
                Glyph(item.icon, stringResource(item.title), 24.dp, tint)
            }
        }
    }
}
