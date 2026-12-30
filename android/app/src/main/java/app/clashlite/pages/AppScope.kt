package app.clashlite.pages

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

internal const val PLAY_SERVICES = "com.google.android.gms"

internal enum class CaptureMode(val title: Int) {
    All(R.string.mobile_vpn_all),
    Include(R.string.mobile_vpn_include),
    Exclude(R.string.mobile_vpn_exclude);

    companion object {
        fun from(enabled: Boolean, include: Boolean) = when {
            !enabled -> All
            include -> Include
            else -> Exclude
        }
    }
}

// VPN 范围是设备级配置，和当前订阅的代理目标独立。切换模式时保留已选集合。
internal data class AppScope(val mode: CaptureMode, val packages: Set<String>) {
    fun captures(id: String) = capturesAny(listOf(id))

    // Builder 按 UID 接管。任一同 UID 的包名在名单中，整组都随之纳入或排除。
    fun capturesAny(names: List<String>) = when (mode) {
        CaptureMode.All -> true
        CaptureMode.Include -> names.any(packages::contains)
        CaptureMode.Exclude -> names.none(packages::contains)
    }

    val valid get() = packages.size <= 1024 && (mode != CaptureMode.Include || packages.isNotEmpty())

    // Only suggest a search. A user may intentionally route the two separately.
    val suggestPlayServices get() = captures("com.android.vending") && !captures(PLAY_SERVICES)

    fun toggle(id: String) = if (mode == CaptureMode.All) this
        else copy(packages = if (id in packages) packages - id else packages + id)
}

internal class AppScopeState {
    var saved by mutableStateOf<AppScope?>(null)
    var draft by mutableStateOf<AppScope?>(null)
    var saving by mutableStateOf(false)
    var reload by mutableIntStateOf(0)
    var failed by mutableStateOf(false)
    var repair by mutableStateOf(false)
    var revision by mutableStateOf("")
    val current get() = draft ?: saved

    fun edit(mode: CaptureMode) {
        if (saving) return
        val next = current?.copy(mode = mode) ?: return
        draft = next.takeUnless { it.mode == CaptureMode.All && it == saved }
    }
}

internal val Overview.scopeLocked get() = connected || authorizing || phase == "starting"

@Composable
internal fun rememberAppScope(client: ServiceClient): AppScopeState {
    val model = remember(client.generation) { AppScopeState() }
    val context = LocalContext.current
    LaunchedEffect(client.ready, model, model.reload) {
        if (!client.ready) return@LaunchedEffect
        model.failed = false
        val data = client.readScope()
        if (data == null) {
            model.failed = true
            return@LaunchedEffect
        }
        if (model.revision != data.revision) model.draft = null
        model.repair = data.repair
        model.revision = data.revision
        model.saved = data.scope
    }
    LaunchedEffect(client.state.scopeLocked, model.saving) {
        if (client.state.scopeLocked && !model.saving && model.draft != null) {
            model.draft = null
            client.say(context.getString(R.string.mobile_scope_hint))
        }
    }
    BackHandler(model.draft != null) { if (!model.saving) model.draft = null }
    return model
}

// 复用规则页标题右侧空间，切换后直接在当前应用列表勾选，搜索和滚动位置保留。
@Composable
internal fun ScopeSelector(client: ServiceClient, model: AppScopeState) {
    val context = LocalContext.current
    val selection = model.current
    val purpose = tr(R.string.mobile_scope_edit)
    var expanded by remember(client.state.scopeLocked, model) { mutableStateOf(false) }
    val label = tr(selection?.mode?.title ?: if (model.failed) R.string.mobile_retry else R.string.mobile_loading)
    Box(Modifier.widthIn(max = 184.dp)) {
        SelectTrigger(label, expanded, onCanvas = true, enabled = !model.saving && (selection != null || model.failed),
            modifier = Modifier.semantics { contentDescription = "$purpose · $label" },
            mark = ChoiceMark.Icon(R.drawable.ic_shield, monochrome = true)) {
            when {
                model.failed -> model.reload++
                client.state.scopeLocked -> client.say(context.getString(R.string.mobile_scope_hint))
                else -> expanded = true
            }
        }
        LitePopupMenu(expanded, { expanded = false }) {
            Box(Modifier.padding(horizontal = 16.dp, vertical = 6.dp)) { Caption(tr(R.string.mobile_vpn_scope)) }
            CaptureMode.entries.forEach { option ->
                LiteMenuOption(tr(option.title), option == selection?.mode,
                    editSelected = purpose.takeUnless { option == CaptureMode.All }) {
                    expanded = false
                    if (!client.state.scopeLocked) model.edit(option)
                    else client.say(context.getString(R.string.mobile_scope_hint))
                }
            }
        }
    }
}

