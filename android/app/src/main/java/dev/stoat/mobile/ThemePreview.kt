package dev.stoat.mobile

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
internal fun ThemePreview(value: String, set: (String) -> Unit) {
    val choices =
        listOf(
            "auto" to t("跟随系统", "System"),
            "light" to t("浅色", "Light"),
            "dark" to t("深色", "Dark"),
        )
    Row(
        modifier = Modifier.fillMaxWidth().selectableGroup(),
        horizontalArrangement = Arrangement.spacedBy(Spacing.itemGap),
    ) {
        for ((key, title) in choices) {
            val selected = value == key
            Column(
                modifier =
                    Modifier.weight(1f)
                        .selectable(
                            selected = selected,
                            role = Role.RadioButton,
                            onClick = { set(key) },
                        ),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Sample(key, selected)
                Spacer(Modifier.height(Spacing.controlGap))
                BoxWithConstraints {
                    val weight = if (selected) FontWeight.SemiBold else FontWeight.Normal
                    val titleWidth =
                        rememberTextMeasurer()
                            .measure(
                                title,
                                style =
                                    LocalTextStyle.current.copy(
                                        fontSize = 13.sp,
                                        fontWeight = weight,
                                    ),
                            )
                            .size
                            .width
                    val fitsMark =
                        with(LocalDensity.current) { titleWidth + 18.dp.toPx() <= maxWidth.toPx() }
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.Center,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            title,
                            Modifier.weight(1f, fill = false),
                            maxLines = 2,
                            fontSize = 13.sp,
                            lineHeight = 20.sp,
                            textAlign = TextAlign.Center,
                            fontWeight = weight,
                            color = if (selected) colors.accent else colors.ink,
                        )
                        if (selected && fitsMark) {
                            Spacer(Modifier.width(Spacing.detailGap))
                            Glyph(R.drawable.ic_check, 14, colors.accent)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Sample(key: String, selected: Boolean) {
    val day = remember { Palette(false) }
    val night = remember { Palette(true) }
    val light = day.panel
    val dark = night.canvas
    val ink =
        when (key) {
            "light" -> day.ink
            "dark" -> night.ink
            else -> day.muted
        }
    val accent = colors.accent
    Canvas(Modifier.fillMaxWidth().height(72.dp)) {
        val w = size.width
        val h = size.height
        val corner = 12.dp.toPx()
        val clip = Path().apply { addRoundRect(RoundRect(0f, 0f, w, h, CornerRadius(corner))) }
        clipPath(clip) {
            drawRect(if (key == "dark") dark else light)
            if (key == "auto") {
                drawPath(
                    Path().apply {
                        moveTo(w * .5f + 12.dp.toPx(), 0f)
                        lineTo(w, 0f)
                        lineTo(w, h)
                        lineTo(w * .5f - 12.dp.toPx(), h)
                        close()
                    },
                    dark,
                )
            }
            fun bar(x: Float, y: Float, width: Float, height: Float, alpha: Float) {
                drawRoundRect(
                    ink.copy(alpha = alpha),
                    Offset(x * w, y * h),
                    Size(width * w, height * h),
                    CornerRadius(4.dp.toPx()),
                )
            }
            bar(.06f, .12f, .24f, .76f, .13f)
            bar(.37f, .24f, .46f, .08f, .72f)
            bar(.37f, .42f, .32f, .08f, .25f)
        }
        if (selected) {
            val inset = 3.dp.toPx()
            drawRoundRect(
                accent,
                Offset(-inset, -inset),
                Size(w + 2 * inset, h + 2 * inset),
                CornerRadius(corner + inset),
                style = Stroke(2.dp.toPx()),
            )
        }
    }
}
