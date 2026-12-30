package app.clashlite.pages

import android.Manifest
import android.app.StatusBarManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.graphics.drawable.Icon
import android.os.Build
import androidx.activity.ComponentActivity
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import app.clashlite.R
import app.clashlite.android.AndroidBridge
import app.clashlite.android.ClashLiteTileService
import app.clashlite.android.ServiceClient
import app.clashlite.ui.*
import org.json.JSONObject

// 更多只展开浮层，不是可恢复的页面。沿用页面名，避免重新排列导航后跳到错误位置。
internal val startupPages = Page.entries.filterNot { it == Page.More }
internal fun startupPage(name: String?) = startupPages.firstOrNull { it.name == name } ?: Page.Home
internal fun Context.readStartupPage(): Page = startupPage(
    getSharedPreferences("appearance", Context.MODE_PRIVATE).getString("startupPage", null)
)

@Composable
internal fun StartupControls(client: ServiceClient, policy: MutableState<JSONObject?>) {
    val context = LocalContext.current
    val saved = tr(R.string.mobile_saved)
    var page by remember { mutableStateOf(context.readStartupPage()) }
    SectionPanel(R.drawable.ic_clock, tr(R.string.mobile_startup)) {
        SettingSelect(tr(R.string.mobile_start_page), startupPages.map { tr(it.title) }, startupPages.indexOf(page)) {
            page = startupPages[it]
            context.getSharedPreferences("appearance", Context.MODE_PRIVATE).edit {
                putString("startupPage", page.name)
            }
            client.success(saved)
        }
        SettingDivider()
        BootReminder(client, policy)
        SettingDivider()
        BatteryControl(client)
    }
}

@Composable
private fun BootReminder(client: ServiceClient, policy: MutableState<JSONObject?>) {
    val context = LocalContext.current
    val saved = tr(R.string.mobile_saved)
    val blocked = tr(R.string.mobile_boot_blocked)
    fun update(enabled: Boolean) {
        client.send("boot_reminder", "enabled" to enabled) {
            policy.value = policy.value?.let { JSONObject(it.toString()).put("boot", enabled) }
            client.success(saved)
        }
    }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        if (it) update(true) else client.problem(blocked)
    }
    val enabled = policy.value?.optBoolean("boot") == true
    Toggle(tr(R.string.mobile_boot_reminder), enabled,
        tr(R.string.mobile_boot_detail), enabled = policy.value != null && client.ready) { enable ->
        if (enable && Build.VERSION.SDK_INT >= 33 &&
            context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) permission.launch(Manifest.permission.POST_NOTIFICATIONS) else update(enable)
    }
    if (!enabled) return
    // 部分系统会在广播到达应用之前拦截开机启动。只提供本机可用的系统入口。
    val management = remember(context) {
        val intent = Intent("miui.intent.action.OP_AUTO_START").setPackage("com.miui.securitycenter")
        val target = intent.resolveActivityInfo(context.packageManager, PackageManager.MATCH_SYSTEM_ONLY)
        intent.takeIf { target != null && target.exported &&
            target.applicationInfo.flags and ApplicationInfo.FLAG_SYSTEM != 0 }
    } ?: return
    SettingDivider()
    SettingAction(tr(R.string.mobile_allow_boot), tr(R.string.upgrade_settings),
        tr(R.string.mobile_allow_boot_detail)) {
        runCatching { context.startActivity(management) }.onFailure {
            client.problem(context.getString(R.string.mobile_external_failed))
        }
    }
}

@Composable
private fun BatteryControl(client: ServiceClient) {
    val context = LocalContext.current
    val activity = LocalActivity.current as ComponentActivity
    fun unrestricted() = AndroidBridge.isIgnoringBatteryOptimizations(context)
    var exempt by remember { mutableStateOf(unrestricted()) }
    DisposableEffect(activity) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) exempt = unrestricted()
        }
        activity.lifecycle.addObserver(observer)
        onDispose { activity.lifecycle.removeObserver(observer) }
    }
    SettingRow(tr(R.string.mobile_battery), open = {
        if (!AndroidBridge.openBatterySettings(context)) {
            client.problem(context.getString(R.string.mobile_external_failed))
        }
    }) {
        ValueTag(tr(if (exempt) R.string.mobile_unrestricted else R.string.mobile_optimized),
            if (exempt) TagTone.Positive else TagTone.Muted, R.drawable.ic_arrow_up_right)
    }
}

@Composable
internal fun TileControl(client: ServiceClient) {
    val context = LocalContext.current
    val title = tr(R.string.mobile_tile)
    var guide by remember { mutableStateOf(false) }
    var pending by remember { mutableStateOf(false) }
    val label = remember(context) { context.applicationInfo.loadLabel(context.packageManager).toString() }
    var available by remember(context) { mutableStateOf(ClashLiteTileService.isAvailable(context)) }
    var removing by remember { mutableStateOf(false) }

    fun setAvailable(next: Boolean): Boolean {
        if (runCatching { ClashLiteTileService.setAvailable(context, next) }.getOrDefault(false)) {
            available = next
            return true
        }
        client.problem(context.getString(R.string.mobile_tile_error))
        return false
    }

    fun addTile() {
        val restoring = !available
        if (pending || !setAvailable(true)) return
        if (Build.VERSION.SDK_INT < 33) {
            guide = true
        } else {
            pending = true
            runCatching {
                val bar = requireNotNull(context.getSystemService(StatusBarManager::class.java))
                bar.requestAddTileService(ComponentName(context, ClashLiteTileService::class.java), label,
                    Icon.createWithResource(context, R.drawable.ic_qs_tile), context.mainExecutor) { result ->
                    pending = false
                    when (result) {
                        StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ADDED ->
                            client.success(context.getString(R.string.mobile_tile_added))
                        StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ALREADY_ADDED ->
                            client.say(context.getString(R.string.mobile_tile_present))
                        StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_NOT_ADDED -> {
                            if (!restoring || setAvailable(false)) {
                                client.say(context.getString(R.string.mobile_tile_cancel))
                            }
                        }
                        else -> guide = true
                    }
                }
            }.onFailure { pending = false; guide = true }
        }
    }
    SettingRow(title) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            LiteTool(::addTile, enabled = !pending, tone = Tone.Accent) { Text(tr(R.string.add)) }
            if (available) IconTool(R.drawable.ic_delete_02, tr(R.string.mobile_tile_remove),
                enabled = !pending, compact = true) { removing = true }
        }
    }
    if (removing) LiteDialog(tr(R.string.mobile_tile_remove), { removing = false }) {
        Text(tr(R.string.mobile_tile_remove_detail))
        ConfirmActions(tr(R.string.remove), { removing = false }, enabled = !pending, tone = Tone.Danger) {
            removing = false
            if (setAvailable(false)) client.success(context.getString(R.string.mobile_tile_disabled))
        }
    }
    if (guide) LiteDialog(title, { guide = false }) {
        Text(tr(R.string.mobile_tile_guide, label))
        DialogFooter {
            DialogAction({ guide = false }) { Text(tr(R.string.done)) }
        }
    }
}
