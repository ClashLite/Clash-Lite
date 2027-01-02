package app.clashlite.pages

import android.content.Intent
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.*
import androidx.core.net.toUri
import app.clashlite.BuildConfig
import app.clashlite.R
import app.clashlite.android.officialBuild
import app.clashlite.android.ServiceClient
import app.clashlite.ui.*

@Composable
internal fun SoftwareInfo(client: ServiceClient) {
    val state = client.state
    var licenses by remember { mutableStateOf(false) }
    Panel(contentPadding = SettingInsets) {
        Row(Modifier.fillMaxWidth().heightIn(min = SettingHeight).padding(vertical = if (LocalPageFrame.current.rail) 10.dp else 6.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                BrandMark(about = true)
                Column(Modifier.weight(1f)) {
                    Text("ClashLite", fontWeight = FontWeight.Bold, fontSize = 20.sp)
                    val label = if (officialBuild) R.string.mobile_release_version else R.string.mobile_app_version
                    Caption(tr(label, BuildConfig.VERSION_NAME))
                }
            }
            UpdateButton(client)
        }
        UpdateSettings(client)
        SettingDivider()
        SettingRow(tr(R.string.about_core)) {
            ValueTag(listOf("Concord", state.version).filter { it.isNotBlank() }.joinToString(" "), TagTone.Muted)
        }
        SettingDivider()
        SettingRow(tr(R.string.about_ui)) { ValueTag("Jetpack Compose", TagTone.Muted) }
        SettingDivider()
        SettingRow("Android") { ValueTag(android.os.Build.VERSION.RELEASE, TagTone.Muted) }
        SettingDivider()
        SettingRow(tr(R.string.mobile_licenses), open = { licenses = true }) {
            Glyph(R.drawable.ic_arrow_right_01, size = 16.dp)
        }
    }
    if (licenses) LicenseSheet { licenses = false }
}

internal enum class ProjectLink(val title: Int, val mark: Int, val destination: String, val url: String) {
    Website(R.string.about_website, R.drawable.ic_globe_02, "clashlite.github.io",
        "https://clashlite.github.io/ClashLite-web/"),
    Source(R.string.about_source, R.drawable.mark_github, "ClashLite / Clash-Lite",
        "https://github.com/ClashLite/Clash-Lite"),
    Web(R.string.about_repository, R.drawable.mark_github, "ClashLite / ClashLite-web",
        "https://github.com/ClashLite/ClashLite-web"),
    Community(R.string.about_community, R.drawable.mark_telegram, "Telegram",
        "https://t.me/+aDylVteIMMJhZGU1"),
    Glass(R.string.about_glass, R.drawable.mark_github, "ershisiqiaomingyue / liquid-glass-compose",
        "https://github.com/ershisiqiaomingyue/liquid-glass-compose")
}

@Composable
internal fun ProjectLinks(client: ServiceClient) {
    val context = LocalContext.current
    val resources = LocalResources.current
    fun open(url: String) {
        runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, url.toUri())) }
            .onFailure { client.problem(resources.getString(R.string.mobile_external_failed)) }
    }
    SectionPanel(R.drawable.ic_link_01, tr(R.string.about_section_links)) {
        ProjectLink.entries.forEachIndexed { index, link ->
            if (index > 0) SettingDivider()
            ProjectLinkRow(link, open = { open(link.url) }, copy = {
                copyText(context, client, link.url, R.string.about_link_copied,
                    R.string.about_link_copy_failed, sensitive = false)
            })
        }
    }
}

@Composable
private fun ProjectLinkRow(link: ProjectLink, open: () -> Unit, copy: () -> Unit) {
    Row(Modifier.fillMaxWidth().settingClick(tr(R.string.about_copy_link), copy, open)
        .heightIn(min = SettingHeight).padding(horizontal = 3.dp, vertical = 3.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(11.dp)) {
        Box(Modifier.size(38.dp), contentAlignment = Alignment.Center) {
            Glyph(link.mark, size = 22.dp)
        }
        Column(Modifier.weight(1f)) {
            Text(tr(link.title), fontSize = 15.sp, fontWeight = FontWeight.Medium)
            Caption(link.destination)
        }
        Glyph(R.drawable.ic_arrow_up_right, size = 16.dp)
    }
}
