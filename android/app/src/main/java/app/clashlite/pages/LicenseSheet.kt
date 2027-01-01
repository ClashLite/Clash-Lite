package app.clashlite.pages

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.clashlite.R
import app.clashlite.ui.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.IOException

private data class NoticeEntry(val name: String, val license: String, val file: String)

@Composable
internal fun LicenseSheet(close: () -> Unit) {
    val context = LocalContext.current
    val entries = listOf(
        NoticeEntry("Concord", "GPL-3.0-or-later", "Concord-LICENSE.txt"),
        NoticeEntry("Concord", tr(R.string.mobile_license_source), "Concord-THIRD_PARTY_NOTICES.md"),
        NoticeEntry("AndroidX · Compose · Material 3", "Apache-2.0", "Apache-2.0.txt"),
        NoticeEntry("Liquid Glass Compose", "MITNC-1.1", "liquid-glass-LICENSE.txt"),
        NoticeEntry("Liquid Glass Compose", tr(R.string.mobile_license_source), "liquid-glass-NOTICE.txt"),
        NoticeEntry("Liquid Glass UI", "MIT", "LICENSE-liquid-glass-web.txt"),
        NoticeEntry("Backdrop · Shapes", "Apache-2.0", "Apache-2.0.txt"),
        NoticeEntry("image · qrcode", "Apache-2.0", "Apache-2.0.txt"),
        NoticeEntry("rqrr · quirc", "MIT + ISC", "rqrr.txt"),
        NoticeEntry("HevSocks5Tunnel · Hugeicons", "MIT", "icons-tunnel.txt"),
        NoticeEntry("Lucide", "ISC", "LICENSE-lucide.txt"),
        NoticeEntry("Devicon", "MIT", "LICENSE-devicon.txt"),
        NoticeEntry("flag-icons", "MIT", "LICENSE-flag-icons.txt"),
        NoticeEntry("Natural Earth", "Public domain", "natural-earth.txt")
    )
    var opened by remember { mutableStateOf<NoticeEntry?>(null) }
    val item = opened
    key(item) {
        LiteSheet(item?.name ?: tr(R.string.mobile_licenses), close, leading = {
            if (item != null) LiteTool({ opened = null }, tone = Tone.Plain) {
                Text(tr(R.string.mobile_back))
            }
        }) {
            if (item == null) {
                entries.forEach { entry ->
                    SettingRow(entry.name, open = { opened = entry }) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Caption(entry.license)
                            Glyph(R.drawable.ic_arrow_right_01, size = 16.dp)
                        }
                    }
                    SettingDivider()
                }
                SettingRow("Simple Icons") { Caption("CC0") }
            } else {
                BackHandler { opened = null }
                val error = tr(R.string.mobile_license_failed)
                val body by produceState<String?>(null, item) {
                    value = withContext(Dispatchers.IO) {
                        try {
                            context.assets.open("notices/${item.file}").bufferedReader().use { it.readText() }
                        } catch (_: IOException) { error }
                    }
                }
                SelectionContainer {
                    Text(body ?: tr(R.string.mobile_loading), modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                        color = palette.onSurfaceVariant, fontSize = 13.sp, lineHeight = 19.sp)
                }
            }
        }
    }
}
