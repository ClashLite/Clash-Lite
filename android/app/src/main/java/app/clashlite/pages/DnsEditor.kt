package app.clashlite.pages

import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.ServiceClient
import app.clashlite.android.array
import app.clashlite.android.strings
import app.clashlite.android.text
import app.clashlite.ui.*
import kotlinx.coroutines.launch
import org.json.JSONObject

internal enum class DnsMode(val label: Int) {
    Follow(R.string.mobile_dns_auto), Encrypted(R.string.secure_dns), Custom(R.string.custom_dns);

    companion object {
        // The old two-toggle UI allowed both flags. Match the runtime's precedence.
        fun of(custom: Boolean, secure: Boolean) = when {
            custom -> Custom
            secure -> Encrypted
            else -> Follow
        }
    }
}

private data class DnsLimits(
    val servers: Int, val entries: Int, val preset: String, val builtIn: String
) {
    companion object {
        fun read(data: JSONObject): DnsLimits {
            fun lines(key: String) = data.array(key).strings().joinToString("\n")
            return DnsLimits(data.getInt("max_servers"), data.getInt("max_policies"),
                lines("secure_upstreams"), lines("builtin_filter"))
        }
    }
}

/** Keep the draft out of saved instance state. DNS URLs can contain user-specific paths. */
internal data class DnsForm(
    val revision: Long, val custom: Boolean, val primary: String, val fallback: String,
    val policy: String, val fakeIp: Boolean, val filter: String, val options: ResolverOptions? = null,
    val secure: Boolean = false
) {
    val mode get() = DnsMode.of(custom, secure)
    fun withMode(value: DnsMode) = copy(custom = value == DnsMode.Custom, secure = value == DnsMode.Encrypted)
    val complete get() = primary.isNotBlank() && options?.complete(fakeIp, fallback.isNotBlank()) != false
    fun canApply(base: DnsForm) = revision == base.revision &&
        if (custom) complete && this != base else mode != base.mode

    fun arguments(): Array<Pair<String, Any?>> {
        val fields = arrayOf<Pair<String, Any?>>(
            "revision" to revision, "custom" to custom, "secure" to (mode == DnsMode.Encrypted),
            "nameserver" to if (custom) primary else "", "fallback" to if (custom) fallback else ""
        )
        // Hidden fields never override the last saved custom configuration.
        if (!custom) return fields
        val ordinary = fields + arrayOf<Pair<String, Any?>>(
            "policy" to policy, "fake_ip" to fakeIp, "fake_ip_filter" to filter)
        return if (options == null) ordinary else ordinary + ("advanced" to JSONObject(options.fields()))
    }
}

@Composable
internal fun ResolverInput(label: Int, value: String, hint: String, change: (String) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
        Caption(tr(label))
        LiteField(value, hint, maxLines = 4, keyboard = KeyboardType.Uri, update = change)
    }
}

