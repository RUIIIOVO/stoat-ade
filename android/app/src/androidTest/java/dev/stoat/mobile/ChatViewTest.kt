package dev.stoat.mobile

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ChatViewTest {
    @get:Rule val compose = createComposeRule()

    private fun workspace(entries: List<Entry>) = Workspace(
        active = "one",
        sessions = listOf(Session("one", "Demo", "/tmp", "", "codex", "idle", true, false)),
        entries = entries,
        screen = "terminal only",
    )

    @Test
    fun emptyThreadNeverShowsTerminalText() {
        compose.setContent {
            StoatTheme(Preferences(language = "en")) {
                Thread(workspace(emptyList()), Modifier.fillMaxSize())
            }
        }
        compose.onNodeWithText("Chat with Codex").assertIsDisplayed()
        compose.onNodeWithText("terminal only").assertDoesNotExist()
    }

    @Test
    fun activityIsCollapsedAndReplyIsFormatted() {
        val entries = listOf(
            Entry("user", "Hi", ""),
            Entry("thinking", "**Plan**", ""),
            Entry("tool", "pwd", "/work"),
            Entry("reply", "## Done", ""),
        )
        compose.setContent {
            StoatTheme(Preferences(language = "en")) {
                Thread(workspace(entries), Modifier.fillMaxSize())
            }
        }
        compose.onNodeWithText("Done").assertIsDisplayed()
        compose.onNodeWithText("Plan").assertDoesNotExist()
        compose.onNodeWithText("Reasoning summary").performClick()
        compose.onNodeWithText("Plan").assertExists()
        compose.onNodeWithText("pwd").performClick()
        compose.onNodeWithText("/work", substring = true).assertExists()
        compose.onNodeWithText("terminal only").assertDoesNotExist()
    }

    @Test
    fun modelAndEffortHaveSeparateActions() {
        val selections = mutableListOf<Pair<String, String>>()
        val models = listOf(
            ModelOption("a", "Alpha", listOf("low", "high"), "low"),
            ModelOption("b", "Beta", listOf("medium"), "medium"),
        )
        compose.setContent {
            StoatTheme(Preferences(language = "en")) {
                ModelMenus(ModelChoices(models, "a", "high"), true) { model, effort ->
                    selections += model to effort
                }
            }
        }
        compose.onNodeWithContentDescription("Model").performClick()
        compose.onNodeWithText("Beta").performClick()
        compose.onNodeWithContentDescription("Reasoning effort").performClick()
        compose.onNodeWithText("Low").performClick()
        compose.runOnIdle { assertEquals(listOf("b" to "medium", "a" to "low"), selections) }
    }
}
