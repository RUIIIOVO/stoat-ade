package dev.stoat.mobile

import androidx.annotation.DrawableRes
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.ui.draw.rotate
import androidx.compose.foundation.border
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

internal class Palette(val dark: Boolean) {
    private fun shade(light: Long, night: Long) = Color(if (dark) night else light)

    val canvas = shade(0xFFFFFFFF, 0xFF202226)
    val surface = shade(0xFFFFFFFF, 0xFF2B2E34)
    val panel = shade(0xFFF3F4F6, 0xFF16181B)
    val soft = shade(0xFFF7F8FA, 0xFF26292E)
    val ink = shade(0xFF202227, 0xFFE4EAF2)
    val muted = shade(0xFF61656E, 0xFFA6B2C4)
    val subtle = shade(0xFF797E88, 0xFF93A1B7)
    val accent = shade(0xFF246BD2, 0xFF89BCFF)
    val selected = shade(0xFFE7F0FF, 0xFF203958)
    val positive = shade(0xFF168065, 0xFF67CEAC)
    val error = shade(0xFFC44746, 0xFFFF9490)
    val waiting = shade(0xFFEEB516, 0xFFFFD052)
    val line = muted.copy(alpha = .14f)
    val outline = muted.copy(alpha = .24f)
}

internal val mono = FontFamily(Font(R.font.jetbrains_mono))
private val LocalPalette = staticCompositionLocalOf { Palette(false) }
private val LocalChinese = staticCompositionLocalOf { false }
internal val colors: Palette
    @Composable get() = LocalPalette.current
internal val chinese: Boolean
    @Composable get() = LocalChinese.current

@Composable internal fun t(zh: String, en: String) = if (chinese) zh else en

@Composable
internal fun StoatTheme(prefs: Preferences, content: @Composable () -> Unit) {
    val dark =
        when (prefs.theme) {
            "light" -> false
            "dark" -> true
            else -> isSystemInDarkTheme()
        }
    val zh =
        when (prefs.language) {
            "zh" -> true
            "en" -> false
            else -> LocalConfiguration.current.locales[0].language == "zh"
        }
    val p = remember(dark) { Palette(dark) }
    val scheme =
        (if (dark) darkColorScheme() else lightColorScheme()).copy(
            primary = p.accent,
            onPrimary = p.canvas,
            background = p.canvas,
            onBackground = p.ink,
            surface = p.surface,
            onSurface = p.ink,
            surfaceContainer = p.surface,
            surfaceContainerHigh = p.surface,
            onSurfaceVariant = p.muted,
            outline = p.outline,
            error = p.error,
        )
    CompositionLocalProvider(LocalPalette provides p, LocalChinese provides zh) {
        MaterialTheme(colorScheme = scheme) {
            CompositionLocalProvider(LocalContentColor provides p.ink, content = content)
        }
    }
}

@Composable
internal fun Glyph(
    @DrawableRes icon: Int,
    size: Int = 20,
    tint: Color = colors.muted,
    description: String? = null,
) {
    Icon(painterResource(icon), description, Modifier.size(size.dp), tint = tint)
}

@Composable
internal fun DisclosureArrow(expanded: Boolean, size: Int, tint: Color = colors.muted, sideways: Boolean = false) {
    val angle by animateFloatAsState(
        if (sideways) { if (expanded) 0f else -90f } else if (expanded) 180f else 0f,
        tween(120), label = "disclosure",
    )
    Box(Modifier.rotate(angle)) { Glyph(R.drawable.ic_chevron_down, size, tint) }
}

@Composable
internal fun AgentIcon(kind: String, active: Boolean = false, size: Int = 20) {
    val icon =
        when (kind) {
            "codex" -> R.drawable.ic_codex
            "claude" -> R.drawable.ic_claude
            "pi" -> if (active) R.drawable.ic_pi_active else R.drawable.ic_pi
            else -> R.drawable.ic_terminal
        }
    val tint =
        when {
            !active -> colors.muted
            kind == "pi" -> Color.Unspecified
            kind == "claude" -> Color(0xFFD97757)
            else -> colors.accent
        }
    Glyph(icon, size, tint)
}

@Composable
internal fun Tool(
    @DrawableRes icon: Int,
    label: String,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    IconButton(onClick, enabled = enabled, modifier = Modifier.size(48.dp)) {
        Glyph(icon, tint = if (enabled) colors.muted else colors.outline, description = label)
    }
}

