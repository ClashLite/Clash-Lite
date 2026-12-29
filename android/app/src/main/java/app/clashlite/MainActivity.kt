package app.clashlite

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
import app.clashlite.android.ServiceClient
import app.clashlite.android.NodePickerActivity
import app.clashlite.android.IncomingShare
import app.clashlite.pages.*
import app.clashlite.ui.*
import java.util.Locale

class MainActivity : ComponentActivity() {
    private var foreground by mutableStateOf(false)

    private var showNodes by mutableStateOf(false)
    private var share by mutableStateOf<IncomingShare?>(null)

    private fun receive(intent: Intent) {
        if (intent.getBooleanExtra(NodePickerActivity.SHOW_NODES, false)) {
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
        receive(intent)
    }

    override fun onStart() {
        super.onStart()
        foreground = true
    }

    override fun onStop() {
        foreground = false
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
            DisposableEffect(foreground) {
                if (foreground) client.bind()
                onDispose { client.close() }
            }
            var theme by remember { mutableIntStateOf(prefs.getInt("theme", 0)) }
            var accent by remember { mutableIntStateOf(prefs.getInt("accent",0)) }
            var minimal by remember { mutableStateOf(prefs.getBoolean("minimalHome", false)) }
            val language = remember { prefs.getInt("language", 0) }
            val dark = if (theme == 0) isSystemInDarkTheme() else theme == 2
            SideEffect {
                val bars = if (dark) SystemBarStyle.dark(0) else SystemBarStyle.light(0, 0)
                enableEdgeToEdge(bars, bars)
            }
            LiteTheme(dark,accent) {
                CompositionLocalProvider(LocalNotice provides client.notices) {
                    NoticeTimeout(client.notices)
                    NoticeOverlay()
                    Workspace(client, minimal, share, { share = null }, showNodes, { showNodes = false }) {
                        Panel {
                            val system = stringResource(R.string.system)
                            SectionTitle(R.drawable.ic_layers, stringResource(R.string.appearance))
                            ThemeChoices(theme,accent, { choice ->
                                theme = choice
                                prefs.edit().putInt("theme",choice).apply()
                            }) { color ->
                                client.success(getString(R.string.mobile_saved))
                                accent = color
                                prefs.edit().putInt("accent",color).apply()
                            }
                            SettingDivider()
                            Toggle(stringResource(R.string.minimal_home), minimal) {
                                minimal = it
                                prefs.edit().putBoolean("minimalHome", it).apply()
                            }
                            SettingDivider()
                            SettingSelect(stringResource(R.string.lang), listOf(system, "简体中文", "English"), language) {
                                if (language != it) {
                                    prefs.edit().putInt("language", it).apply()
                                    recreate()
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
