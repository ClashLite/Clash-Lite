package app.clashlite.pages

import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.ServiceClient
import app.clashlite.ui.*
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.launch
import org.json.JSONObject

@Composable
internal fun GeoControls(client: ServiceClient) {
    val state = client.state
    val geo = state.geo
    val locale = LocalConfiguration.current.locales[0]
    val enabled = client.ready && !geo.busy
    var open by remember { mutableStateOf(false) }
    val status = when {
        geo.busy -> tr(R.string.geo_working)
        geo.bundled -> tr(R.string.geo_bundled)
        else -> DateFormat.getDateInstance(DateFormat.MEDIUM, locale).format(Date(geo.updated * 1000))
    }
    SettingRow(tr(R.string.geo_title), status, open = { if (enabled) open = true }) {
        LiteTool({ open = true }, enabled = enabled) {
            Text(tr(R.string.geo_manage))
            Glyph(R.drawable.ic_arrow_right_01, size = 15.dp)
        }
    }
    SettingDivider()
    val intervals = listOf(0, 1, 7, 30)
    SettingSelect(tr(R.string.mobile_geo), intervals.map {
        if (it == 0) tr(R.string.mobile_manual) else quantityText(R.plurals.mobile_days, it)
    }, intervals.indexOf(state.geoDays), enabled = enabled) {
        client.send("geo_interval", "days" to intervals[it])
    }
    if (open) GeoSources(client, status) { open = false }
}

@Composable
private fun GeoSources(client: ServiceClient, status: String, close: () -> Unit) {
    val geo = client.state.geo
    var site by remember { mutableStateOf("") }
    var mmdb by remember { mutableStateOf("") }
    var defaults by remember { mutableStateOf(false) }
    var reset by remember { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val previous = remember { geo.updated }
    if (!saving && client.ready && previous != geo.updated) return ExpiredEditor(client, close, R.string.geo_changed)
    val enabled = client.ready && !geo.busy && !saving && previous == geo.updated
    val back = { if (reset) reset = false else close() }
    LiteDialog(tr(if (reset) R.string.geo_reset else R.string.geo_title), back, secure = true) {
        Caption(status)
        when {
            reset -> Text(tr(R.string.geo_confirm))
            else -> {
                if (geo.hasSource) Toggle(tr(R.string.geo_defaults), defaults, enabled = enabled) { defaults = it }
                if (!defaults) {
                    val keep = tr(R.string.geo_keep)
                    val original = tr(R.string.geo_default)
                    LiteField(site, "GeoSite · " + if (geo.customSite) keep else original,
                        keyboard = KeyboardType.Uri) { site = it }
                    LiteField(mmdb, "GeoIP · " + if (geo.customMmdb) keep else original,
                        keyboard = KeyboardType.Uri) { mmdb = it }
                    Caption(tr(R.string.geo_address))
                }
                if (geo.canReset) LiteTool({ reset = true }, enabled = enabled, tone = Tone.Plain) {
                    Text(tr(R.string.geo_reset))
                }
            }
        }
        if (client.state.phase == "running") Caption(tr(R.string.geo_restart))
        DialogFooter {
            DialogAction(back, enabled = !saving, tone = Tone.Plain) { Text(tr(R.string.cancel)) }
            DialogAction({
                val change = JSONObject().put("action", if (reset) "reset" else "update")
                    .put("updated", previous).put("confirmed", true)
                if (!reset) {
                    change.put("site", if (defaults) "" else site.trim())
                        .put("mmdb", if (defaults) "" else mmdb.trim()).put("defaults", defaults)
                }
                saving = true
                scope.launch {
                    try {
                        if (client.request("geodata", "command" to change) != null) close()
                    } finally { saving = false }
                }
            }, enabled = enabled && (!reset || geo.canReset)) {
                Text(tr(if (reset) R.string.geo_reset else R.string.geo_update))
            }
        }
    }
}
