package app.clashlite.pages

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import app.clashlite.home.Home
import app.clashlite.home.minimalGlow

internal enum class Tool(val title: Int, val icon: Int, val page: String) {
    Links(R.string.connections, R.drawable.ic_link_01, "Links"),
    Test(R.string.mobile_test, R.drawable.ic_activity, "Test"),
    Logs(R.string.logs, R.drawable.ic_code, "Logs"),
    Settings(R.string.settings, R.drawable.ic_settings_02, "Settings")
}

@Composable
internal fun Workspace(client: ServiceClient, minimal: Boolean, share: IncomingShare?, clearShare: () -> Unit,
                       showNodes: Boolean, clearNodes: () -> Unit, appearance: @Composable () -> Unit) {
    var page by rememberSaveable { mutableStateOf(Page.Home) }
    var tool by rememberSaveable { mutableStateOf<Tool?>(null) }
    val saved = rememberSaveableStateHolder()
    val toggle = rememberVpnToggle(client)
    val go: (Page) -> Unit = {
        tool = null
        page = it
        if (page != Page.Profiles) clearShare()
    }
    val state = client.state
    var loaded by remember { mutableStateOf(false) }
    LaunchedEffect(client.ready) { if (client.ready) loaded = true }
    val minimalHome = page == Page.Home && minimal
    BackHandler(page != Page.Home) {
        if (tool != null) tool = null else go(Page.Home)
    }
    LaunchedEffect(share) { if (share != null) go(Page.Profiles) }
    LaunchedEffect(showNodes) {
        if (showNodes) {
            go(Page.Nodes)
            clearNodes()
        }
    }
    val rustPage = when (page) {
        Page.Home -> "Home"
        Page.Nodes -> "Proxy"
        Page.Profiles -> "Files"
        Page.Rules -> "Rules"
        Page.More -> tool?.page ?: "Settings"
    }
    LaunchedEffect(client.ready, client.generation, rustPage, state.phase, state.id) {
        if (client.ready) client.request("open", "page" to rustPage)
    }
    Box(Modifier.fillMaxSize().background(palette.background)
        .then(if (minimalHome) Modifier.minimalGlow(state.connected) else Modifier)
        .safeDrawingPadding()) {
        DockFrame(page, go) { bottom ->
            Column(Modifier.widthIn(max = 780.dp).fillMaxSize().padding(horizontal = 16.dp)) {
                if (client.failure || !loaded) {
                    if (!minimalHome) PageHeader(page)
                    EmptyHint(tr(if (client.failure) R.string.mobile_service_failed else R.string.mobile_service_start),
                        Modifier.weight(1f).padding(bottom = bottom)) {
                        if (client.failure) LiteAction(client::retry) { Text(tr(R.string.mobile_retry)) }
                        else CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
                    }
                } else saved.SaveableStateProvider(page.name) {
                    when (page) {
                        Page.Home -> {
                            if (!minimalHome) PageHeader(page)
                            Home(client, bottom, minimal, go, toggle)
                        }
                        Page.Nodes -> Nodes(client, bottom, go)
                        Page.Profiles -> Profiles(client, bottom, share, clearShare)
                        Page.Rules -> Rules(client, bottom, go)
                        Page.More -> Tools(client, bottom, tool, { tool = it }, appearance)
                    }
                }
            }
        }
    }
}

@Composable
private fun Tools(client: ServiceClient, bottom: Dp, tool: Tool?, open: (Tool?) -> Unit,
                  appearance: @Composable () -> Unit) {
    if (tool == null) {
        PageHeader(Page.More)
        Feed(bottom) {
            item("tools") {
                Panel(contentPadding = PaddingValues(horizontal = 16.dp, vertical = 6.dp)) {
                    Tool.entries.forEachIndexed { index, item ->
                        if (index > 0) SettingDivider()
                        SettingRow(tr(item.title), icon = item.icon, open = { open(item) }) {
                            Glyph(R.drawable.ic_arrow_right_01, size = 17.dp, tint = palette.onSurfaceVariant)
                        }
                    }
                }
            }
        }
    } else if (tool == Tool.Settings) {
        Settings(client, bottom, { open(null) }, appearance)
    } else {
        ToolHeader(tr(tool.title), { open(null) })
        Diagnostics(client, bottom, tool)
    }
}

@Composable
internal fun ToolHeader(title: String, back: () -> Unit, actions: @Composable RowScope.() -> Unit = {}) {
    Row(Modifier.fillMaxWidth().heightIn(min = 60.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.rotate(180f)) {
            IconTool(R.drawable.ic_arrow_right_01, tr(R.string.mobile_back), onClick = back)
        }
        Spacer(Modifier.width(8.dp))
        Text(title, Modifier.weight(1f), fontSize = 22.sp, fontWeight = FontWeight.Bold)
        actions()
    }
}

@Composable
internal fun NoProfile(bottom: Dp, go: (Page) -> Unit) {
    EmptyHint(tr(R.string.mobile_no_profile), Modifier.fillMaxSize().padding(bottom = bottom)) {
        LiteAction({ go(Page.Profiles) }, icon = R.drawable.ic_plus_sign) { Text(tr(R.string.import_title)) }
    }
}
