package dev.stoat.mobile

import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class WorkspaceTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun splitDirectionsAndKindsRemainDistinct() {
        val requests = mutableListOf<Pair<String, String>>()
        val workspace =
            Workspace(
                connection = "connected",
                hosts = listOf(Host("", true, listOf("codex", "pi"))),
            )
        compose.setContent {
            StoatTheme(Preferences(language = "en")) {
                ProgramSheet(workspace, "", true, {}) { kind, axis -> requests += kind to axis }
            }
        }
        compose.onNodeWithContentDescription("Split right · Pi").performClick()
        compose.onNodeWithContentDescription("Split down · Terminal").performClick()
        compose.onNodeWithText("Claude Code").assertDoesNotExist()
        compose.runOnIdle { assertEquals(listOf("pi" to "right", "terminal" to "down"), requests) }
    }

    @Test
    fun onlyMeasuredFileDeltasAreDisplayed() {
        val files =
            listOf(
                Entry("file", "src/ui.rs", "changes", 12, 4),
                Entry("file", "notes.md", "unknown"),
            )
        compose.setContent { StoatTheme(Preferences(language = "en")) { FileChips(files) } }
        compose.onNodeWithText("+12", substring = true).assertExists()
        compose.onNodeWithText("−4", substring = true).assertExists()
        compose.onNodeWithText("+0", substring = true).assertDoesNotExist()
        compose.onNodeWithText("src/ui.rs").performClick()
        compose.onNodeWithText("changes").assertIsDisplayed()
    }

    @Test
    fun sameTitlesAreDisambiguatedWithinDirectoryAndHost() {
        val first = Session("one", "build", "/a", "h1", "codex", "idle", true, false)
        val otherHost = first.copy(id = "other", host = "h2")
        val second = first.copy(id = "two", kind = "claude")
        val state = Workspace(sessions = listOf(first, otherHost, second))
        assertEquals("#1", state.suffix(first))
        assertEquals("#2", state.suffix(second))
        assertEquals("", state.suffix(otherHost))
    }
}
