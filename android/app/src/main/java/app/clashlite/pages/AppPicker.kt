package app.clashlite.pages

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.*
import androidx.compose.ui.draw.clip
import org.json.JSONArray

// VpnService lists are available on all supported releases. Owner lookup is separate.
internal val supportsAppRoutes: Boolean get() = android.os.Build.VERSION.SDK_INT >= 29

internal data class AndroidApp(val id: String, val label: String, val shared: Boolean = false, val missing: Boolean = false)

@Composable
internal fun ApplicationRules(
    client: ServiceClient, bottom: Dp, targets: Map<String, String>, scope: AppScopeState, edit: (String) -> Unit
) {
    val draft = scope.draft
    if (scope.repair) Caption(tr(R.string.mobile_scope_damaged), palette.error)
    if (draft != null) ScopeActions(client, scope, draft)
    else if (!supportsAppRoutes) Caption(tr(R.string.mobile_owner_android10))
    // 编辑 VPN 范围只更换行尾控件。应用目录、分页、搜索和图标继续使用同一个列表。
    AppPicker(client, bottom, draft?.packages ?: targets.keys, draft) { app, icons ->
        if (draft != null) {
            val checked = draft.mode == CaptureMode.All || app.id in draft.packages
            AppRow(app, icons, {
                if (!scope.saving && !client.state.scopeLocked) scope.draft = scope.draft?.toggle(app.id)
            }, checked = checked, enabled = draft.mode != CaptureMode.All && !scope.saving && !client.state.scopeLocked) {
                if (draft.mode == CaptureMode.All) Glyph(R.drawable.ic_tick_02, size = 18.dp, tint = palette.onPrimaryContainer)
                else LiteSwitch(checked)
            }
        } else {
            val target = targets[app.id]
            val bypassed = scope.saved?.captures(app.id) == false
            val canEdit = supportsAppRoutes || target != null
            AppRow(app, icons, { edit(app.id) }, enabled = canEdit) {
                Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    val inactive = target == null || bypassed
                    val label = if (bypassed && target == null) tr(R.string.mobile_scope_bypass) else targetLabel(target)
                    if (!supportsAppRoutes && target == null) {
                        if (bypassed) ValueTag(label, TagTone.Muted)
                        else if (scope.saved != null && !scope.repair) Glyph(R.drawable.ic_tick_02, size = 18.dp, tint = palette.onPrimaryContainer)
                    } else ValueTag(label, when {
                        !supportsAppRoutes || inactive -> TagTone.Muted
                        else -> TagTone.Accent
                    }, R.drawable.ic_arrow_right_01)
                    if (bypassed && target != null) Caption(tr(R.string.mobile_scope_bypass))
                }
            }
        }
    }
}

