package dev.stoat.mobile

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class CloudSyncTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun conflictRequiresAChoiceAndBindsTheOriginalReview() {
        val view = SyncState.read(JSONObject("""
            {"epoch":9,"status":"review","pending_local":true,"automatic":false,
             "synced_at":1710000000,"revision":2,"wake_ms":null,
             "review":{"id":10,"reason":"conflict","revision":3,"history_revision":null,
                       "changes":[{"title":"Theme","field":"theme","local":"Light","cloud":"Dark",
                                   "conflict":true,"choice":null}],
                       "cloud_changes":[],"can_confirm":false}}
        """))
        assertNull(view.wakeMs)
        val state = mutableStateOf(view)
        val actions = mutableListOf<Pair<String, Map<String, Any>>>()
        compose.setContent {
            StoatTheme(Preferences(language = "en")) {
                Box(Modifier.width(300.dp)) {
                    CloudSyncCard(Workspace(cloud = state.value, syncSignedIn = true)) { name, values ->
                        actions += name to values
                    }
                }
            }
        }
        compose.onNodeWithText("Confirm sync").assertIsNotEnabled()
        compose.onNodeWithText("Dark").performClick()
        compose.runOnIdle {
            assertEquals("choose", actions.single().first)
            assertEquals(mapOf("id" to 10L, "field" to "theme", "side" to "cloud"), actions.single().second)
            val review = view.review!!
            state.value = view.copy(review = review.copy(
                changes = listOf(review.changes.single().copy(choice = "cloud")), canConfirm = true,
            ))
        }
        compose.onNodeWithText("Use all local").performClick()
        compose.onNodeWithText("Confirm sync").assertIsEnabled().performClick()
        compose.runOnIdle {
            assertEquals("choose" to mapOf("id" to 10L, "side" to "local"), actions[1])
            assertEquals("confirm" to mapOf("id" to 10L), actions.last())
        }
    }

    @Test
    fun historyRequiresExplicitOptInAndErasureConfirmation() {
        val off = SyncHistory("ready", 7, false, 4, "", emptyList())
        val state = mutableStateOf(SyncState(9, "synced", history = off))
        val actions = mutableListOf<Pair<String, Map<String, Any>>>()
        compose.setContent {
            StoatTheme(Preferences(language = "zh", theme = "dark")) {
                CloudSyncCard(Workspace(cloud = state.value, syncSignedIn = true)) { action, fields ->
                    actions += action to fields
                }
            }
        }
        compose.onNodeWithText("美国节点", substring = true).assertExists()
        compose.runOnIdle { assertTrue(actions.isEmpty()) }
        compose.onNodeWithText("开启历史版本").performClick()
        compose.runOnIdle {
            assertEquals("enable_history" to mapOf("id" to 7L), actions.single())
            state.value = state.value.copy(history = off.copy(id = 8, enabled = true))
        }
        compose.onNodeWithText("关闭并清除…").performClick()
        compose.onNodeWithText("取消").performClick()
        compose.runOnIdle { assertEquals(1, actions.size) }
        compose.onNodeWithText("关闭并清除…").performClick()
        compose.onNodeWithText("确认清除").performClick()
        compose.runOnIdle {
            assertEquals("erase_history" to mapOf("id" to 8L), actions.last())
        }
    }

    @Test
    fun localPreviewPausesCloudControls() {
        val state = mutableStateOf(Workspace(
            cloud = SyncState(4, "idle"), syncSignedIn = true,
            syncPreview = "Theme  ·  System → Dark", syncStatus = "import",
        ))
        val actions = mutableListOf<String>()
        compose.setContent {
            StoatTheme(Preferences(language = "en")) {
                CloudSyncCard(state.value) { action, _ -> actions += action }
            }
        }
        compose.onNodeWithText("Sync now").assertIsNotEnabled()
        compose.onNodeWithText("Version history").assertIsNotEnabled()
        compose.runOnIdle { state.value = state.value.copy(syncPreview = "", syncStatus = "") }
        compose.onNodeWithText("Sync now").performClick()
        compose.onNodeWithText("Automatic sync").performClick()
        compose.runOnIdle { assertEquals(listOf("sync", "automatic"), actions) }
    }
}
