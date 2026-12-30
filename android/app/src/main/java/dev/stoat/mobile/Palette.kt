// Generated from design/tokens.css by python3 scripts/spacing.py.
package dev.stoat.mobile

import androidx.compose.ui.graphics.Color

internal class Palette(val dark: Boolean) {
    private fun shade(light: Long, night: Long) = Color(if (dark) night else light)

    val canvas = shade(0xFFFFFFFF, 0xFF1C1F25)
    val surface = shade(0xFFFFFFFF, 0xFF282C34)
    val panel = shade(0xFFF2F4F8, 0xFF14171C)
    val soft = shade(0xFFF7F8FB, 0xFF22262E)
    val ink = shade(0xFF1F2531, 0xFFE8ECF3)
    val muted = shade(0xFF596476, 0xFFAAB3C2)
    val subtle = shade(0xFF697588, 0xFF929EAF)
    val primary = shade(0xFF305EBC, 0xFF3E66BF)
    val onPrimary = shade(0xFFFFFFFF, 0xFFFFFFFF)
    val primaryHover = shade(0xFF2C56AB, 0xFF4A6FC3)
    val primaryPressed = shade(0xFF274D9A, 0xFF33549D)
    val accent = shade(0xFF305EBC, 0xFF99AEDD)
    val focus = shade(0xFF4D75C5, 0xFF899CC5)
    val selected = shade(0xFFE8EDF8, 0xFF263350)
    val message = shade(0xFFF1F4FA, 0xFF212A3E)
    val positive = shade(0xFF13775F, 0xFF72CBB2)
    val error = shade(0xFFB63840, 0xFFFA989C)
    val danger = shade(0xFFBC3640, 0xFFBC3640)
    val dangerHover = shade(0xFFA53038, 0xFFA53038)
    val onDanger = shade(0xFFFFFFFF, 0xFFFFFFFF)
    val statusDone = shade(0xFF305EBC, 0xFF99AEDD)
    val statusError = shade(0xFFD63E4A, 0xFFFA7B84)
    val waiting = shade(0xFFDB9A1E, 0xFFF3C76A)
    val claude = shade(0xFFD97757, 0xFFD97757)
    val line = muted.copy(alpha = 0.14f)
    val outline = muted.copy(alpha = 0.24f)
    val hover = muted.copy(alpha = 0.08f)
}
