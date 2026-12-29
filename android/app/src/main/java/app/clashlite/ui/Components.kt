package app.clashlite.ui

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.res.*
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.*
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.selection.selectable
import app.clashlite.R
import app.clashlite.android.Notice
import app.clashlite.android.NoticeKind

val palette @Composable get() = MaterialTheme.colorScheme
val panelShape = RoundedCornerShape(22.dp)
private val day = lightColorScheme(
    background = Color(0xfff2f5fa), surface = Color.White,
    onSurface = Color(0xff162239), onSurfaceVariant = Color(0xff596983),
    primary = Color(0xff2f63d0), onPrimary = Color.White, primaryContainer = Color(0xffe6efff),
    secondary = Color(0xff06769c), tertiary = Color(0xff117958),
    outlineVariant = Color(0xffe4eaf3), outline = Color(0xffb7c3d6),
    surfaceContainerLow = Color(0xfff1f4f9), surfaceContainer = Color(0xffe9eef6),
    error = Color(0xffb63746), onPrimaryContainer = Color(0xff194da8)
)
private val night = darkColorScheme(
    background = Color(0xff0c121e), surface = Color(0xff172131),
    onSurface = Color(0xffedf3ff), onSurfaceVariant = Color(0xffacbbd2),
    primary = Color(0xff7aa6ff), onPrimary = Color(0xff0a2650), primaryContainer = Color(0xff223b65),
    secondary = Color(0xff57c6ff), tertiary = Color(0xff70dbb6),
    outlineVariant = Color(0xff25344b), outline = Color(0xff485972),
    surfaceContainerLow = Color(0xff1d2a3e), surfaceContainer = Color(0xff26364d),
    error = Color(0xffff9dae), onPrimaryContainer = Color(0xffd8e7ff)
)

internal val ColorScheme.isDark: Boolean get() = background.luminance() < .4f

// 与桌面 Dev 的 pages::latency 一致。负值表示未测，零表示超时。
internal fun ColorScheme.latencyColor(ms: Int): Color = when {
    ms < 0 -> onSurfaceVariant
    ms == 0 -> error
    ms < 100 -> tertiary
    ms < 300 -> primary
    ms <= 500 -> if (isDark) Color(0xffffc166) else Color(0xff985000)
    else -> error
}

internal fun ColorScheme.panelBorder(highlighted: Boolean = false): BorderStroke? =
    if (highlighted) BorderStroke(1.5.dp, primary.copy(if (isDark) .48f else .28f)) else null

internal fun ColorScheme.panelElevation(): Dp = 0.dp

internal fun liteColors(dark: Boolean, accent: Int): ColorScheme {
    val base = if (dark) night else day
    if (accent == 0) return base
    val limit = if (dark) Color.White else Color.Black
    // Preserve the chosen swatch. Only adjust the ink drawn on tinted surfaces.
    val primary = Color(accent).copy(alpha = 1f)
    val background = lerp(base.surface, primary, if (dark) .21f else .10f)
    var ink = primary
    repeat(20) {
        val a = background.luminance() + .05f
        val b = ink.luminance() + .05f
        if (maxOf(a, b) / minOf(a, b) < 4.5f) ink = lerp(ink, limit, .12f)
    }
    return base.copy(primary = primary,
        onPrimary = if (primary.luminance() > .179f) Color.Black else Color.White,
        primaryContainer = background, onPrimaryContainer = ink)
}

@Composable
fun LiteTheme(dark: Boolean, accent: Int = 0, content: @Composable () -> Unit) {
    val colors = remember(dark,accent) { liteColors(dark, accent) }
    MaterialTheme(colorScheme = colors,
        shapes = Shapes(small = controlShape, medium = RoundedCornerShape(16.dp), large = panelShape,
            extraLarge = RoundedCornerShape(26.dp))) {
        CompositionLocalProvider(LocalContentColor provides palette.onSurface, content = content)
    }
}

