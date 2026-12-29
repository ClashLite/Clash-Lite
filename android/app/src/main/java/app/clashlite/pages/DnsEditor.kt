package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.ServiceClient
import app.clashlite.android.text
import app.clashlite.ui.*
import kotlinx.coroutines.launch

/** Keep the draft out of saved instance state. DNS URLs can contain user-specific paths. */
internal data class DnsForm(
    val revision: Long, val custom: Boolean, val primary: String, val fallback: String,
    val policy: String, val fakeIp: Boolean, val filter: String
) {
    fun canApply(base: DnsForm) = revision == base.revision &&
        if (custom) primary.isNotBlank() && this != base else base.custom

    fun arguments() = arrayOf<Pair<String, Any?>>(
        "revision" to revision, "custom" to custom, "nameserver" to primary,
        "fallback" to fallback, "policy" to policy, "fake_ip" to fakeIp, "fake_ip_filter" to filter
    )
}

@Composable
private fun ResolverInput(label: Int, value: String, hint: String, change: (String) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
        Caption(tr(label))
        LiteField(value, hint, maxLines = 4, keyboard = KeyboardType.Uri, update = change)
    }
}

@Composable
internal fun DnsEditor(client: ServiceClient, close: () -> Unit) {
    var base by remember { mutableStateOf<DnsForm?>(null) }
    var draft by remember { mutableStateOf<DnsForm?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    var failed by remember { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(client.ready, client.generation, attempt) {
        if (!client.ready || base != null) return@LaunchedEffect
        failed = false
        val data = client.request("dns")
        if (data == null || !data.has("revision")) {
            failed = true
            return@LaunchedEffect
        }
        base = DnsForm(data.getLong("revision"), data.optBoolean("custom"),
            data.text("nameserver"), data.text("fallback"), data.text("policy"),
            data.optBoolean("fake_ip", true), data.text("fake_ip_filter"))
        draft = base
    }
    val state = client.state
    val ready = client.ready && state.networkEditable && !saving
    LiteDialog(tr(R.string.match_dns), close) {
        val original = base
        val edit = draft
        if (original == null || edit == null) {
            if (failed) LiteTool({ attempt++ }, enabled = client.ready) { Text(tr(R.string.mobile_retry)) }
            else Caption(tr(R.string.mobile_loading))
            return@LiteDialog
        }
        Toggle(tr(R.string.custom_dns), edit.custom, enabled = !saving) { draft = edit.copy(custom = it) }
        if (edit.custom) {
            ResolverInput(R.string.mobile_main_dns, edit.primary, tr(R.string.mobile_dns_hint)) {
                draft = edit.copy(primary = it)
            }
            ResolverInput(R.string.mobile_alternate_dns, edit.fallback, tr(R.string.dns_optional)) {
                draft = edit.copy(fallback = it)
            }
            ResolverInput(R.string.dns_policy, edit.policy, "+.corp.test=192.0.2.1") {
                draft = edit.copy(policy = it)
            }
            Toggle("Fake-IP", edit.fakeIp, tr(R.string.dns_mapping_hint), enabled = !saving) {
                draft = edit.copy(fakeIp = it)
            }
            if (edit.fakeIp) ResolverInput(R.string.dns_exceptions, edit.filter, "*.lan, +.local") {
                draft = edit.copy(filter = it)
            }
        }
        if (state.phase == "running") {
            SettingDivider()
            SettingAction(tr(R.string.dns_cache), tr(R.string.dns_flush), enabled = ready) {
                client.send("flush_dns")
            }
        }
        DialogFooter {
            LiteTool(close, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            LiteAction({
                saving = true
                scope.launch {
                    try {
                        if (client.request("save_dns", *edit.arguments()) != null) close()
                    } finally {
                        saving = false
                    }
                }
            }, enabled = ready && edit.canApply(original)) { Text(tr(R.string.save)) }
        }
    }
}
