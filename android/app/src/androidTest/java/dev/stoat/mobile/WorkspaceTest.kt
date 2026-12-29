package dev.stoat.mobile

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.junit4.createAndroidComposeRule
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

    @Test
    fun routeLabelsOnlyShowSelectedPaths() {
        val w = mutableStateOf(Workspace(connection = "connected",
            link = ConnectionPath(path = "direct", relay = "ready", rttMs = 15)))
        compose.setContent {
            StoatTheme(Preferences(language = "en")) {
                Column {
                    Text(w.value.connectionLabel())
                    w.value.relayNotice()?.let { Text(it) }
                }
            }
        }
        compose.onNodeWithText("Direct · 15 ms").assertIsDisplayed()
        compose.runOnIdle { w.value = w.value.copy(link = ConnectionPath("relay", "us", 23, "ready")) }
        compose.onNodeWithText("US relay · 23 ms").assertIsDisplayed()
        compose.runOnIdle { w.value = w.value.copy(link = ConnectionPath("unknown", "us", 23, "ready")) }
        compose.onNodeWithText("Connected").assertIsDisplayed()
        compose.runOnIdle { w.value = w.value.copy(link = ConnectionPath("direct", relay = "degraded")) }
        compose.onNodeWithText("Direct").assertIsDisplayed()
        compose.onNodeWithText("Your direct connection still works.", substring = true).assertIsDisplayed()
    }

    @Test
    fun retryBannerWorksWithoutAModalOrAutomaticSubmit() {
        var retries = 0
        var stops = 0
        val w = Workspace(connection = "offline", retrying = true,
            retryAtMs = System.currentTimeMillis() + 30000)
        compose.setContent {
            StoatTheme(Preferences(language = "en")) {
                Column(Modifier.width(260.dp)) {
                    RetryStatus(w, { retries++ }, { stops++ })
                }
            }
        }
        compose.onNodeWithText("Retrying in", substring = true).assertIsDisplayed()
        compose.runOnIdle { assertEquals(0, retries) }
        compose.onNodeWithText("Retry now").performClick()
        compose.onNodeWithText("Stop retrying").performClick()
        compose.runOnIdle {
            assertEquals(1, retries)
            assertEquals(1, stops)
        }
    }
}

@RunWith(AndroidJUnit4::class)
class PairingViewTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test
    fun advancedRelayIsOptionalAndPairingNeedsNoAccount() {
        val scan = hasText("Scan pairing code") or hasText("扫描配对码")
        val setup = hasText("Set up relay") or hasText("填写中继设置")
        val advanced = hasText("Private relay") or hasText("自定义中继")
        compose.waitUntil(10000) { compose.onAllNodes(scan).fetchSemanticsNodes().size == 1 }
        compose.onNode(scan).assertIsDisplayed()
        compose.onNode(setup).assertDoesNotExist()
        compose.onNode(advanced).performScrollTo().performClick()
        compose.onNode(setup).performScrollTo().assertIsDisplayed()
        compose.onNode(advanced).performClick()
        compose.onNode(setup).assertDoesNotExist()
        compose.onNode(hasText("Paste pairing code") or hasText("粘贴配对码")).performClick()
        compose.onNode(hasText("Cancel") or hasText("取消")).performClick()
        compose.onNode(scan).assertIsDisplayed()
    }
}