@Composable
fun Panel(
    modifier: Modifier = Modifier,
    highlighted: Boolean = false,
    contentPadding: PaddingValues = PaddingValues(18.dp),
    content: @Composable ColumnScope.() -> Unit
) {
    val c = palette
    val dark = c.isDark
    val wash = if (highlighted) {
        Modifier.drawBehind {
            drawRect(
                Brush.linearGradient(
                    listOf(c.primary.copy(if (dark) .13f else .07f), Color.Transparent),
                    start = Offset(size.width, 0f),
                    end = Offset(size.width * .25f, size.height)
                )
            )
        }
    } else Modifier
    Surface(
        modifier = modifier.fillMaxWidth(),
        shape = panelShape,
        color = c.surface,
        border = c.panelBorder(highlighted),
        shadowElevation = c.panelElevation(),
        tonalElevation = 0.dp
    ) {
        Column(wash.padding(contentPadding), content = content)
    }
}

@Composable
fun ClickablePanel(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    highlighted: Boolean = false,
    contentPadding: PaddingValues = PaddingValues(18.dp),
    content: @Composable ColumnScope.() -> Unit
) {
    val c = palette
    Surface(
        onClick = onClick,
        modifier = modifier.fillMaxWidth(),
        shape = panelShape,
        color = c.surface,
        border = c.panelBorder(highlighted),
        shadowElevation = c.panelElevation(),
        tonalElevation = 0.dp
    ) {
        Column(Modifier.padding(contentPadding), content = content)
    }
}

@Composable
fun EmptyHint(message: String, modifier: Modifier = Modifier, action: (@Composable () -> Unit)? = null) {
    Column(modifier.fillMaxWidth().heightIn(min = 64.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterVertically)) {
        Text(message, color = palette.onSurfaceVariant, fontSize = 14.sp, lineHeight = 20.sp,
            textAlign = androidx.compose.ui.text.style.TextAlign.Center)
        action?.invoke()
    }
}

@Composable
fun Caption(value: String, color: Color = palette.onSurfaceVariant) {
    Text(value, fontSize = 13.sp, lineHeight = 18.sp, letterSpacing = 0.1.sp, color = color)
}

@Composable
fun Glyph(id: Int, label: String? = null, size: Dp = 22.dp, tint: Color = LocalContentColor.current) {
    Icon(painterResource(id), label, Modifier.size(size), tint)
}

@Composable
fun LiteDialog(title: String, close: () -> Unit, dismiss: String = stringResource(R.string.done), secure: Boolean = false, body: @Composable ColumnScope.() -> Unit) {
    Dialog(close, properties = DialogProperties(usePlatformDefaultWidth = false,
        securePolicy = if (secure) androidx.compose.ui.window.SecureFlagPolicy.SecureOn
            else androidx.compose.ui.window.SecureFlagPolicy.Inherit)) {
        NoticeOverlay(modal = true)
        Surface(Modifier.padding(horizontal = 20.dp, vertical = 16.dp).widthIn(max = 460.dp)
            .fillMaxWidth().semantics { paneTitle = title }, shape = MaterialTheme.shapes.extraLarge,
            color = palette.surface, border = null,
            shadowElevation = 0.dp, tonalElevation = 0.dp) {
            Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 20.dp)
                .padding(top = 14.dp, bottom = 20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(title, Modifier.weight(1f).semantics { heading() }, fontWeight = FontWeight.SemiBold,
                        fontSize = 18.sp, lineHeight = 24.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    IconTool(R.drawable.ic_cancel_01, dismiss, onClick = close)
                }
                body()
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LiteSheet(title: String, close: () -> Unit, leading: (@Composable () -> Unit)? = null, secure: Boolean = false, body: @Composable ColumnScope.() -> Unit) {
    ModalBottomSheet(onDismissRequest = close, containerColor = palette.surface,
        contentColor = palette.onSurface, dragHandle = null,
        properties = ModalBottomSheetProperties(securePolicy = if (secure)
            androidx.compose.ui.window.SecureFlagPolicy.SecureOn else androidx.compose.ui.window.SecureFlagPolicy.Inherit),
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        shape = RoundedCornerShape(topStart = 26.dp, topEnd = 26.dp)) {
        NoticeOverlay(modal = true)
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp)
            .padding(top = 10.dp, bottom = 18.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Spacer(Modifier.align(Alignment.CenterHorizontally).size(34.dp, 4.dp)
                .background(palette.onSurfaceVariant.copy(.25f), CircleShape))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(title, Modifier.weight(1f).semantics { heading() }, fontSize = 18.sp,
                    lineHeight = 24.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                IconTool(R.drawable.ic_cancel_01, stringResource(R.string.done), onClick = close)
            }
            body()
            Spacer(Modifier.height(4.dp))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                if (leading != null) {
                    leading()
                    Spacer(Modifier.weight(1f))
                }
                LiteAction(close) { Text(stringResource(R.string.done)) }
            }
        }
    }
}

@Composable
fun ChoiceMenu(title: String, options: List<String>, selected: Int, choose: (Int) -> Unit) {
    ChoiceMenu(title, options, selected, false, choose)
}

@Composable
fun LitePopupMenu(
    expanded: Boolean,
    close: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit
) {
    DropdownMenu(
        expanded = expanded,
        onDismissRequest = close,
        modifier = modifier.widthIn(min = 176.dp, max = 300.dp).heightIn(max = 380.dp),
        shape = RoundedCornerShape(20.dp),
        shadowElevation = if (palette.isDark) 0.dp else 8.dp,
        tonalElevation = 0.dp,
        containerColor = palette.surface,
        content = content
    )
}

@Composable
fun LiteMenuOption(
    label: String,
    selected: Boolean,
    onClick: () -> Unit
) {
    val itemShape = RoundedCornerShape(12.dp)
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 7.dp).clip(itemShape)
            .background(if (selected) palette.primaryContainer else Color.Transparent)
            .optionHover()
            .selectable(selected, role = Role.RadioButton, onClick = onClick)
            .heightIn(min = 46.dp).padding(horizontal = 12.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        Text(
            label,
            Modifier.weight(1f),
            fontSize = 14.sp,
            fontWeight = if (selected) FontWeight.Medium else FontWeight.Normal,
            color = if (selected) palette.onPrimaryContainer else palette.onSurface
        )
        if (selected) Glyph(R.drawable.ic_tick_02, size = 16.dp, tint = palette.onPrimaryContainer)
    }
}

