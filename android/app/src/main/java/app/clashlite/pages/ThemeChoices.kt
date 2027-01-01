package app.clashlite.pages

import android.app.ActivityManager
import android.os.Build
import androidx.compose.foundation.*
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.clashlite.R
import app.clashlite.home.GlobePreviews
import app.clashlite.home.rememberGlobePreviews
import app.clashlite.ui.*
import io.github.ershisiqiaomingyue.liquidglass.core.GlassRendering
import io.github.ershisiqiaomingyue.liquidglass.core.GlassTheme

internal enum class GlassWarning(val message: Int) {
    Static(R.string.pref_glass_static), Blur(R.string.pref_glass_blur),
    LowRam(R.string.pref_glass_low_ram), Pressure(R.string.pref_glass_pressure)
}

// 只在主动开启时读取一次系统信息。系统可用的物理内存不等于标称容量，未知值不作低配判断。
internal fun glassWarning(sdk: Int, accelerated: Boolean, rendering: GlassRendering,
    memory: () -> GlassWarning?): GlassWarning? = when {
    sdk < 31 || !accelerated || rendering == GlassRendering.Basic -> GlassWarning.Static
    sdk < 33 || rendering == GlassRendering.Blur -> GlassWarning.Blur
    else -> memory()
}

internal fun glassMemoryWarning(lowRam: Boolean, pressure: Boolean, totalBytes: Long): GlassWarning? = when {
    pressure -> GlassWarning.Pressure
    lowRam || totalBytes in 1L..(3L shl 30) -> GlassWarning.LowRam
    else -> null
}

@Composable
internal fun GlassStyleSetting(enabled: Boolean, save: (Boolean) -> Unit) {
    val view = LocalView.current
    val rendering = GlassTheme.rendering
    var pending by rememberSaveable(enabled) { mutableStateOf<GlassWarning?>(null) }
    SettingSelect(tr(R.string.pref_component_style),
        listOf(tr(R.string.pref_style_default), tr(R.string.pref_style_glass)), if (enabled) 1 else 0,
        marks = glassChoiceMarks(listOf(R.drawable.ic_grid, R.drawable.ic_layers))) { index ->
        val next = index == 1
        if (next == enabled) return@SettingSelect
        pending = if (!next) null else glassWarning(Build.VERSION.SDK_INT, view.isHardwareAccelerated, rendering) {
            val manager = view.context.getSystemService(ActivityManager::class.java) ?: return@glassWarning null
            val info = ActivityManager.MemoryInfo()
            try {
                manager.getMemoryInfo(info)
            } catch (_: SecurityException) {
                // 部分系统限制内存查询，仍可使用系统低内存设备标志。
            }
            glassMemoryWarning(manager.isLowRamDevice, info.lowMemory, info.totalMem)
        }
        if (pending == null) save(next)
    }
    val warning = pending ?: return
    GlassWarningDialog(warning, { pending = null }) {
        if (pending != null) {
            pending = null
            save(true)
        }
    }
}

@Composable
internal fun GlassWarningDialog(warning: GlassWarning, dismiss: () -> Unit, confirm: () -> Unit) {
    LiteDialog(tr(R.string.pref_glass_prompt), dismiss, actions = {
        DialogAction(dismiss, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
        DialogAction(confirm) { Text(tr(R.string.pref_glass_continue)) }
    }) { Text(tr(warning.message), color = palette.onSurfaceVariant, fontSize = 14.sp, lineHeight = 21.sp) }
}

private val daylight = Brush.linearGradient(listOf(Color.White, Color(0xffdeefff)))
private val starlight = Brush.linearGradient(listOf(Color(0xff0d1422), Color(0xff1a2c49)))

@Composable
private fun GlobeThemePreview(value: Int, active: Boolean, globes: GlobePreviews?) {
    val frame = RoundedCornerShape(12.dp)
    val screen = RoundedCornerShape(9.dp)
    val edge = if (active) palette.primary else Color.Transparent
    Spacer(Modifier.fillMaxWidth().border(2.dp, edge, frame).padding(3.dp)
        .aspectRatio(1.72f).clip(screen).drawWithCache {
            val split = if (value == 0) Path().apply {
                moveTo(size.width * .64f, 0f)
                lineTo(size.width, 0f)
                lineTo(size.width, size.height)
                lineTo(size.width * .36f, size.height)
                close()
            } else null
            onDrawBehind {
                drawRect(if (value == 2) starlight else daylight)
                globes?.draw(this, dark = value == 2)
                if (split != null) clipPath(split) {
                    drawRect(starlight)
                    globes?.draw(this, dark = true)
                }
            }
        })
}

@Composable
internal fun ThemeChoices(theme: Int, change: (Int) -> Unit) {
    val globes = rememberGlobePreviews()
    val options = listOf(1 to tr(R.string.light), 2 to tr(R.string.dark), 0 to tr(R.string.system))
    Row(Modifier.fillMaxWidth().selectableGroup().padding(vertical = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        options.forEach { (value, name) ->
            val active = theme == value
            val outerShape = RoundedCornerShape(12.dp)
            Column(
                Modifier.weight(1f).clip(outerShape)
                    .selectable(active, role = Role.RadioButton) { change(value) },
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(7.dp)
            ) {
                GlobeThemePreview(value, active, globes)
                Text(
                    name,
                    fontSize = 13.sp,
                    lineHeight = 18.sp,
                    fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium,
                    color = if (active) palette.onSurface else palette.onSurfaceVariant
                )
            }
        }
    }
}