@Composable
internal fun TopBar(
    title: String,
    back: () -> Unit,
    trailing: @Composable RowScope.() -> Unit = {},
) {
    Row(
        Modifier.fillMaxWidth().height(Spacing.bar).padding(horizontal = Spacing.controlGap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Tool(R.drawable.ic_arrow_left, t("返回", "Back"), onClick = back)
        Text(
            title,
            Modifier.weight(1f),
            fontSize = 16.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        trailing()
    }
    HorizontalDivider(color = colors.line)
}

@Composable
internal fun Primary(
    label: String,
    @DrawableRes icon: Int? = null,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    Button(
        onClick,
        Modifier.fillMaxWidth().heightIn(min = 48.dp),
        enabled = enabled,
        shape = RoundedCornerShape(12.dp),
    ) {
        if (icon != null) {
            Glyph(icon, 20, colors.canvas)
            Spacer(Modifier.width(Spacing.controlGap))
        }
        Text(label, fontSize = 15.sp)
    }
}

@Composable
internal fun ActionRow(
    label: String,
    @DrawableRes icon: Int,
    destructive: Boolean = false,
    selected: Boolean = false,
    onClick: () -> Unit,
) {
    val tint = if (destructive) colors.error else if (selected) colors.accent else colors.ink
    Row(
        Modifier.fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(if (selected) colors.surface else Color.Transparent)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = Spacing.itemGap)
            .heightIn(min = 48.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Glyph(icon, 20, if (destructive || selected) tint else colors.muted)
        Spacer(Modifier.width(Spacing.itemGap))
        Text(label, Modifier.weight(1f), fontSize = 15.sp, color = tint)
        if (selected) Glyph(R.drawable.ic_check, 18, colors.accent)
    }
}

@Composable
internal fun Sheet(dismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    androidx.compose.ui.window.Dialog(
        onDismissRequest = dismiss,
        properties = androidx.compose.ui.window.DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.BottomCenter) {
            Box(
                Modifier.matchParentSize()
                    .clickable(
                        interactionSource =
                            remember {
                                androidx.compose.foundation.interaction.MutableInteractionSource()
                            },
                        indication = null,
                        onClick = dismiss,
                    )
            )
            Surface(
                Modifier.widthIn(max = 520.dp).fillMaxWidth().padding(Spacing.itemGap),
                shape = RoundedCornerShape(20.dp),
                color = colors.surface,
                shadowElevation = 6.dp,
            ) {
                Column(
                    Modifier.padding(Spacing.itemGap).verticalScroll(rememberScrollState()),
                    content = content,
                )
            }
        }
    }
}

// Measure the anchor once. Both the trigger and its menu use this width,
// including their padding. Options reserve the trailing slot even when unchecked.
@Composable
internal fun ChoiceField(
    value: String,
    options: List<Pair<String, String>>,
    modifier: Modifier,
    agents: Boolean = false,
    set: (String) -> Unit,
) {
    var expanded by remember(options) { mutableStateOf(false) }
    val shape = RoundedCornerShape(8.dp)
    BoxWithConstraints(modifier) {
        val fieldWidth = maxWidth
        val label = options.firstOrNull { it.first == value }?.second.orEmpty()
        Row(
            Modifier.fillMaxWidth().heightIn(min = Spacing.menuRow)
                .clip(shape).background(colors.surface)
                .border(1.dp, if (expanded) colors.outline else colors.line, shape)
                .clickable(role = Role.DropdownList) { expanded = true }
                .padding(horizontal = Spacing.fieldInset),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ChoiceLabel(value, label, agents)
            DisclosureArrow(expanded, 16)
        }
        DropdownMenu(
            expanded = expanded,
            onDismissRequest = { expanded = false },
            modifier = Modifier.width(fieldWidth),
            containerColor = colors.panel,
            shape = RoundedCornerShape(12.dp),
            tonalElevation = 0.dp,
            offset = androidx.compose.ui.unit.DpOffset(0.dp, Spacing.menuGap),
        ) {
            options.forEach { (key, title) ->
                val selected = key == value
                Row(
                    Modifier.fillMaxWidth().heightIn(min = Spacing.menuRow)
                        .padding(horizontal = Spacing.menuInset)
                        .clip(shape)
                        .background(if (selected) colors.surface else Color.Transparent)
                        .clickable {
                            expanded = false
                            set(key)
                        }
                        .padding(horizontal = Spacing.fieldInset - Spacing.menuInset),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    ChoiceLabel(key, title, agents)
                    if (selected) Glyph(R.drawable.ic_check, 16, colors.ink)
                    else Spacer(Modifier.width(Spacing.menuTrailing))
                }
            }
        }
    }
}

@Composable
private fun RowScope.ChoiceLabel(key: String, title: String, agents: Boolean) {
    if (agents) {
        if (key.isBlank()) Glyph(R.drawable.ic_monitor, 20)
        else AgentIcon(key, active = true)
        Spacer(Modifier.width(Spacing.controlGap))
    }
    Text(
        title, Modifier.weight(1f).padding(end = Spacing.controlGap),
        fontSize = 14.sp, color = colors.ink, maxLines = 1, overflow = TextOverflow.Ellipsis,
    )
}
