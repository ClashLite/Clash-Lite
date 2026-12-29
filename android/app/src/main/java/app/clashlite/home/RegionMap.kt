package app.clashlite.home

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import app.clashlite.ui.palette

internal fun countryFlag(code: String): String =
    if (code.length == 2 && code.all { it in 'A'..'Z' })
        code.map { String(Character.toChars(0x1f1e6 + (it - 'A'))) }.joinToString("") else ""

@Composable
internal fun RegionMap(code: String, country: String) {
    val (lon, lat) = regionCenters[code] ?: return
    val top = (lat + 25.2f).coerceIn(-18f,80f)
    val pin = ((top - lat) / 42f).coerceIn(.17f,.83f)
    val ink = palette.primary
    val ring = palette.surface
    BoxWithConstraints(Modifier.widthIn(max = 370.dp).fillMaxWidth().aspectRatio(240f/108f)) {
        Canvas(Modifier.matchParentSize()) {
            val step = size.width / 240f
            for (r in 0 until 19) for (c in 0 until 43) {
                val u = (c + .5f) * 5.5f / 240f
                val v = (r + .5f) * 5.5f / 108f
                val x = ((lon + (u - .48f) * 86f + 540f) % 360f * 96 / 360).toInt()
                val y = ((80f - top + v * 42f) * 48 / 140).toInt()
                if (landMask.getOrNull(y)?.getOrNull(x) != '#') continue
                val fade = ((u - .04f) / .34f).coerceIn(0f,1f) * minOf(1f,(1-u)/.08f,v/.14f,(1-v)/.14f)
                drawCircle(ink.copy(.44f * fade), step * 1.36f, Offset(size.width*u,size.height*v))
            }
            val center = Offset(size.width*.48f,size.height*pin)
            drawCircle(ink.copy(.11f),17*step,center)
            drawCircle(ink.copy(.22f),9.5f*step,center)
            drawCircle(ring,5.2f*step,center)
            drawCircle(ink,3.6f*step,center)
        }
        Text(country, Modifier.offset(x = maxWidth*.54f, y = maxHeight*pin - 11.dp).widthIn(max = maxWidth*.45f),
            color = ink, fontSize = 16.sp, lineHeight = 22.sp, fontWeight = FontWeight.Bold,
            maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}
