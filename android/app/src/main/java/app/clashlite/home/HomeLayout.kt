package app.clashlite.home

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import android.content.Context
import app.clashlite.pages.Toggle
import app.clashlite.pages.SectionTitle

internal data class HomeLayout(
    val traffic: Boolean = true, val exit: Boolean = true, val exitFirst: Boolean = false
) {
    fun save(context: Context) {
        context.getSharedPreferences("appearance", Context.MODE_PRIVATE).edit()
            .putBoolean("trafficCard", traffic).putBoolean("exitCard", exit)
            .putBoolean("exitFirst", exitFirst).apply()
    }

    companion object {
        fun read(context: Context): HomeLayout {
            val prefs = context.getSharedPreferences("appearance", Context.MODE_PRIVATE)
            return HomeLayout(prefs.getBoolean("trafficCard", true), prefs.getBoolean("exitCard", true),
                prefs.getBoolean("exitFirst", false))
        }
    }
}

@Composable
internal fun HomeLayoutSettings(client: ServiceClient) {
    val context = LocalContext.current
    var cards by remember { mutableStateOf(HomeLayout.read(context)) }
    val prefs = remember { context.getSharedPreferences("appearance", Context.MODE_PRIVATE) }
    var automatic by remember { mutableStateOf(prefs.getBoolean("autoIp", false)) }
    fun update(next: HomeLayout) { cards = next; next.save(context) }
    Panel {
        SectionTitle(R.drawable.ic_home_01, tr(R.string.mobile_home_cards))
        Toggle(tr(R.string.traffic), cards.traffic) { update(cards.copy(traffic = it)) }
        SettingDivider()
        Toggle(tr(R.string.exit_ip), cards.exit) { update(cards.copy(exit = it)) }
        if (cards.traffic && cards.exit) {
            SettingDivider()
            SettingSelect(tr(R.string.mobile_card_order), listOf(tr(R.string.traffic), tr(R.string.exit_ip)),
                if (cards.exitFirst) 1 else 0) { update(cards.copy(exitFirst = it == 1)) }
        }
        SettingDivider()
        Toggle(tr(R.string.mobile_auto_ip), automatic, tr(R.string.ip_source)) {
            automatic = it
            prefs.edit().putBoolean("autoIp", it).apply()
        }
        SettingDivider()
        LiteTool({
            update(HomeLayout())
            client.success(context.getString(R.string.mobile_home_saved))
        }, tone = Tone.Plain, enabled = cards != HomeLayout()) { Text(tr(R.string.restore_defaults)) }
    }
}
