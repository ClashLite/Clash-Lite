package app.clashlite.pages

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import app.clashlite.R
import app.clashlite.android.ServiceClient
import app.clashlite.android.writeDocument
import app.clashlite.android.text
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

internal data class ReportFilter(val query: LogQuery, val frame: Long, val source: Boolean = false) {
    val fileName get() = when {
        !source -> "ClashLite-filtered.txt"
        query.core -> "ClashLite-core.txt"
        else -> "ClashLite-app.txt"
    }

    suspend fun prepare(client: ServiceClient) = if (source) {
        client.request("log_source", "core" to query.core, "ascending" to query.ascending, "frame" to frame)
    } else client.request("log_report", "query" to query.json(), "frame" to frame)
}

@Composable
internal fun rememberExport(client: ServiceClient): () -> Unit {
    val write = rememberReportWriter(client)
    return { write(null) }
}

/**
 * Freeze the already redacted report before leaving the Activity. The system picker
 * backgrounds the UI, which intentionally releases the raw log buffers.
 */
@Composable
internal fun rememberReportWriter(client: ServiceClient): (ReportFilter?) -> Unit {
    val context = LocalContext.current
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    var pending by rememberSaveable { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    fun failure() = client.problem(resources.getString(R.string.log_export_failed))
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) { uri ->
        val report = pending
        pending = null
        if (uri != null) {
            if (report.isNullOrEmpty() || uri.scheme != "content") failure()
            else scope.launch {
                busy = true
                try {
                    val ok = writeDocument {
                        context.contentResolver.openOutputStream(uri, "wt")?.use { stream ->
                            stream.write(report.toByteArray(Charsets.UTF_8))
                            true
                        } ?: false
                    }
                    if (ok) client.success(resources.getString(R.string.mobile_exported)) else failure()
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) { failure() }
                finally { busy = false }
            }
        }
    }
    return { filter ->
        if (busy || pending != null) client.say(resources.getString(R.string.mobile_busy))
        else {
            busy = true
            scope.launch {
                try {
                    val reply = if (filter == null) client.request("diagnostic")
                    else filter.prepare(client)
                    if (reply != null) {
                        val text = reply.text("text")
                        if (text.isBlank()) failure()
                        else {
                            pending = text
                            picker.launch(filter?.fileName ?: "ClashLite-diagnostic.txt")
                        }
                    } else if (!client.ready) failure()
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {
                    pending = null
                    failure()
                } finally { busy = false }
            }
        }
    }
}
