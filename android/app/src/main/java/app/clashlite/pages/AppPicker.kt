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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import kotlinx.coroutines.*
import org.json.JSONObject
import androidx.compose.ui.draw.clip
import org.json.JSONArray

internal data class AndroidApp(val id: String, val label: String, val shared: Boolean = false, val missing: Boolean = false)

@Composable
internal fun AppPicker(
    client: ServiceClient, bottom: Dp, selected: Set<String>, routing: Boolean,
    item: @Composable (AndroidApp) -> Unit
) {
    var search by remember { mutableStateOf("") }
    var activeOnly by remember { mutableStateOf(false) }
    var system by remember { mutableStateOf(false) }
    var refresh by remember { mutableIntStateOf(0) }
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

    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f)) {
            val labels = listOf(tr(R.string.all), tr(if (routing) R.string.mobile_hide_app else R.string.mobile_only_selected))
            ChoiceMenu("", labels, if (activeOnly) 1 else 0) { activeOnly = it == 1 }
        }
        if (!activeOnly) LiteFilter(tr(R.string.mobile_include_system), system) { system = !system }
        IconTool(R.drawable.ic_refresh, tr(R.string.refresh)) { refresh++ }
    }
    LiteField(search, tr(R.string.mobile_appsearch), search = true, onCanvas = true) { search = it }
    Spacer(Modifier.height(10.dp))
    if (filtered.isEmpty()) {
        EmptyHint(tr(if (loaded) R.string.mobile_none else R.string.mobile_loading),
            Modifier.fillMaxSize().padding(bottom = bottom))
    } else LazyColumn(state = scroll, contentPadding = PaddingValues(bottom = bottom),
        verticalArrangement = Arrangement.spacedBy(8.dp)) {
        items(filtered, key = AndroidApp::id) { app -> item(app) }
        if (total > rows.size) item("load-more") {
            LiteTool({ pages++ }, Modifier.fillMaxWidth()) { Text(tr(R.string.mobile_load_more)) }
        }
    }
}

@Composable
internal fun AppRow(app: AndroidApp, selected: Boolean, open: () -> Unit, enabled: Boolean = true, tail: @Composable () -> Unit) {
    Panel(Modifier.clip(panelShape).clickable(enabled = enabled, onClick = open), highlighted = selected,
        contentPadding = PaddingValues(horizontal = 14.dp, vertical = 12.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Text(app.label, fontSize = 15.sp, fontWeight = FontWeight.Medium,
                    maxLines = 2, overflow = TextOverflow.Ellipsis)
                if (app.label != app.id) Caption(app.id)
                if (app.missing) Caption(tr(R.string.mobile_missing_app), palette.error)
                if (app.shared) Caption(tr(R.string.mobile_shared_uid), palette.error)
            }
            Box(Modifier.widthIn(max = 118.dp)) { tail() }
        }
    }
}

@Composable
internal fun ScopeEditor(client: ServiceClient, bottom: Dp, back: () -> Unit) {
    val context = LocalContext.current
    var mode by remember { mutableIntStateOf(0) }
    var mtu by remember { mutableIntStateOf(1500) }
    var chosen by remember { mutableStateOf<Set<String>>(emptySet()) }
    var loaded by remember { mutableStateOf(false) }
    var sending by remember { mutableStateOf(false) }
    val locked = client.state.connected || client.state.authorizing
    BackHandler { back() }
    LaunchedEffect(client.ready) {
        if (!client.ready || loaded) return@LaunchedEffect
        val data = client.request("vpn") ?: return@LaunchedEffect
        mode = if (!data.getBoolean("enabled")) 0 else if (data.getBoolean("include")) 1 else 2
        chosen = data.array("packages").strings().toSet()
        mtu = data.getInt("mtu")
        loaded = true
    }
    if (!loaded) {
        EmptyHint(tr(R.string.mobile_loading), Modifier.fillMaxSize())
        return
    }
    val empty = mode == 1 && chosen.isEmpty()
    val scope = rememberCoroutineScope()
    Panel(contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp)) {
        val options = listOf(tr(R.string.mobile_vpn_all), tr(R.string.mobile_vpn_include), tr(R.string.mobile_vpn_exclude))
        if (locked || sending) {
            SettingRow(tr(R.string.mobile_vpn_scope)) { Caption(options[mode]) }
        } else ChoiceMenu(tr(R.string.mobile_vpn_scope), options, mode) { mode = it }
        SettingDivider()
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) {
                Caption(when {
                    locked -> tr(R.string.mobile_scope_hint)
                    empty -> tr(R.string.mobile_empty_allowlist)
                    mode == 0 -> options.first()
                    else -> tr(R.string.mobile_selection, chosen.size)
                }, if (empty) palette.error else palette.onSurfaceVariant)
            }
            LiteTool(back, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            LiteAction({
                sending = true
                scope.launch {
                    val result = client.request("save_vpn", "enabled" to (mode != 0), "include" to (mode == 1),
                        "packages" to JSONArray(chosen.sorted()), "mtu" to mtu)
                    sending = false
                    if (result != null) {
                        client.success(context.getString(R.string.mobile_saved))
                        back()
                    }
                }
            }, enabled = !empty && !locked && !sending) { Text(tr(R.string.save)) }
        }
    }
    if (mode != 0) AppPicker(client, bottom, chosen, false) { app ->
        val active = app.id in chosen
        AppRow(app, active, { chosen = if (active) chosen - app.id else chosen + app.id }, !locked && !sending) {
            LiteSwitch(active)
        }
    }
}
