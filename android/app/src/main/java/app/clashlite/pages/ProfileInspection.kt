package app.clashlite.pages

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.*
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource as tr
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.clashlite.R
import app.clashlite.android.*
import app.clashlite.ui.*
import org.json.JSONObject

internal fun qrCells(rows: List<String>) = rows.size in 21..177 && (rows.size - 21) % 4 == 0 &&
    rows.all { line -> line.length == rows.size && line.all { it == '#' || it == '.' } }

@Composable
internal fun ProfileInspection(client: ServiceClient, id: String, name: String, panel: ProfilePanel, close: () -> Unit) {
    val qr = panel == ProfilePanel.Qr
    var page by remember { mutableStateOf(ResultWindow()) }
    var rows by remember { mutableStateOf(emptyList<String>()) }
    var total by remember { mutableIntStateOf(0) }
    var loading by remember { mutableStateOf(true) }
    val epoch = remember { client.generation }
    val revision = remember { client.state.results }
    LaunchedEffect(client.ready, client.generation, client.state.results, page) {
        // Never reopen a credential QR on resume or keep an outdated code after a refresh.
        if (!client.ready || epoch != client.generation || revision != client.state.results) {
            rows = emptyList()
            close()
            return@LaunchedEffect
        }
        loading = true
        val command = JSONObject().put("action", panel.read)
        if (!qr) command.put("offset", page.offset)
        val result = client.request("profile_options", "id" to id, "command" to command)
        if (result == null) {
            close()
            return@LaunchedEffect
        }
        total = result.optInt("count")
        rows = result.array("rows").strings()
        loading = false
    }
    if (!client.ready || epoch != client.generation || revision != client.state.results) return
    LiteDialog(tr(panel.title), close, secure = true) {
        Caption(name)
        if (loading) LinearProgressIndicator(Modifier.fillMaxWidth())
        else if (qr) {
            if (qrCells(rows)) {
                val label = tr(R.string.profile_qr)
                Canvas(Modifier.align(Alignment.CenterHorizontally).widthIn(max = 310.dp).fillMaxWidth()
                    .aspectRatio(1f).semantics { contentDescription = label }) {
                    drawRect(Color.White)
                    // Integer pixel edges and a four-module quiet zone keep the code readable.
                    val cell = (size.minDimension / (rows.size + 8)).toInt()
                    if (cell == 0) return@Canvas
                    val base = ((size.minDimension - rows.size * cell) / 2).toInt()
                    val block = Size(cell.toFloat(), cell.toFloat())
                    rows.forEachIndexed { y, line ->
                        line.forEachIndexed { x, value ->
                            if (value == '#') drawRect(Color.Black,
                                Offset((base + cell * x).toFloat(), (base + cell * y).toFloat()), block)
                        }
                    }
                }
                Caption(tr(R.string.profile_qr_hint))
            } else Caption(tr(R.string.profile_qr_error), palette.error)
        } else {
            if (rows.isEmpty()) Caption(tr(R.string.no_results))
            if (page.offset > 0 || total > rows.size) DialogFooter {
                LiteTool({ page = page.previous() }, enabled = page.offset > 0) { Text(tr(R.string.mobile_prev_page)) }
                LiteTool({ page = page.next(rows.size, total) }, enabled = page.offset + rows.size < total) {
                    Text(tr(R.string.mobile_next_page))
                }
            }
            rows.forEach { Text(it) }
        }
    }
}