@Composable
fun ChoiceMenu(title: String, options: List<String>, selected: Int, searchable: Boolean, choose: (Int) -> Unit) {
    var open by remember { mutableStateOf(false) }
    ChoiceAnchor(title, options.getOrNull(selected) ?: "—", open, { open = true }) {
        if (open && (searchable || options.size > 32)) {
            LiteDialog(title, { open = false }, stringResource(R.string.cancel), secure = true) {
                var query by remember { mutableStateOf("") }
                LiteField(query, stringResource(R.string.search), search = true) { query = it }
                val matches = remember(options, query) {
                    options.indices.filter { options[it].contains(query.trim(), ignoreCase = true) }
                }
                if (matches.isEmpty()) Caption(stringResource(R.string.no_results))
                key(query) {
                    LazyColumn(Modifier.fillMaxWidth().heightIn(max = 340.dp)) {
                        items(matches, key = { it }) { i ->
                            LiteMenuOption(options[i], i == selected) { open = false; choose(i) }
                        }
                    }
                }
            }
        } else LitePopupMenu(open, { open = false }) {
            options.forEachIndexed { i, option ->
                LiteMenuOption(option, i == selected) { open = false; choose(i) }
            }
        }
    }
}

@Composable
internal fun ChoiceAnchor(
    title: String, label: String, open: Boolean, show: () -> Unit,
    menu: @Composable () -> Unit
) {
    val angle by animateFloatAsState(if (open) 180f else 0f, label = "menu")
    val (fill, ink) = palette.controlColors(if (open) Tone.Accent else Tone.Secondary, true)
    Row(Modifier.fillMaxWidth().optionHover().clickable(role = Role.Button, onClick = show)
        .heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically) {
        if (title.isNotEmpty()) Text(title, Modifier.weight(1f), fontSize = 15.sp)
        Box(Modifier.fillMaxWidth(if (title.isEmpty()) 1f else .58f), contentAlignment = Alignment.CenterEnd) {
            Row(Modifier.then(if (title.isEmpty()) Modifier.fillMaxWidth().heightIn(min = 48.dp) else Modifier)
                .background(fill, CircleShape)
                .padding(horizontal = 14.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(7.dp)) {
                Text(label, Modifier.weight(1f, fill = title.isEmpty()), fontSize = 14.sp, lineHeight = 20.sp,
                    maxLines = 1, overflow = TextOverflow.Ellipsis, color = ink, fontWeight = FontWeight.Medium)
                Box(Modifier.graphicsLayer { rotationZ = angle }) {
                    Glyph(R.drawable.ic_arrow_down_01, size = 15.dp, tint = ink)
                }
            }
            menu()
        }
    }
}

@Composable
fun DialogFooter(
    divided: Boolean = false,
    leading: (@Composable () -> Unit)? = null,
    actions: @Composable RowScope.() -> Unit
) {
    if (divided) HorizontalDivider(color = palette.outlineVariant)
    Row(
        Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
        verticalAlignment = Alignment.CenterVertically
    ) {
        if (leading != null) {
            leading()
            Spacer(Modifier.weight(1f))
        }
        actions()
    }
}

internal data class NoticeColors(val background: Color, val text: Color, val outline: Color? = null)

// The pair stays independent of the user's accent and the current theme.
internal fun noticeColors(kind: NoticeKind) = when (kind) {
    NoticeKind.Normal -> NoticeColors(Color.Black, Color.White)
    NoticeKind.Success -> NoticeColors(Color(0xffd1fae5), Color(0xff065f46), Color(0xffa7f3d0))
    NoticeKind.Failure -> NoticeColors(Color(0xffc62d40), Color.White)
}

@Composable
internal fun Capsule(notice: Notice, modifier: Modifier) {
    val colors = noticeColors(notice.kind)
    Surface(modifier.semantics { liveRegion = LiveRegionMode.Polite }, shape = CircleShape,
        color = colors.background, contentColor = colors.text,
        border = colors.outline?.let { BorderStroke(1.dp, it) },
        shadowElevation = if (notice.kind == NoticeKind.Success) 4.dp else 8.dp) {
        Text(notice.message, Modifier.padding(horizontal = 20.dp, vertical = 11.dp),
            fontSize = 14.sp, lineHeight = 20.sp, fontWeight = FontWeight.Medium, textAlign = TextAlign.Center,
            style = LocalTextStyle.current.copy(lineBreak = LineBreak.Heading))
    }
}

// 诊断列表提供独立的滚动空间，标题和关闭入口始终可见。
@Composable
internal fun ToolDialog(title: String,close: () -> Unit, secure: Boolean = false, content: @Composable ColumnScope.() -> Unit) {
    Dialog(close,properties = DialogProperties(usePlatformDefaultWidth = false,
        securePolicy = if (secure) androidx.compose.ui.window.SecureFlagPolicy.SecureOn
            else androidx.compose.ui.window.SecureFlagPolicy.Inherit)) {
        NoticeOverlay(modal = true)
        Surface(Modifier.padding(12.dp).widthIn(max = 800.dp).fillMaxWidth().fillMaxHeight(.94f)
            .semantics { paneTitle = title },shape = panelShape,
            color = palette.surface, border = null,
            shadowElevation = 0.dp, tonalElevation = 0.dp) {
            Column(Modifier.padding(horizontal = 16.dp,vertical = 10.dp)) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(title,Modifier.weight(1f).semantics { heading() },fontSize = 19.sp,fontWeight = FontWeight.SemiBold)
                    IconTool(R.drawable.ic_cancel_01,stringResource(R.string.done),onClick = close)
                }
                Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(8.dp),content = content)
            }
        }
    }
}

@Composable
internal fun SettingDivider() {
    HorizontalDivider(Modifier.padding(vertical = 4.dp), color = palette.outlineVariant.copy(if (palette.isDark) .85f else .75f))
}

@Composable
internal fun PageHeader(page: Page, actions: @Composable RowScope.() -> Unit = {}) {
    Row(Modifier.fillMaxWidth().heightIn(min = 60.dp).padding(top = 4.dp, bottom = 2.dp), verticalAlignment = Alignment.CenterVertically) {
        Image(painterResource(R.drawable.cat), null,
            Modifier.size(36.dp).clip(CircleShape).border(1.dp, palette.primary.copy(.20f), CircleShape))
        Spacer(Modifier.width(10.dp))
        Text(if (page == Page.Home) "ClashLite" else stringResource(page.title),
            fontWeight = FontWeight.Bold, fontSize = 22.sp, letterSpacing = (-0.3).sp, modifier = Modifier.weight(1f))
        actions()
    }
}
