package app.clashlite.pages

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.*
import org.json.JSONObject
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import android.net.Uri
import kotlinx.coroutines.flow.first

private enum class Section(val tab: Int, vararg val terms: Int) {
    Appearance(R.string.pref_general, R.string.appearance, R.string.theme, R.string.lang, R.string.pref_accent,
        R.string.minimal_home, R.string.pick_color),
    HomeLayout(R.string.pref_general, R.string.mobile_home_cards, R.string.traffic, R.string.exit_ip, R.string.mobile_auto_ip),
    System(R.string.pref_general, R.string.vpn_settings, R.string.vpn_notifications, R.string.mobile_notify_settings),
    Reports(R.string.pref_general, R.string.log_diagnostic_export, R.string.mobile_secure_storage, R.string.mobile_secret_title),
    Network(R.string.pref_network, R.string.mobile_policy, R.string.mobile_ip6, R.string.match_dns,
        R.string.pref_port, R.string.apps, R.string.custom_dns),
    Engine(R.string.pref_network, R.string.mobile_core_state, R.string.mobile_engine, R.string.mobile_geo,
        R.string.mobile_startcore, R.string.mobile_core_stop),
    Software(R.string.pref_about, R.string.about_section_info, R.string.about_core, R.string.about_ui, R.string.mobile_core_version),
    Links(R.string.pref_about, R.string.about_section_links, R.string.about_website, R.string.about_source,
        R.string.about_repository, R.string.about_community)
}

@Composable
internal fun Settings(client: ServiceClient, bottom: Dp, back: () -> Unit, appearance: @Composable () -> Unit) {
    val context = LocalContext.current
    var tab by rememberSaveable { mutableIntStateOf(0) }
    var searching by rememberSaveable { mutableStateOf(false) }
    var query by remember { mutableStateOf("") }
    var editor by rememberSaveable { mutableStateOf(false) }
    var dns by remember { mutableStateOf(false) }
    val report = rememberExport(client)
    val state = client.state
    val list = rememberLazyListState()
    val closeSearch = { searching = false; query = "" }
    BackHandler(!editor && (searching || tab != 0)) {
        if (searching) closeSearch() else tab = 0
    }
    if (editor) {
        ToolHeader(tr(R.string.mobile_policy), { editor = false })
        ScopeEditor(client, bottom) { editor = false }
        return
    }
    ToolHeader(tr(R.string.settings), { if (searching) closeSearch() else back() }) {
        IconTool(if (searching) R.drawable.ic_cancel_01 else R.drawable.ic_search_01,
            tr(if (searching) R.string.cancel else R.string.pref_search)) {
            if (searching) closeSearch() else searching = true
        }
    }
    val titles = Section.entries.map { it.tab }.distinct()
    val text = query.trim()
    val matched = Section.entries.filter { section ->
        if (!searching) section.tab == titles[tab]
        else context.getString(section.tab).contains(text, true) ||
            section.terms.any { context.getString(it).contains(text, true) } ||
            section == Section.Links && "GitHub Telegram".contains(text, true) ||
            section == Section.Software && "ClashLite Concord Compose".contains(text, true)
    }
    val policy = remember { mutableStateOf<JSONObject?>(null) }
    LaunchedEffect(client.ready, editor, Section.Network in matched) {
        if (client.ready && Section.Network in matched) policy.value = client.request("vpn")
    }
    LaunchedEffect(tab, searching, text) { list.scrollToItem(0) }
    Spacer(Modifier.height(6.dp))
    if (searching) LiteField(query, tr(R.string.pref_search), search = true, onCanvas = true) { query = it.take(80) }
    else AdaptiveTabs(titles.map { tr(it) }, tab) { tab = it }
    LazyColumn(state = list, contentPadding = PaddingValues(top = 12.dp, bottom = bottom),
        verticalArrangement = Arrangement.spacedBy(12.dp)) {
        if (matched.isEmpty()) item("empty") { EmptyHint(tr(R.string.no_results), Modifier.fillParentMaxHeight(.7f)) }
        items(matched, key = { it.name }) { section ->
            when (section) {
                Section.Appearance -> appearance()
                Section.HomeLayout -> app.clashlite.home.HomeLayoutSettings(client)
                Section.System -> SystemControls(client)
                Section.Reports -> Reports(client, report)
                Section.Network -> Panel {
                    SectionTitle(R.drawable.ic_shield, tr(R.string.pref_network))
                    SettingRow(tr(R.string.mobile_policy), open = { editor = true }) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            policy.value?.let { settings ->
                                Text(tr(when {
                                    !settings.optBoolean("enabled") -> R.string.mobile_vpn_all
                                    settings.optBoolean("include") -> R.string.mobile_vpn_include
                                    else -> R.string.mobile_vpn_exclude
                                }), modifier = Modifier.weight(1f, fill = false), color = palette.onSurfaceVariant, fontSize = 13.sp)
                            }
                            Glyph(R.drawable.ic_arrow_right_01, size = 16.dp)
                        }
                    }
                    SettingDivider()
                    Toggle(tr(R.string.mobile_ip6), state.ipv6, enabled = !state.busy) {
                        client.send("ipv6", "enabled" to it)
                    }
                    SettingDivider()
                    SettingRow(tr(R.string.match_dns), open = { dns = true }) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(tr(if (state.customDns) R.string.custom_dns else R.string.mobile_inherit),
                                Modifier.weight(1f, fill = false), fontSize = 13.sp, color = palette.onSurfaceVariant)
                            Glyph(R.drawable.ic_arrow_right_01, size = 16.dp)
                        }
                    }
                    SettingDivider()
                    PortControl(client)
                }
                Section.Engine -> EngineControls(client)
                Section.Software -> SoftwareInfo(state)
                Section.Links -> ProjectLinks(client)
            }
        }
    }
    if (dns) DnsEditor(client) { dns = false }
}