@Composable
internal fun AppPicker(
    client: ServiceClient, bottom: Dp, selected: Set<String>, draft: AppScope?,
    item: @Composable (AndroidApp, AppIcons) -> Unit
) {
    val editing = draft?.mode
    var search by remember { mutableStateOf("") }
    // 「已设置」和「已选择」指向不同集合，退出勾选时恢复原来的规则筛选。
    var configuredOnly by remember { mutableStateOf(false) }
    var chosenOnly by remember { mutableStateOf(false) }
    val activeOnly = when (editing) {
        null -> configuredOnly
        CaptureMode.All -> false
        else -> chosenOnly
    }
    var system by remember { mutableStateOf(false) }
    var refresh by remember { mutableIntStateOf(0) }
    val icons = rememberAppIcons(refresh)
    var pages by remember(search, system, refresh, activeOnly) { mutableIntStateOf(1) }
    var total by remember { mutableIntStateOf(0) }
    var loaded by remember { mutableStateOf(false) }
    var rows by remember { mutableStateOf<List<AndroidApp>>(emptyList()) }
    var fetched by remember { mutableIntStateOf(-1) }
    val canSearch = client.ready
    val scroll = rememberLazyListState()
    LaunchedEffect(search, system, activeOnly) { scroll.scrollToItem(0) }
    LaunchedEffect(canSearch, search, system, refresh, pages, activeOnly, if (activeOnly) selected else null) {
        if (!canSearch) return@LaunchedEffect
        if (search.isNotBlank()) delay(160)
        val result = mutableListOf<AndroidApp>()
        val assigned = if (activeOnly) selected.sorted().chunked(48) else emptyList()
        var count = 0
        for (i in 0 until if (activeOnly) assigned.size else pages) {
            val batch = client.request("apps", "offset" to if (activeOnly) 0 else result.size,
                "search" to search.trim(), "selected" to if (activeOnly) JSONArray(assigned[i]) else null,
                "refresh" to (i == 0 && fetched != refresh), "system" to system) ?: return@LaunchedEffect
            fetched = refresh
            val entries = batch.array("rows").objects()
            for (entry in entries) result.add(AndroidApp(entry.text("package"), entry.text("label"),
                entry.optBoolean("shared_uid"), entry.optBoolean("missing")))
            if (!activeOnly) {
                count = batch.optInt("count")
                if (entries.isEmpty() || result.size >= count) break
            } else {
                count = result.size + if (i < assigned.lastIndex) 1 else 0
                if (result.size >= pages * 48) break
            }
        }
        rows = result.distinctBy { it.id }
        total = count
        loaded = true
    }
    val filtered = rows

    if (draft?.suggestPlayServices == true && !(search == PLAY_SERVICES && system && !chosenOnly)) {
        LiteTool({
            chosenOnly = false
            system = true
            search = PLAY_SERVICES
        }, tone = Tone.Plain) { Text(tr(R.string.mobile_check_play_services)) }
    }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically) {
        if (editing != CaptureMode.All) Box(Modifier.weight(1f)) {
            val labels = listOf(tr(R.string.all), tr(if (editing == null) R.string.mobile_hide_app else R.string.mobile_only_selected))
            ChoiceMenu("", labels, if (activeOnly) 1 else 0) {
                if (editing == null) configuredOnly = it == 1 else chosenOnly = it == 1
            }
        } else Spacer(Modifier.weight(1f))
        if (!activeOnly) LiteFilter(tr(R.string.mobile_include_system), system) { system = !system }
        IconTool(R.drawable.ic_refresh, tr(R.string.refresh)) { refresh++ }
    }
    Spacer(Modifier.height(4.dp))
    LiteField(search, tr(R.string.mobile_appsearch), search = true, onCanvas = true) { search = it }
    Spacer(Modifier.height(10.dp))
    if (filtered.isEmpty()) {
        EmptyHint(tr(if (loaded) R.string.mobile_none else R.string.mobile_loading),
            Modifier.fillMaxSize().padding(bottom = bottom))
    } else LazyColumn(state = scroll, contentPadding = PaddingValues(bottom = bottom),
        verticalArrangement = Arrangement.spacedBy(8.dp)) {
        items(filtered, key = AndroidApp::id) { app -> item(app, icons) }
        if (total > rows.size) item("load-more") {
            LiteTool({ pages++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
        }
    }
}

@Composable
private fun AppRow(app: AndroidApp, icons: AppIcons, open: () -> Unit,
    checked: Boolean? = null, enabled: Boolean = true, tail: @Composable () -> Unit) {
    val action = if (checked == null) Modifier.clickable(enabled = enabled, role = Role.Button, onClick = open)
        else Modifier.toggleable(checked, enabled = enabled, role = Role.Switch) { open() }
    Panel(Modifier.clip(panelShape).then(action),
        contentPadding = PaddingValues(horizontal = 14.dp, vertical = 12.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            AppIcon(app, icons)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Text(app.label, fontSize = 15.sp, fontWeight = FontWeight.Medium,
                    maxLines = 2, overflow = TextOverflow.Ellipsis)
                if (app.label != app.id) Caption(app.id)
                if (app.missing) Caption(tr(R.string.mobile_missing_app), palette.error)
                if (app.shared) Caption(tr(if (checked == null) R.string.mobile_shared_uid
                    else R.string.mobile_shared_scope), palette.error)
            }
            Box(Modifier.widthIn(max = 118.dp)) { tail() }
        }
    }
}
