package app.clashlite.pages

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.core.content.edit
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.*
import org.json.JSONObject

private enum class Section(val tab: Int, vararg val terms: Int) {
    Appearance(R.string.pref_general, R.string.appearance, R.string.theme,
        R.string.pref_component_style, R.string.pref_style_default, R.string.pref_style_glass,
        R.string.light, R.string.dark, R.string.system),
    Preferences(R.string.pref_general, R.string.pref_language_home, R.string.lang, R.string.mobile_auto_ip),
    Startup(R.string.pref_general, R.string.mobile_startup, R.string.mobile_start_page,
        R.string.mobile_boot_reminder, R.string.mobile_battery),
    System(R.string.pref_general, R.string.vpn_settings, R.string.vpn_notifications, R.string.mobile_notify_settings,
        R.string.mobile_tile),
    Reports(R.string.pref_general, R.string.log_diagnostic_export, R.string.mobile_secure_storage, R.string.mobile_secret_title,
        R.string.archive_title, R.string.archive_save, R.string.archive_restore, R.string.cloud_name, R.string.migration_title),
    Network(R.string.pref_network, R.string.mobile_ip6, R.string.match_dns,
        R.string.pref_port, R.string.custom_dns, R.string.mobile_main_dns, R.string.mobile_alternate_dns,
        R.string.dns_policy, R.string.dns_exceptions, R.string.dns_cache, R.string.net_port_fallback,
        R.string.net_sniffer, R.string.mobile_mtu, R.string.secure_dns, R.string.dns_tun,
        R.string.dns_advanced, R.string.dns_proxy_server, R.string.dns_direct_server, R.string.dns_respect,
        R.string.dns_bootstrap, R.string.dns_fallback_domains, R.string.dns_range),
    Engine(R.string.pref_network, R.string.mobile_core_state, R.string.mobile_engine, R.string.mobile_geo,
        R.string.mobile_core_control, R.string.mobile_startcore, R.string.mobile_core_stop, R.string.geo_manage,
        R.string.geo_title, R.string.geo_reset, R.string.core_retry, R.string.network_repair, R.string.network_reset),
    Software(R.string.pref_about, R.string.about_section_info, R.string.about_core, R.string.about_ui,
        R.string.mobile_core_version, R.string.mobile_licenses),
    Links(R.string.pref_about, R.string.about_section_links, R.string.about_website, R.string.about_source,
        R.string.about_repository, R.string.about_community)
}

