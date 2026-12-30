package app.clashlite.pages

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.platform.LocalContext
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

@Composable
internal fun ApplicationRules(
    client: ServiceClient, bottom: Dp, scope: AppScopeState,
    overrides: Overrides? = null, choices: Targets? = null
) {
    val draft = scope.draft
    val context = LocalContext.current
    val targets = overrides?.rows.orEmpty()
    // 保存状态放在列表上层，滚出可见区域不会取消已提交的修改。
    var opened by remember(client.generation, client.state.id, draft?.mode) {
        mutableStateOf<AppSelection?>(null)
    }
    val choice = opened
    val save = choice?.let {
        key(it) { rememberRouteSave(client, it.version) { opened = null } }
    }
    if (save != null && !save.pending && !save.current) ExpiredEditor(client, { opened = null })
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
            val captured = effectiveCapture(app, scope.saved, icons)
            val bypassed = captured == false
            val unavailable = !supportsAppRoutes || app.missing || app.shared
            val enabled = (!unavailable || target != null) && !client.state.busy &&
                save?.pending != true && client.ready && !scope.saving
            val show = {
                if (overrides == null || choices == null) client.say(context.getString(R.string.mobile_scope_profile))
                else opened = AppSelection(app.id, target, overrides.version)
            }
            val expanded = choice?.name == app.id && save?.current == true && !save.pending
            AppRow(app, icons, show, enabled = enabled) {
                Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    val label = if (bypassed && target == null) tr(R.string.mobile_scope_bypass) else targetLabel(target)
                    if (unavailable && target == null) {
                        when {
                            scope.repair || captured == null || app.missing -> ValueTag(targetLabel(null), TagTone.Muted)
                            bypassed -> ValueTag(label, TagTone.Muted)
                            else -> ValueTag(tr(R.string.mobile_scope_captured), TagTone.Accent)
                        }
                    } else Box {
                        SelectTrigger(label, expanded, enabled = enabled, maxLines = 1, onClick = show)
                        if (expanded && choices != null) {
                            AppTargetMenu(client, choice, choices, { opened = null }) { next ->
                                save.submit("route", "id" to client.state.id, "app" to true,
                                    "value" to choice.name, "target" to next)
                            }
                        }
                    }
                    if (bypassed && target != null) Caption(tr(R.string.mobile_scope_bypass))
                }
            }
        }
    }
}

// 仅为屏幕内的共享 UID 应用按需核实同组包名。刷新应用目录后随图标缓存一同失效。
@Composable
private fun effectiveCapture(app: AndroidApp, saved: AppScope?, icons: AppIcons): Boolean? {
    if (saved == null || app.missing) return null
    if (!app.shared || saved.mode == CaptureMode.All || app.id in saved.packages) return saved.captures(app.id)
    val packages = LocalContext.current.packageManager
    return key(app.id, icons) {
        val peers by produceState<List<String>?>(null) {
            value = withContext(Dispatchers.IO) {
                try {
                    val uid = packages.getPackageUid(app.id, 0)
                    packages.getPackagesForUid(uid)?.toList()?.takeIf { app.id in it }
                } catch (_: android.content.pm.PackageManager.NameNotFoundException) {
                    null
                } catch (_: RuntimeException) {
                    null
                }
            }
        }
        peers?.let(saved::capturesAny)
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
    val selection = if (activeOnly) selected else null
    val pager = remember(client.ready, client.generation, search, system, refresh, editing, selection) {
        AppPager(selection)
    }
    var pages by remember(pager) { mutableIntStateOf(1) }
    var listing by remember(pager) { mutableStateOf<AppList?>(null) }
    var loading by remember(pager) { mutableStateOf(false) }
    var failed by remember(pager) { mutableStateOf(false) }
    var retry by remember(pager) { mutableIntStateOf(0) }
    var fetched by remember(client.generation) { mutableIntStateOf(-1) }
    val scroll = rememberLazyListState()
    LaunchedEffect(search, system, activeOnly, refresh) { scroll.scrollToItem(0) }
    LaunchedEffect(pager, pages, retry) {
        if (!client.ready) return@LaunchedEffect
        loading = true
        failed = false
        if (pages == 1 && search.isNotBlank()) delay(160)
        val result = pager.read(pages) { offset, names ->
            val batch = client.request("apps", "offset" to offset, "search" to search.trim(),
                "selected" to names?.let { JSONArray(it) }, "refresh" to (fetched != refresh),
                "system" to system) ?: return@read null
            fetched = refresh
            val rows = batch.array("rows").objects().map { entry ->
                AndroidApp(entry.text("package"), entry.text("label"),
                    entry.optBoolean("shared_uid"), entry.optBoolean("missing"))
            }
            AppBatch(rows, batch.getInt("count"), batch.getLong("revision"))
        }
        failed = result == null
        if (result != null) listing = result
        loading = false
    }
    val filtered = listing?.rows.orEmpty()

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
            ChoiceMenu("", labels, if (activeOnly) 1 else 0, onCanvas = true) {
                if (editing == null) configuredOnly = it == 1 else chosenOnly = it == 1
            }
        } else Spacer(Modifier.weight(1f))
        if (!activeOnly) LiteFilter(tr(R.string.mobile_include_system), system, onCanvas = true) { system = !system }
        IconTool(R.drawable.ic_refresh, tr(R.string.refresh)) { refresh++ }
    }
    Spacer(Modifier.height(4.dp))
    LiteField(search, tr(R.string.mobile_appsearch), search = true, onCanvas = true) { search = it }
    Spacer(Modifier.height(10.dp))
    if (failed && filtered.isEmpty()) {
        LiteTool({ retry++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_retry)) }
    } else if (filtered.isEmpty()) {
        EmptyHint(tr(if (listing != null) R.string.mobile_none else R.string.mobile_loading),
            Modifier.fillMaxSize().padding(bottom = bottom))
    } else LazyColumn(state = scroll, contentPadding = PaddingValues(bottom = bottom),
        verticalArrangement = Arrangement.spacedBy(8.dp)) {
        items(filtered, key = AndroidApp::id) { app -> item(app, icons) }
        if (listing?.more == true) item("load-more") {
            LiteTool({ if (failed) retry++ else pages++ }, Modifier.fillMaxWidth(), enabled = !loading) {
                Text(tr(if (failed) R.string.mobile_retry else R.string.mobile_load_more))
            }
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
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (app.label != app.id) Caption(app.id)
                if (app.missing) Caption(tr(R.string.mobile_missing_app), palette.error)
                if (app.shared) Caption(tr(if (checked == null) R.string.mobile_shared_uid
                    else R.string.mobile_shared_scope), palette.error)
            }
            Box(Modifier.widthIn(max = 118.dp)) { tail() }
        }
    }
}
