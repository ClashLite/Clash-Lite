package app.clashlite.pages

import android.content.Intent
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.*
import androidx.core.net.toUri
import app.clashlite.BuildConfig
import app.clashlite.R
import app.clashlite.android.ServiceClient
import app.clashlite.ui.*

@Composable
internal fun SoftwareInfo(client: ServiceClient) {
    val state = client.state
    var licenses by remember { mutableStateOf(false) }
    Panel(contentPadding = SettingInsets) {
        Row(Modifier.fillMaxWidth().heightIn(min = SettingHeight).padding(vertical = 3.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Image(painterResource(R.drawable.ic_clash_lite), null, Modifier.size(48.dp))
            Column(Modifier.weight(1f)) {
                Text("ClashLite", fontWeight = FontWeight.Bold, fontSize = 20.sp)
                Caption(tr(R.string.mobile_app_version, BuildConfig.VERSION_NAME))
            }
            UpdateButton(client)
        }
        UpdateSettings(client)
        SettingDivider()
        SettingRow(tr(R.string.about_core)) {
            ValueTag(listOf("Concord", state.version).filter { it.isNotBlank() }.joinToString(" "))
        }
        SettingDivider()
        SettingRow(tr(R.string.about_ui)) { ValueTag("Jetpack Compose", TagTone.Muted) }
        SettingDivider()
        SettingRow("Android") { ValueTag(android.os.Build.VERSION.RELEASE, TagTone.Muted) }
        SettingDivider()
        SettingRow(tr(R.string.mobile_licenses), open = { licenses = true }) {
            Glyph(R.drawable.ic_arrow_right_01, size = 16.dp, tint = palette.onSurfaceVariant)
        }
    }
    if (licenses) LicenseSheet { licenses = false }
}

@Composable
internal fun ProjectLinks(client: ServiceClient) {
    val context = LocalContext.current
    fun open(url: String) {
        runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, url.toUri())) }
            .onFailure { client.problem(context.getString(R.string.mobile_external_failed)) }
    }
    SectionPanel(R.drawable.ic_link_01, tr(R.string.about_section_links)) {
        ProjectLink(R.string.about_website, R.drawable.ic_globe_02, "clashlite.github.io") {
            open("https://clashlite.github.io/ClashLite-web/")
        }
        SettingDivider()
        ProjectLink(R.string.about_source, R.drawable.mark_github, "ClashLite / Clash-Lite · android") {
            open("https://github.com/ClashLite/Clash-Lite/tree/android")
        }
        SettingDivider()
        ProjectLink(R.string.about_repository, R.drawable.mark_github, "ClashLite / ClashLite-web") {
            open("https://github.com/ClashLite/ClashLite-web")
        }
        SettingDivider()
        ProjectLink(R.string.about_community, R.drawable.mark_telegram, "Telegram") {
            open("https://t.me/+aDylVteIMMJhZGU1")
        }
    }
}

@Composable
private fun ProjectLink(title: Int, mark: Int, destination: String, open: () -> Unit) {
    val ink = when (mark) {
        R.drawable.mark_github -> palette.onSurface
        R.drawable.mark_telegram -> if (palette.isDark) androidx.compose.ui.graphics.Color(0xff63c7ff)
            else androidx.compose.ui.graphics.Color(0xff087eb7)
        R.drawable.ic_layers -> palette.tertiary
        else -> palette.primary
    }
    Row(Modifier.fillMaxWidth().optionHover().clickable(role = Role.Button, onClick = open)
        .heightIn(min = SettingHeight).padding(horizontal = 3.dp, vertical = 3.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(11.dp)) {
        Box(Modifier.size(38.dp), contentAlignment = Alignment.Center) {
            Glyph(mark, size = 22.dp, tint = ink)
        }
        Column(Modifier.weight(1f)) {
            Text(tr(title), fontSize = 15.sp, fontWeight = FontWeight.Medium)
            Caption(destination)
        }
        Glyph(R.drawable.ic_arrow_up_right, size = 16.dp, tint = palette.onSurfaceVariant)
    }
}
