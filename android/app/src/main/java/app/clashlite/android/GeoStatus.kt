package app.clashlite.android

import org.json.JSONObject

internal data class GeoStatus(
    val updated: Long = 0L, val busy: Boolean = false,
    val customSite: Boolean = false, val customMmdb: Boolean = false
) {
    val bundled get() = updated == 0L
    val canReset get() = !bundled && !busy
    val hasSource get() = customSite || customMmdb

    companion object {
        fun read(value: JSONObject?) = if (value == null) GeoStatus() else GeoStatus(
            value.optLong("updated"), value.optBoolean("busy"),
            value.optBoolean("site"), value.optBoolean("mmdb"))
    }
}
