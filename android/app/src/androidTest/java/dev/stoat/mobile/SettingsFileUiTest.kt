package dev.stoat.mobile

import android.app.Activity
import android.content.Intent
import androidx.activity.compose.LocalActivityResultRegistryOwner
import androidx.activity.result.ActivityResultRegistry
import androidx.activity.result.ActivityResultRegistryOwner
import androidx.activity.result.contract.ActivityResultContract
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.core.app.ActivityOptionsCompat
import androidx.core.content.FileProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class SettingsFileUiTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun systemDocumentContractsRoundTripThroughGuestReview() {
        val app = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext
        val dir = File(app.cacheDir, "file-ui-${System.nanoTime()}")
        check(dir.mkdir())
        val root = File(app.cacheDir, "settings-share")
        root.mkdirs()
        val file = File.createTempFile("file-ui-", ".json", root)
        val uri = FileProvider.getUriForFile(app, "${app.packageName}.settings", file)
        val intents = mutableListOf<Intent>()
        val owner = object : ActivityResultRegistryOwner {
            override val activityResultRegistry = object : ActivityResultRegistry() {
                override fun <I, O> onLaunch(
                    requestCode: Int,
                    contract: ActivityResultContract<I, O>,
                    input: I,
                    options: ActivityOptionsCompat?,
                ) {
                    intents += contract.createIntent(app, input)
                    dispatchResult(requestCode, Activity.RESULT_OK, Intent().setData(uri))
                }
            }
        }
        val core = NativeBridge.create(app, dir.absolutePath, "Android")
        try {
            val state = mutableStateOf(Workspace())
            fun act(action: String, value: String) {
                val cmd = JSONObject().put("op", "sync_settings").put("action", action).put("value", value)
                state.value = Workspace.read(JSONObject(NativeBridge.call(core, cmd.toString())))
            }
            compose.setContent {
                CompositionLocalProvider(LocalActivityResultRegistryOwner provides owner) {
                    StoatTheme(Preferences(language = "en")) {
                        val scope = rememberCoroutineScope()
                        val transfer = remember { SettingsFileTransfer(app, scope) { act("import", it) } }
                        Column(Modifier.verticalScroll(rememberScrollState())) {
                            SettingsFiles(state.value, transfer, ::act)
                        }
                    }
                }
            }
            compose.onNodeWithText("Export JSON").performClick()
            compose.onNodeWithText("Save file").performScrollTo().performClick()
            compose.waitUntil(5_000) { compose.onAllNodesWithText("File saved.").fetchSemanticsNodes().isNotEmpty() }
            assertEquals(Intent.ACTION_CREATE_DOCUMENT, intents.single().action)
            assertEquals(SettingsDocument.name, intents.single().getStringExtra(Intent.EXTRA_TITLE))
            assertEquals("application/json", intents.single().type)
            val document = JSONObject(file.readText()).put("theme", "dark")
            file.writeText(document.toString())
            compose.onNodeWithText("Done").performScrollTo().performClick()
            compose.onNodeWithText("Import file").performClick()
            compose.waitUntil(5_000) { state.value.syncStatus == "import" }
            assertEquals(Intent.ACTION_OPEN_DOCUMENT, intents.last().action)
            assertEquals("auto", state.value.prefs.theme)
            compose.onNodeWithText("Cancel").performScrollTo().performClick()
            assertEquals("auto", state.value.prefs.theme)
            compose.onNodeWithText("Import file").performClick()
            compose.waitUntil(5_000) { state.value.syncStatus == "import" }
            compose.onNodeWithText("Apply settings").performScrollTo().performClick()
            assertEquals("dark", state.value.prefs.theme)
            assertFalse(state.value.syncSignedIn)
        } finally {
            NativeBridge.destroy(core)
            dir.deleteRecursively()
            file.delete()
        }
    }
}
