package app.clashlite.pages

import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import androidx.core.graphics.createBitmap
import app.clashlite.R
import app.clashlite.ui.Glyph
import app.clashlite.ui.palette
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

private val IconSize = 34.dp

// 只缓存当前列表中的缩略图，退出页面或手动刷新后释放，图标不经过 VPN 进程。
internal class AppIcons(private val packages: PackageManager, private val size: Int) {
    private val cache = object : LruCache<String, Bitmap>(1536 * 1024) {
        override fun sizeOf(key: String, value: Bitmap) = value.allocationByteCount
    }
    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    private val io = Dispatchers.IO.limitedParallelism(2)

    fun cached(id: String): Bitmap? = cache.get(id)

    suspend fun load(id: String): Bitmap? = withContext(io) {
        cached(id)?.let { return@withContext it }
        try {
            val icon = packages.getApplicationIcon(id).mutate()
            val bitmap = createBitmap(size, size)
            icon.setBounds(0, 0, size, size)
            icon.draw(Canvas(bitmap))
            cache.put(id, bitmap)
            bitmap
        } catch (_: PackageManager.NameNotFoundException) {
            null
        } catch (_: RuntimeException) {
            // 应用更新期间，系统可能已替换资源或收回包可见性。
            null
        }
    }
}

@Composable
internal fun rememberAppIcons(refresh: Int): AppIcons {
    val packages = LocalContext.current.applicationContext.packageManager
    val pixels = with(LocalDensity.current) { IconSize.roundToPx().coerceIn(1, 144) }
    return remember(packages, pixels, refresh) { AppIcons(packages, pixels) }
}

@Composable
internal fun AppIcon(app: AndroidApp, icons: AppIcons) {
    key(icons, app.id, app.missing) {
        val initial = if (app.missing) null else icons.cached(app.id)
        val image by produceState(initial) {
            if (initial == null && !app.missing) value = icons.load(app.id)
        }
        Box(Modifier.size(IconSize), contentAlignment = Alignment.Center) {
            val icon = image
            if (icon != null) Image(icon.asImageBitmap(), null, Modifier.size(IconSize))
            else Glyph(R.drawable.ic_grid, size = 23.dp, tint = palette.onSurfaceVariant)
        }
    }
}