@Composable
internal fun ScopeActions(client: ServiceClient, model: AppScopeState, draft: AppScope) {
    val scope = rememberCoroutineScope()
    val saved = tr(R.string.mobile_scope_applied)
    val context = LocalContext.current
    Row(Modifier.fillMaxWidth().heightIn(min = 44.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(Modifier.weight(1f)) {
            if (draft.packages.size > 1024) Caption(tr(R.string.mobile_scope_limit), palette.error)
            else if (!draft.valid) Caption(tr(R.string.mobile_empty_allowlist), palette.error)
            else StatusTag(if (draft.mode == CaptureMode.All) tr(R.string.mobile_vpn_all)
                else quantityText(R.plurals.mobile_selection, draft.packages.size))
        }
        DialogButtons {
            DialogAction({ model.draft = null }, enabled = !model.saving, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            DialogAction({
                if (client.state.scopeLocked) {
                    client.say(context.getString(R.string.mobile_scope_hint))
                } else if (!model.saving) {
                    model.saving = true
                    scope.launch {
                        try {
                            val revision = client.writeScope(draft, model.revision, model.repair)
                            if (revision != null) {
                                model.repair = false
                                model.revision = revision
                                model.saved = draft
                                model.draft = null
                                client.success(saved)
                            } else {
                                // Re-read the committed scope. Never show a partial write as persisted.
                                model.reload++
                            }
                        } finally { model.saving = false }
                    }
                }
            }, enabled = draft.valid && draft != model.saved && client.ready && !client.state.scopeLocked &&
                !model.saving) { Text(tr(R.string.save)) }
        }
    }
}

private data class SavedScope(val scope: AppScope, val revision: String, val repair: Boolean)

// Keep individual Binder calls small even at the 1024-package boundary.
// No update is visible to the VPN service until the final page is accepted.
private suspend fun ServiceClient.readScope(): SavedScope? {
    val first = request("vpn", "offset" to 0) ?: return null
    val revision = first.text("revision")
    val count = first.optInt("count", -1)
    if (revision.isBlank() || count !in 0..1024) return null
    val packages = linkedSetOf<String>()
    var page = first
    while (true) {
        if (page.text("revision") != revision || page.optInt("count", -1) != count) return null
        val rows = page.array("packages").strings()
        if (rows.any { it.isEmpty() || !packages.add(it) }) return null
        if (packages.size == count) break
        if (rows.isEmpty() || packages.size > count) return null
        page = request("vpn", "offset" to packages.size) ?: return null
    }
    val mode = CaptureMode.from(first.optBoolean("enabled"), first.optBoolean("include"))
    return SavedScope(AppScope(mode, packages), revision, first.optBoolean("invalid"))
}

private suspend fun ServiceClient.writeScope(draft: AppScope, revision: String, repairing: Boolean): String? {
    if (!draft.valid || revision.isBlank()) return null
    val names = draft.packages.sorted()
    var offset = 0
    var token: Long? = null
    do {
        if (state.scopeLocked) return null
        val end = minOf(names.size, offset + 48)
        val chunk = JSONObject().put("enabled", draft.mode != CaptureMode.All)
            .put("include", draft.mode == CaptureMode.Include)
            .put("revision", revision).put("repairing", repairing)
            .put("offset", offset).put("token", token ?: JSONObject.NULL)
            .put("total", names.size).put("packages", JSONArray(names.subList(offset, end)))
        val reply = request("save_vpn", "chunk" to chunk) ?: return null
        if (reply.optBoolean("accepted")) {
            return reply.text("revision").takeIf {
                it.isNotBlank() && end == names.size && reply.optInt("count", -1) == names.size
            }
        }
        if (reply.optInt("offset", -1) != end || end == names.size) return null
        token = reply.optLong("token").takeIf { it > 0 } ?: return null
        offset = end
    } while (offset < names.size)
    return null
}
