package app.clashlite.android

import android.content.Context
import android.content.Intent
import androidx.lifecycle.ViewModel
import app.clashlite.BuildConfig
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

internal val officialBuild get() = BuildConfig.APPLICATION_ID == "app.clashlite" && !BuildConfig.DEBUG

// One attempt per actual foreground entry, even if the service reconnects.
// A rotation retains the ticket; process death starts with a fresh one.
internal class UpdateEntry : ViewModel() {
    private var pending = true

    fun consume(ready: Boolean, automatic: Boolean): Boolean {
        if (!pending || !ready) return false
        pending = false
        return automatic
    }

    fun stopped(changingConfiguration: Boolean) {
        if (!changingConfiguration) pending = true
    }
}

// Snapshot omits the archive path, URL, digest and potentially long release notes.
internal data class ClientUpdate(
    val status: String, val version: String = "", val size: Long = 0, val received: Long = 0,
    val speed: Long = -1, val retries: Int = 0, val prompt: Boolean = false,
    val automatic: Boolean = false, val preview: Boolean = false, val mirror: String = "",
    val message: String = "", val toStable: Boolean = false,
) {
    val busy get() = status == "checking" || status == "downloading" || status == "verifying"
    val details get() = status == "available" || status == "ready" || status == "downloading" || status == "verifying"
    val progress get() = if (size > 0 && status == "downloading") {
        (received.toDouble() / size).coerceIn(0.0, 1.0).toFloat()
    } else null


    // The transport can omit the total or the first speed sample. Never
    // report a zero-second estimate while the file is still arriving.
    val remainingSeconds: Long? get() {
        if (status != "downloading" || speed <= 0 || received < 0 || received >= size) return null
        return (size - received - 1) / speed + 1
    }

    companion object {
        fun read(obj: JSONObject) = ClientUpdate(
            obj.text("status"), obj.text("version"), obj.optLong("size"), obj.optLong("received"),
            obj.optLong("speed", -1L), obj.optInt("retries"), obj.optBoolean("prompt"),
            obj.optBoolean("auto"), obj.optBoolean("preview"), obj.text("mirror"), obj.text("message"),
            obj.optBoolean("toStable"))
    }
}

private fun updateCommand(action: String, fields: Array<out Pair<String, Any>>) =
    "command" to JSONObject().apply {
        put("action", action)
        for ((name, value) in fields) put(name, value)
    }

internal fun ServiceClient.updateAction(action: String, vararg fields: Pair<String, Any>) {
    if (officialBuild && upgrade != null) send("app_update", updateCommand(action, fields))
}

internal suspend fun ServiceClient.updateRequest(action: String, vararg fields: Pair<String, Any>): JSONObject? {
    if (!officialBuild || upgrade == null) return null
    return request("app_update", updateCommand(action, fields))
}

internal suspend fun ServiceClient.installIntent(context: Context, version: String): Intent? {
    val epoch = generation
    fun stillReady() = ready && generation == epoch && upgrade?.let {
        it.status == "ready" && it.version == version && it.prompt
    } == true
    if (!stillReady()) return null
    val validated = updateRequest("install", "version" to version, "confirmed" to true) ?: return null
    if (!stillReady() || validated.text("version") != version) return null
    return withContext(Dispatchers.IO) {
        UpdateProvider.prepareInstall(context, validated.text("file"), version)
    }?.takeIf { stillReady() }
}

/** Keep the entire bounded Binder response, including paragraphs and version numbers. */
internal fun updateHighlights(notes: String): List<String> = notes.lineSequence()
    .map { it.trim().removePrefix("- ").removePrefix("* ").removePrefix("• ")
        .removePrefix("· ").trim().removeSurrounding("**") }
    .filter { it.isNotBlank() }
    .toList()
