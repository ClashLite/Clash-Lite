package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.StartedEffect
import app.clashlite.android.text
import app.clashlite.home.bytesLabel
import app.clashlite.ui.*
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject

// The service computes counts, remaining fraction, threshold and calendar date.
// Never add two unsigned counters as signed Longs on the UI thread.
internal data class ProfileQuota(
    val used: Double, val total: Double, val remaining: Double,
    val percent: Int, val fraction: Float, val nearLimit: Boolean,
    val expiryDate: String, val expiresAt: Long, val expired: Boolean
) {
    val metered get() = total > 0
    val usageOnly get() = !metered && used > 0

    // No periodic timer. Ignore a provider timestamp outside the platform's
    // millisecond range rather than letting overflow mark it as expired.
    fun waitMillis(now: Long): Long? {
        if (expiresAt !in 1..(Long.MAX_VALUE / 1000)) return null
        return (expiresAt * 1000 - now.coerceAtLeast(0)).coerceAtLeast(0)
    }

    companion object {
        fun read(row: JSONObject): ProfileQuota? = row.optJSONObject("quota")?.let { q ->
            ProfileQuota(q.optDouble("used", 0.0), q.optDouble("total", 0.0),
                q.optDouble("remain", 0.0), q.optInt("percent").coerceIn(0, 100),
                q.optDouble("ratio", 0.0).toFloat().coerceIn(0f, 1f), q.optBoolean("nearLimit"),
                q.text("expiryDate"), row.optJSONObject("usage")?.optLong("expire") ?: 0,
                q.optBoolean("expired"))
        }
    }
}

@Composable
internal fun QuotaReadout(quota: ProfileQuota) {
    if (quota.metered) {
        Text(tr(R.string.mobile_quota_left, bytesLabel(quota.remaining)),
            fontSize = 17.sp, fontWeight = FontWeight.SemiBold,
            color = if (quota.nearLimit) readableInk(palette.amber, palette.surface) else palette.onSurface)
        Caption(tr(R.string.mobile_quota_usage, bytesLabel(quota.used), bytesLabel(quota.total), quota.percent))
    } else if (quota.usageOnly) {
        Caption(tr(R.string.mobile_quota_used, bytesLabel(quota.used)))
    }
}

@Composable
internal fun QuotaDetail(quota: ProfileQuota) {
    if (quota.metered) Meter(quota.fraction, Modifier.fillMaxWidth(), warning = quota.nearLimit)
    if (quota.expiryDate.isEmpty()) return
    var expired by remember(quota) { mutableStateOf(quota.expired) }
    val scope = rememberCoroutineScope()
    StartedEffect(quota) {
        val job = scope.launch {
            val wait = quota.waitMillis(System.currentTimeMillis()) ?: return@launch
            expired = wait == 0L
            if (!expired) {
                delay(wait)
                expired = true
            }
        }
        return@StartedEffect { job.cancel() }
    }
    Caption(tr(if (expired) R.string.mobile_expired else R.string.mobile_expires, quota.expiryDate),
        if (expired) palette.error else palette.onSurfaceVariant)
}