@Composable
internal fun Settings(client: ServiceClient, bottom: Dp, appearance: @Composable () -> Unit) {
    val resources = LocalResources.current
    var tab by rememberSaveable { mutableIntStateOf(0) }
    var searching by rememberSaveable { mutableStateOf(false) }
    var query by remember { mutableStateOf("") }
    // 仅在当前设置页面有效。保留「关于」的滚动位置，但不保存解锁状态。
    val list = rememberLazyListState()
    var preview by remember { mutableStateOf(false) }
    if (preview) {
        DebugGallery(bottom) { preview = false }
        return
    }
    var dns by remember { mutableStateOf(false) }
    var tunnel by remember { mutableStateOf(false) }
    val report = rememberExport(client)
    val archive = rememberArchive(client)
    val migration = rememberMigration(client)
    val state = client.state
    val closeSearch = { searching = false; query = "" }
    BackHandler(searching || tab != 0) {
        if (searching) closeSearch() else tab = 0
    }
    PageHeader(R.string.settings) {
        IconTool(if (searching) R.drawable.ic_cancel_01 else R.drawable.ic_search_01,
            tr(if (searching) R.string.cancel else R.string.pref_search)) {
            if (searching) closeSearch() else searching = true
        }
    }
    val titles = Section.entries.map { it.tab }.distinct()
    val text = query.trim()
    val matched = Section.entries.filter { section ->
        if (!searching) section.tab == titles[tab]
        else resources.getString(section.tab).contains(text, true) ||
            section.terms.any { resources.getString(it).contains(text, true) } ||
            section == Section.Links && "GitHub Telegram".contains(text, true) ||
            section == Section.Software && ("ClashLite Concord Compose".contains(text, true) ||
                officialBuild && listOf(R.string.upgrade_check, R.string.upgrade_auto, R.string.upgrade_channel,
                    R.string.upgrade_mirror).any { resources.getString(it).contains(text, true) })
    }
    val policy = remember { mutableStateOf<JSONObject?>(null) }
    val needsPolicy = Section.Network in matched || Section.Startup in matched
    LaunchedEffect(client.ready, client.generation, needsPolicy) {
        if (client.ready && needsPolicy) policy.value = client.request("vpn", "summary" to true)
    }
    LaunchedEffect(tab, searching, text) { list.scrollToItem(0) }
    PageBody {
        Feed(bottom, state = list, spacing = 12.dp, floatingTabs = !searching, floatingBar = {
            Spacer(Modifier.height(6.dp))
            if (searching) LiteField(query, tr(R.string.pref_search), search = true, onCanvas = true) { query = it.take(80) }
            else AdaptiveTabs(titles.map { tr(it) }, tab) { tab = it }
        }) {
            if (matched.isEmpty()) item("empty") { EmptyHint(tr(R.string.no_results), Modifier.fillParentMaxHeight(.7f)) }
            items(matched, key = { it.name }) { section ->
                when (section) {
                    Section.Appearance -> appearance()
                    Section.Preferences -> LanguageAndHome(client)
                    Section.Startup -> StartupControls(client, policy)
                    Section.System -> SystemControls(client)
                    Section.Reports -> Reports(client, report, archive, migration)
                    Section.Network -> SectionPanel(R.drawable.ic_shield, tr(R.string.pref_network)) {
                        val editable = client.ready && state.networkEditable
                        Toggle(tr(R.string.mobile_ip6), state.ipv6, enabled = editable) {
                            client.send("ipv6", "enabled" to it)
                        }
                        SettingDivider()
                        Toggle(tr(R.string.net_sniffer), state.sniffer, tr(R.string.net_sniffer_hint), enabled = editable) {
                            client.send("sniffer", "enabled" to it)
                        }
                        SettingDivider()
                        SettingRow(tr(R.string.match_dns), open = { dns = true }) {
                            val mode = DnsMode.of(state.customDns, state.secureDns)
                            ValueTag(tr(mode.label), if (mode == DnsMode.Follow) TagTone.Muted else TagTone.Accent,
                                R.drawable.ic_arrow_right_01)
                        }
                        SettingDivider()
                        PortControl(client)
                        SettingDivider()
                        Toggle(tr(R.string.net_port_fallback), state.portFallback, tr(R.string.net_port_fallback_hint),
                            enabled = editable && !state.portLocked) {
                            client.send("port_fallback", "enabled" to it)
                        }
                        SettingDivider()
                        MtuControl(client, policy)
                        SettingDivider()
                        SettingAction(tr(R.string.dns_tun), tr(R.string.dns_inspect), enabled = client.ready) {
                            tunnel = true
                        }
                    }
                    Section.Engine -> EngineControls(client)
                    Section.Software -> SoftwareInfo(client) { preview = true }
                    Section.Links -> ProjectLinks(client)
                }
            }
        }
    }
    if (dns) DnsEditor(client) { dns = false }
    if (tunnel) TunnelPreview(client) { tunnel = false }
}

@Composable
private fun LanguageAndHome(client: ServiceClient) {
    val activity = LocalActivity.current ?: return
    val prefs = remember(activity) { activity.getSharedPreferences("appearance", Context.MODE_PRIVATE) }
    val language = remember(prefs) { prefs.getInt("language", 0) }
    SectionPanel(R.drawable.ic_home_01, tr(R.string.pref_language_home)) {
        SettingSelect(tr(R.string.lang), listOf(tr(R.string.system), "简体中文", "English"), language) {
            if (language != it) {
                prefs.edit { putInt("language", it) }
                activity.recreate()
            }
        }
        SettingDivider()
        Toggle(tr(R.string.mobile_auto_ip), client.autoIp,
            tr(R.string.mobile_auto_ip_note), onChange = client::changeAutoIp)
    }
}
