package app.clashlite.pages

import android.content.Intent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import app.clashlite.R
import app.clashlite.android.ServiceClient
import app.clashlite.android.writeDocument
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

// Only the language may change. No address, proxy details or profile data go into the file.
internal fun localizedBrowserCheck(source: String, chinese: Boolean): String {
    val marker = "<html lang=\"zh-CN\">"
    require(marker in source)
    return if (chinese) source else source.replaceFirst(marker, "<html lang=\"en\">")
}

@Composable
internal fun rememberBrowserCheck(client: ServiceClient): (() -> Unit)? {
    val context = LocalContext.current
    val resources = LocalResources.current
    val chinese = LocalConfiguration.current.locales[0].language == "zh"
    val scope = rememberCoroutineScope()
    var picking by rememberSaveable { mutableStateOf(false) }
    var writing by remember { mutableStateOf(false) }
    fun failed() = client.problem(resources.getString(R.string.browser_check_failed))
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/html")) { uri ->
        picking = false
        if (uri != null) {
            if (uri.scheme != "content") failed()
            else scope.launch {
                writing = true
                try {
                    writeDocument {
                        val source = context.assets.open("tools/webrtc-check.html").bufferedReader().use { it.readText() }
                        val html = localizedBrowserCheck(source, chinese)
                        requireNotNull(context.contentResolver.openOutputStream(uri, "wt")).use {
                            it.write(html.toByteArray(Charsets.UTF_8))
                        }
                    }
                    val view = Intent(Intent.ACTION_VIEW).setDataAndType(uri, "text/html")
                        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    // Some browsers reject content URIs. The saved page is still usable elsewhere.
                    try {
                        context.startActivity(view)
                    } catch (_: Exception) {
                        client.say(resources.getString(R.string.browser_check_saved))
                    }
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {
                    failed()
                } finally {
                    writing = false
                }
            }
        }
    }
    if (picking || writing) return null
    return {
        if (!picking && !writing) {
            picking = true
            try {
                picker.launch("ClashLite-WebRTC.html")
            } catch (_: Exception) {
                picking = false
                failed()
            }
        }
    }
}