@Composable
internal fun DnsEditor(client: ServiceClient, close: () -> Unit) {
    var limits by remember { mutableStateOf<DnsLimits?>(null) }
    var policies by remember { mutableStateOf(false) }
    var builtIn by remember { mutableStateOf(false) }
    var preview by remember { mutableStateOf<JSONObject?>(null) }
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
        if (data == null || !data.has("revision") || !data.has("max_servers") || !data.has("max_policies")) {
            failed = true
            return@LaunchedEffect
        }
        limits = DnsLimits.read(data)
        base = DnsForm(data.getLong("revision"), data.optBoolean("custom"),
            data.text("nameserver"), data.text("fallback"), data.text("policy"),
            data.optBoolean("fake_ip", true), data.text("fake_ip_filter"),
            data.optJSONObject("advanced")?.let(ResolverOptions::read), data.optBoolean("secure"))
        draft = base
    }
    val context = LocalContext.current
    val state = client.state
    val ready = client.ready && state.networkEditable && !saving
    val spec = limits
    LiteDialog(tr(R.string.match_dns), close, secure = true) {
        val original = base
        val edit = draft
        if (original == null || edit == null || spec == null) {
            if (failed) LiteTool({ attempt++ }, enabled = client.ready) { Text(tr(R.string.mobile_retry)) }
            else Caption(tr(R.string.mobile_loading))
            return@LiteDialog
        }
        SettingSelect(tr(R.string.dns_mode), DnsMode.entries.map { tr(it.label) }, edit.mode.ordinal,
            enabled = !saving) { draft = edit.withMode(DnsMode.entries[it]) }
        if (edit.mode == DnsMode.Follow) Caption(tr(R.string.dns_follow_detail))
        if (edit.mode == DnsMode.Encrypted) {
            Caption(tr(R.string.secure_dns_detail))
            Text(spec.preset)
        }
        fun submit(inspect: Boolean) {
            if (!ready) return
            saving = true
            scope.launch {
                try {
                    if (edit.custom && !client.validDnsFields(context, edit, spec.servers, spec.entries)) return@launch
                    if (edit != draft || !client.ready) return@launch
                    if (inspect) preview = client.request("preview_dns", *edit.arguments())
                    else if (client.request("save_dns", *edit.arguments()) != null) close()
                } finally { saving = false }
            }
        }
        if (edit.custom) {
            ResolverInput(R.string.mobile_main_dns, edit.primary, tr(R.string.mobile_dns_hint)) {
                draft = edit.copy(primary = it)
            }
            ResolverInput(R.string.mobile_alternate_dns, edit.fallback, tr(R.string.dns_optional)) {
                draft = edit.copy(fallback = it)
            }
            SettingAction(tr(R.string.dns_policy), tr(R.string.edit),
                tr(R.string.dns_policy_count, dnsPolicies(edit.policy).size, spec.entries), enabled = !saving) {
                policies = true
            }
            Toggle("Fake-IP", edit.fakeIp, tr(R.string.dns_mapping_hint), enabled = !saving) {
                draft = edit.copy(fakeIp = it)
            }
            if (edit.fakeIp) {
                ResolverInput(R.string.dns_exceptions, edit.filter, tr(R.string.dns_filter_default)) {
                    draft = edit.copy(filter = it)
                }
                SettingAction(tr(R.string.dns_built_in), tr(R.string.dns_inspect), enabled = !saving) {
                    builtIn = true
                }
            }
            edit.options?.let { extra ->
                AdvancedResolvers(extra, edit.fakeIp, edit.fallback.isNotBlank(), !saving) {
                    draft = edit.copy(options = it)
                }
            }
            SettingAction(tr(R.string.dns_preview), tr(R.string.dns_inspect), enabled = ready && edit.complete) {
                submit(true)
            }
        }
        if (state.phase == "running") {
            SettingDivider()
            SettingAction(tr(R.string.dns_cache), tr(R.string.dns_flush), enabled = ready) {
                client.send("flush_dns")
            }
        }
        DialogFooter {
            DialogAction(close, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            DialogAction({ submit(false) }, enabled = ready && edit.canApply(original)) { Text(tr(R.string.save)) }
        }
    }
    if (policies && spec != null) DnsPolicies(client, draft?.policy.orEmpty(), spec.entries,
        close = { policies = false }) { value ->
        draft = draft?.copy(policy = value)
        policies = false
    }
    if (builtIn && spec != null) LiteDialog(tr(R.string.dns_built_in), { builtIn = false }, secure = true) {
        Text(spec.builtIn)
        DialogFooter {
            DialogAction({ builtIn = false }, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            DialogAction({
                draft = draft?.copy(filter = spec.builtIn)
                builtIn = false
            }) {
                Text(tr(if (draft?.filter.isNullOrBlank()) R.string.edit else R.string.restore))
            }
        }
    }
    preview?.let { ResolverPreview(it) { preview = null } }
}
