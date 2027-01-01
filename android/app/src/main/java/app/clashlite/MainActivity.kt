package app.clashlite

import android.app.Application
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.os.Bundle
import androidx.activity.*
import androidx.activity.compose.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.*
import androidx.compose.ui.*

import androidx.compose.ui.res.*
import androidx.compose.ui.unit.*
import androidx.core.content.edit
import app.clashlite.android.ServiceClient
import app.clashlite.android.StartedEffect
import app.clashlite.android.UpdateEntry
import app.clashlite.android.uiExit
import app.clashlite.android.NodePickerActivity
import app.clashlite.android.TileEntryActivity
import app.clashlite.android.IncomingShare
import app.clashlite.pages.*
import app.clashlite.ui.*
import java.util.Locale

class MainActivity : ComponentActivity() {
    private var windowId = uiExit.open()
    private var vpnActive = false
    private val updateEntry by viewModels<UpdateEntry>()
    private var showNodes by mutableStateOf(false)
    private var tileStart by mutableLongStateOf(0L)
    private var share by mutableStateOf<IncomingShare?>(null)

    private fun receive(intent: Intent) {
        // Ignore all external extras for connection control. Only the
        // non-exported tile destination can create this in-process receipt.
        val nodes = intent.getBooleanExtra(NodePickerActivity.SHOW_NODES, false)
        tileStart = TileEntryActivity.takeRequest(tileStart, intent.action == Intent.ACTION_MAIN && !nodes)
        if (nodes) {
            showNodes = true
            intent.removeExtra(NodePickerActivity.SHOW_NODES)
        }
        if (intent.action == Intent.ACTION_SEND) {
            // Do not open a stream or send anything to the backend until confirmation.
            share = IncomingShare.read(intent)
            intent.replaceExtras(null as Bundle?)
            intent.clipData = null
            intent.action = Intent.ACTION_MAIN
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        windowId = uiExit.open()
        receive(intent)
    }

    override fun onDestroy() {
        super.onDestroy()
        if (Application.getProcessName() == packageName) {
            uiExit.close(windowId, isFinishing, isChangingConfigurations, vpnActive)
        }
    }

    override fun onStop() {
        tileStart = 0L
        updateEntry.stopped(isChangingConfigurations)
        super.onStop()
    }

    // Activity 和弹窗共用语言，避免独立的 Dialog 窗口重新读取系统语言。
    override fun attachBaseContext(base: Context) {
        val language = base.getSharedPreferences("appearance", MODE_PRIVATE).getInt("language", 0)
        val localized = if (language == 0) base else {
            val config = Configuration(base.resources.configuration)
            config.setLocale(if (language == 1) Locale.SIMPLIFIED_CHINESE else Locale.ENGLISH)
            base.createConfigurationContext(config)
        }
        super.attachBaseContext(localized)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        receive(intent)
        enableEdgeToEdge()
        val prefs = getSharedPreferences("appearance", MODE_PRIVATE)
        setContent {
            val scope = rememberCoroutineScope()
            val client = remember { ServiceClient(this, scope) }
            StartedEffect(client) {
                client.bind()
                client::close
            }
            // 先注册根回退，搜索、抽屉和二级页面自己的返回逻辑优先。
            val connected by remember { derivedStateOf { client.state.connected } }
            BackHandler(enabled = connected) { finishAndRemoveTask() }
            var theme by remember { mutableIntStateOf(prefs.getInt("theme", 0)) }
            var accent by remember { mutableIntStateOf(prefs.getInt("accent",0)) }
            var glass by remember { mutableStateOf(prefs.getBoolean("liquidGlass", false)) }
            val language = remember { prefs.getInt("language", 0) }
            val navigation = rememberWorkspaceState()
            val dark = if (theme == 0) isSystemInDarkTheme() else theme == 2
            SideEffect {
                vpnActive = connected
                val bars = if (dark) SystemBarStyle.dark(0) else SystemBarStyle.light(0, 0)
                enableEdgeToEdge(bars, bars)
            }
            LiteTheme(dark, accent, components = if (glass) GlassComponentStyle else null) {
                CompositionLocalProvider(LocalNotice provides client.notices, LocalProgress provides client.progress) {
                    NoticeTimeout(client.notices)
                    NoticeOverlay(inHeader = true)
                    AppUpdateDialog(client, updateEntry)
                    Workspace(client, navigation, share, { share = null }, showNodes, { showNodes = false },
                        tileStart, { tileStart = 0L }) {
                        SectionPanel(R.drawable.ic_layers, stringResource(R.string.appearance)) {
                            val system = stringResource(R.string.system)
                            SettingSelect(stringResource(R.string.pref_component_style),
                                listOf(stringResource(R.string.pref_style_default), stringResource(R.string.pref_style_glass)),
                                if (glass) 1 else 0,
                                marks = glassChoiceMarks(listOf(R.drawable.ic_grid, R.drawable.ic_layers))) { index ->
                                glass = index == 1
                                prefs.edit { putBoolean("liquidGlass", glass) }
                                client.success(getString(R.string.mobile_saved))
                            }
                            SettingDivider()
                            ThemeChoices(theme,accent, { choice ->
                                theme = choice
                                prefs.edit { putInt("theme", choice) }
                            }) { color ->
                                client.success(getString(R.string.mobile_saved))
                                accent = color
                                prefs.edit { putInt("accent", color) }
                            }
                            SettingDivider()
                            SettingSelect(stringResource(R.string.lang), listOf(system, "简体中文", "English"), language) {
                                if (language != it) {
                                    prefs.edit { putInt("language", it) }
                                    recreate()
                                }
                            }
                            SettingDivider()
                            Toggle(stringResource(R.string.mobile_auto_ip), client.autoIp,
                                stringResource(R.string.mobile_auto_ip_note), onChange = client::changeAutoIp)
                        }
                    }
                }
            }
        }
    }
}
