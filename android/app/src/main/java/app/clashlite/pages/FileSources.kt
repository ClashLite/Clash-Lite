package app.clashlite.pages

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Environment
import android.os.storage.StorageManager
import android.provider.DocumentsContract
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource as tr
import app.clashlite.R
import app.clashlite.android.ServiceClient
import app.clashlite.ui.LiteSheet
import app.clashlite.ui.SettingDivider
import app.clashlite.ui.SheetAction
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

private const val MI_FILES = "com.android.fileexplorer"

private fun openDocument(directory: String? = null) = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
    addCategory(Intent.CATEGORY_OPENABLE)
    type = "*/*"
    if (directory != null) putExtra(DocumentsContract.EXTRA_INITIAL_URI,
        DocumentsContract.buildDocumentUri("com.android.externalstorage.documents", directory))
}

private fun getContent() = Intent(Intent.ACTION_GET_CONTENT).apply {
    addCategory(Intent.CATEGORY_OPENABLE)
    type = "*/*"
}

@Suppress("DEPRECATION")
private fun deviceFiles(context: Context): Intent? {
    // 小米有多个匹配任意文件的入口。只使用可导出的通用选择器，避免落到音视频专用页面。
    val intent = getContent().setPackage(MI_FILES)
    val target = context.packageManager.queryIntentActivities(intent, PackageManager.MATCH_DEFAULT_ONLY)
        .mapNotNull { it.activityInfo }.firstOrNull {
            it.packageName == MI_FILES && it.enabled && it.exported && it.name.endsWith(".PickMainNavigatorActivity")
        } ?: return null
    return intent.setClassName(target.packageName, target.name)
}

internal fun removableRoot(primary: Boolean, removable: Boolean, state: String, uuid: String?): String? {
    if (primary || !removable || state !in listOf(Environment.MEDIA_MOUNTED, Environment.MEDIA_MOUNTED_READ_ONLY)) return null
    return uuid?.takeIf { it.isNotBlank() && it.none { ch -> ch == ':' || ch == '/' } }?.plus(":")
}

private data class StorageChoices(val files: Intent? = null, val drives: Map<String, String> = emptyMap())

private fun storageChoices(context: Context): StorageChoices {
    val files = runCatching { deviceFiles(context) }.getOrNull()
    val drives = runCatching {
        context.getSystemService(StorageManager::class.java)?.storageVolumes.orEmpty().mapNotNull { drive ->
            val root = removableRoot(drive.isPrimary, drive.isRemovable, drive.state, drive.uuid) ?: return@mapNotNull null
            root to drive.getDescription(context)
        }.toMap()
    }.getOrDefault(emptyMap())
    return StorageChoices(files, drives)
}

// 部分文件管理器只传 ClipData。只接受一个明确的文档，不把文件路径当作读取授权。
internal fun <T> singleDocument(count: Int, data: T?, clip: T?): T? {
    if (count !in 0..1 || (data != null && clip != null && data != clip)) return null
    return data ?: clip
}

private fun pickedUri(result: Intent?): Uri? = runCatching {
    val items = result?.clipData
    val item = items?.takeIf { it.itemCount == 1 }?.getItemAt(0)?.uri
    singleDocument(items?.itemCount ?: 0, result?.data, item)?.takeIf { it.scheme == "content" && !it.authority.isNullOrBlank() }
}.getOrNull()

@Composable
internal fun rememberLocalPicker(client: ServiceClient, selected: (Uri) -> Unit): () -> Unit {
    val context = LocalContext.current
    val resources = LocalResources.current
    var show by remember { mutableStateOf(false) }
    // 注册在页面上。关闭抽屉后，仍能接收系统返回的单次授权。
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        if (result.resultCode != Activity.RESULT_OK) client.say(resources.getString(R.string.mobile_cancel_pick))
        else pickedUri(result.data)?.let(selected) ?: client.problem(resources.getString(R.string.mobile_bad_document))
    }
    fun launch(intent: Intent) {
        show = false
        if (runCatching { picker.launch(intent) }.isSuccess) return
        // 存储卡被拔出、文件管理器被停用时仍保留系统入口。
        if (intent.action != Intent.ACTION_OPEN_DOCUMENT || intent.hasExtra(DocumentsContract.EXTRA_INITIAL_URI)) {
            if (runCatching { picker.launch(openDocument()) }.isSuccess) {
                client.say(resources.getString(R.string.file_source_fallback))
                return
            }
        }
        client.problem(resources.getString(R.string.mobile_storage))
    }
    if (show) {
        val choices by produceState(StorageChoices(), context) {
            value = withContext(Dispatchers.IO) { storageChoices(context) }
        }
        val more = tr(R.string.file_source_other)
        LiteSheet(tr(R.string.file_source_title), { show = false }, secure = true) {
            Column {
                SheetAction(R.drawable.ic_device_phone, tr(R.string.file_source_phone), tr(R.string.file_source_primary_alias)) {
                    launch(openDocument("primary:"))
                }
                SettingDivider()
                SheetAction(R.drawable.ic_backup, tr(R.string.file_source_download)) {
                    launch(openDocument("primary:Download"))
                }
                choices.drives.forEach { (root, title) ->
                    SettingDivider()
                    SheetAction(R.drawable.ic_storage_card, title) { launch(openDocument(root)) }
                }
                choices.files?.let { files ->
                    SettingDivider()
                    SheetAction(R.drawable.ic_folder_open, tr(R.string.file_source_xiaomi)) { launch(files) }
                }
                SettingDivider()
                SheetAction(R.drawable.ic_list, tr(R.string.file_source_system)) { launch(openDocument()) }
                SettingDivider()
                SheetAction(R.drawable.ic_arrow_up_right, more) { launch(Intent.createChooser(getContent(), more)) }
            }
        }
    }
    return { show = true }
}
