package app.clashlite.pages

import app.clashlite.android.text
import org.json.JSONObject

internal data class SmartPreset(
    val preset: String, val target: String, val dns: Boolean, val auto: Boolean, val apps: Boolean, val prefer: Boolean
) {
    fun fields(): JSONObject = JSONObject().put("preset", preset).put("target", target)
        .put("dns", dns).put("auto", auto).put("apps", apps).put("prefer", prefer)

    fun forDevice(appRoutes: Boolean) = if (!appRoutes && apps) copy(apps = false) else this

    companion object {
        fun read(json: JSONObject) = with(json) {
            SmartPreset(text("preset"), text("target"), getBoolean("dns"), getBoolean("auto"),
                getBoolean("apps"), getBoolean("prefer"))
        }
    }
}

// Only a new draft takes the shared defaults. Existing profiles keep their own switches.
internal fun SmartPreset?.selectPreset(name: String, defaults: SmartPreset, appRoutes: Boolean): SmartPreset? = when {
    name.isEmpty() -> null
    name == this?.preset -> this
    else -> (this ?: defaults).copy(preset = name, target = "").forDevice(appRoutes)
}

internal enum class SmartExit { Empty, Checking, Group, Fixed, Missing, Failed }

// Returning to subscription rules must remain possible even after the old exit disappears.
internal fun SmartPreset?.canApply(exit: SmartExit) = this == null ||
    (target.isNotBlank() && (exit == SmartExit.Group || exit == SmartExit.Fixed))
