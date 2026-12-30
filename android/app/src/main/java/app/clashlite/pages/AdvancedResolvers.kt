package app.clashlite.pages

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import org.json.JSONObject

// No listener, interface, service action, or raw profile is accepted here.
internal data class ResolverOptions(
    val bootstrap: String = "", val proxy: String = "", val direct: String = "",
    val respect: Boolean = false, val range: String = "198.18.0.1/16",
    val geo: Boolean = false, val country: String = "CN",
    val networks: String = "", val domains: String = ""
) {
    fun complete(fakeIp: Boolean, hasFallback: Boolean) = (!respect || proxy.isNotBlank()) && (!fakeIp || range.isNotBlank()) &&
        (!hasFallback || !geo || country.isNotBlank())

    fun fields(): Map<String, Any> = mapOf(
        "bootstrap" to bootstrap, "proxy" to proxy, "direct" to direct, "respect_rules" to respect,
        "fake_range" to range.trim().ifEmpty { "198.18.0.1/16" },
        "geoip" to geo, "country" to country.trim().uppercase().ifEmpty { "CN" },
        "cidr" to networks, "domains" to domains
    )

    companion object {
        fun read(data: JSONObject) = ResolverOptions(data.text("bootstrap"), data.text("proxy"), data.text("direct"),
            data.optBoolean("respect_rules"), data.text("fake_range"), data.optBoolean("geoip"),
            data.text("country"), data.text("cidr"), data.text("domains"))
    }
}

@Composable
internal fun AdvancedResolvers(options: ResolverOptions, fake: Boolean, fallback: Boolean, enabled: Boolean,
                               update: (ResolverOptions) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    SettingDivider()
    SettingRow(tr(R.string.dns_advanced), open = { expanded = !expanded }) {
        Glyph(if (expanded) R.drawable.ic_arrow_up_01 else R.drawable.ic_arrow_down_01, size = 17.dp)
    }
    if (!expanded) return
    val optional = tr(R.string.dns_optional)
    ResolverInput(R.string.dns_bootstrap, options.bootstrap, tr(R.string.dns_bootstrap_hint)) {
        update(options.copy(bootstrap = it))
    }
    ResolverInput(R.string.dns_proxy_server, options.proxy, optional) { update(options.copy(proxy = it)) }
    ResolverInput(R.string.dns_direct_server, options.direct, optional) { update(options.copy(direct = it)) }
    Toggle(tr(R.string.dns_respect), options.respect, enabled = enabled) { update(options.copy(respect = it)) }
    if (options.respect && options.proxy.isBlank()) Caption(tr(R.string.dns_respect_error), palette.error)
    if (fake) ResolverInput(R.string.dns_range, options.range, "198.18.0.1/16") { update(options.copy(range = it)) }
    if (fallback) {
        SettingDivider()
        Toggle(tr(R.string.dns_geo), options.geo, enabled = enabled) { update(options.copy(geo = it)) }
        if (options.geo) LiteField(options.country, tr(R.string.dns_country)) { if (it.length <= 8) update(options.copy(country = it)) }
        ResolverInput(R.string.dns_fallback_cidr, options.networks, "192.0.2.0/24") { update(options.copy(networks = it)) }
        ResolverInput(R.string.dns_fallback_domains, options.domains, "+.example.test") { update(options.copy(domains = it)) }
    }
    LiteTool({ update(ResolverOptions()) }, enabled = enabled && options != ResolverOptions()) {
        Text(tr(R.string.dns_reset_advanced))
    }
}

@Composable
private fun BooleanDetail(label: Int, enabled: Boolean) {
    SettingDivider()
    SettingRow(tr(label)) {
        ValueTag(tr(if (enabled) R.string.editor_yes else R.string.editor_no),
            if (enabled) TagTone.Positive else TagTone.Muted)
    }
}

@Composable
internal fun ResolverPreview(view: JSONObject, close: () -> Unit) {
    LiteDialog(tr(R.string.dns_preview), close, secure = true) {
        Column {
            SettingRow(tr(R.string.dns_preview_mode)) { ValueTag(view.text("mode")) }
            val counts = listOf("nameserver" to R.string.mobile_main_dns, "fallback" to R.string.mobile_alternate_dns,
                "policies" to R.string.dns_policy, "filter" to R.string.dns_exceptions,
                "bootstrap" to R.string.dns_bootstrap, "proxy" to R.string.dns_proxy_server,
                "direct" to R.string.dns_direct_server, "cidr" to R.string.dns_fallback_cidr,
                "domains" to R.string.dns_fallback_domains)
            for ((key, label) in counts) {
                val count = view.optInt(key)
                if (count > 0 && (key !in setOf("cidr", "domains") || view.optInt("fallback") > 0)) {
                    SettingDivider()
                    SettingRow(tr(label)) { ValueTag(count.toString(), TagTone.Muted) }
                }
            }
            BooleanDetail(R.string.dns_respect, view.optBoolean("respect"))
            if (view.optInt("direct") > 0) BooleanDetail(R.string.dns_follow, view.optBoolean("follow"))
            if (view.optInt("fallback") > 0) BooleanDetail(R.string.dns_geo, view.optBoolean("geoip"))
        }
        Caption(tr(R.string.dns_preview_hint))
    }
}

// Only a count and capture mode are returned. Leave package names inside
// the rules page and never call VpnService.prepare from a read-only sheet.
@Composable
internal fun TunnelPreview(client: ServiceClient, close: () -> Unit) {
    val state = client.state
    var info by remember(client.generation) { mutableStateOf<JSONObject?>(null) }
    var failed by remember { mutableStateOf(false) }
    var attempt by remember { mutableIntStateOf(0) }
    LaunchedEffect(client.ready, client.generation, attempt) {
        if (!client.ready) return@LaunchedEffect
        failed = false
        info = client.request("vpn", "summary" to true)
        failed = info == null
    }
    LiteDialog(tr(R.string.dns_tun), close) {
        val data = info
        if (data == null) {
            if (failed) LiteTool({ attempt++ }, enabled = client.ready) { Text(tr(R.string.mobile_retry)) }
            else Caption(tr(R.string.mobile_loading))
            return@LiteDialog
        }
        val mode = CaptureMode.from(data.optBoolean("enabled"), data.optBoolean("include"))
        val count = data.optInt("count", -1)
        Column {
            SettingRow("Android · VpnService") { VpnStateTag(state) }
            SettingDivider()
            if (data.optBoolean("invalid") || count !in 0..1024 || mode == CaptureMode.Include && count == 0) {
                Column(Modifier.padding(vertical = 10.dp)) {
                    Caption(tr(R.string.mobile_scope_damaged), palette.error)
                }
            } else {
                SettingRow(tr(R.string.mobile_vpn_scope), tr(mode.title)) {
                    if (mode != CaptureMode.All) ValueTag(count.toString())
                }
            }
            SettingDivider()
            SettingRow(tr(R.string.mobile_mtu)) { ValueTag(data.optInt("mtu").toString()) }
            SettingDivider()
            SettingRow(tr(R.string.match_dns)) {
                ValueTag(tr(DnsMode.of(state.customDns, state.secureDns).label))
            }
            BooleanDetail(R.string.mobile_ip6, state.ipv6)
            BooleanDetail(R.string.net_sniffer, state.sniffer)
        }
        Caption(tr(R.string.dns_tun_hint))
    }
}
