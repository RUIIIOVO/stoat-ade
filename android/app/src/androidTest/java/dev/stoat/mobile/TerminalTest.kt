package dev.stoat.mobile

import androidx.compose.foundation.layout.Column
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.TextFieldValue
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class TerminalTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun chineseInputAndRawBytes() {
        val output = mutableListOf<String>()
        compose.setContent {
            StoatTheme(Preferences(language = "zh")) {
                Column { TerminalEditor("", true, TextStyle.Default) { output += it } }
            }
        }
        val input = compose.onNode(hasSetTextAction())
        input.performClick()
        input.performTextInput("方向键")
        compose.onNodeWithContentDescription("仅输入文字，不按回车").performClick()
        compose.onNodeWithText("↑").performClick()
        compose.onNodeWithText("Tab").performClick()
        compose.onNodeWithText("Esc").performClick()
        compose.onNodeWithText("Ctrl").performClick()
        input.performTextInput("c")
        input.performTextInput("中文草稿")
        compose.onNodeWithText("⌫").performScrollTo().performClick()
        input.performImeAction()
        compose.runOnIdle {
            assertEquals(listOf("方向键", "\u001b[A", "\t", "\u001b", "\u0003", "中文草\r"), output)
        }
    }

    @Test
    fun pastedLinesStayLocalUntilConfirmed() {
        val output = mutableListOf<String>()
        compose.setContent {
            StoatTheme(Preferences(language = "en")) {
                Column { TerminalEditor("one\ntwo", true, TextStyle.Default) { output += it } }
            }
        }
        compose.onNodeWithContentDescription("Send without Enter").performClick()
        compose.onNodeWithText("Cancel").performClick()
        compose.runOnIdle { assertTrue(output.isEmpty()) }
        compose.onNodeWithContentDescription("Send without Enter").performClick()
        compose.onNodeWithText("Send").performClick()
        compose.runOnIdle { assertEquals(listOf("one\rtwo"), output) }
    }

    @Test
    fun characterOffsetsAndInverseHighlight() {
        val p = Palette(false)
        val w =
            Workspace(
                screen = "A😀汉字",
                cursor = 1,
                runs = listOf(Run(3, 5, -1, -1, true, false, false, true)),
            )
        val styled = styledScreen(w, p)
        assertEquals(w.screen, styled.text)
        assertEquals(p.ink, styled.spanStyles.first().item.background)
        assertEquals(3, styled.spanStyles.last().end)
        assertEquals("A汉字", erase(TextFieldValue(w.screen, TextRange(3))).text)
    }
}