@Composable
private fun DnsEditor(client: ServiceClient, close: () -> Unit) {
    var custom by remember { mutableStateOf(false) }
    var primary by remember { mutableStateOf("") }
    var fallback by remember { mutableStateOf("") }
    var loaded by remember { mutableStateOf(false) }
    LaunchedEffect(client.ready) {
        if (!client.ready || loaded) return@LaunchedEffect
        val settings = client.request("dns") ?: return@LaunchedEffect
        custom = settings.optBoolean("custom")
        primary = settings.text("nameserver")
        fallback = settings.text("fallback")
        loaded = true
    }
    LiteDialog(tr(R.string.match_dns), close) {
        Toggle(tr(R.string.custom_dns), custom, enabled = loaded) { custom = it }
        if (custom) {
            Caption(tr(R.string.mobile_dns_hint))
            LiteField(primary, tr(R.string.mobile_main_dns), minLines = 2, maxLines = 4, keyboard = KeyboardType.Uri) { primary = it }
            LiteField(fallback, tr(R.string.mobile_alternate_dns), minLines = 2, maxLines = 4, keyboard = KeyboardType.Uri) { fallback = it }
        }
        DialogFooter {
            LiteTool(close, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            LiteAction({
                client.send("save_dns", "custom" to custom, "nameserver" to primary,
                    "fallback" to fallback, onAccepted = close)
            }, enabled = loaded && (!custom || primary.isNotBlank())) { Text(tr(R.string.save)) }
        }
    }
}

@Composable
internal fun rememberExport(client: ServiceClient): () -> Unit {
    val context = LocalContext.current
    var destination by remember { mutableStateOf<Uri?>(null) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) {
        destination = it
    }
    LaunchedEffect(destination) {
        val uri = destination ?: return@LaunchedEffect
        try {
            val bound = withTimeoutOrNull(6000) { snapshotFlow { client.ready }.first { it } }
            val report = if (bound == true) client.request("diagnostic")?.text("text") else null
            val ok = !report.isNullOrEmpty() && uri.scheme == "content" && withContext(Dispatchers.IO) {
                context.contentResolver.openOutputStream(uri, "wt")?.use { stream ->
                    stream.write(report.toByteArray())
                    true
                } ?: false
            }
            if (ok) client.success(context.getString(R.string.mobile_exported))
            else client.problem(context.getString(R.string.log_export_failed))
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            client.problem(context.getString(R.string.log_export_failed))
        } finally { destination = null }
    }
    return {
        runCatching { picker.launch("ClashLite-diagnostic.txt") }.onFailure {
            client.problem(context.getString(R.string.log_export_failed))
        }
    }
}
