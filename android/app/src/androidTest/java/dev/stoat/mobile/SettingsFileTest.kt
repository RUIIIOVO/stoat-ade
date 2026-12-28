package dev.stoat.mobile

import android.content.Intent
import android.net.Uri
import androidx.core.content.FileProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.ByteArrayInputStream
import java.io.File
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class SettingsFileTest {
    private val app = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext

    @Test
    fun exportedFileCanBeSavedSharedAndReviewedWhileSignedOut() {
        val root = File(app.cacheDir, "settings-share")
        root.mkdirs()
        var shared: Uri? = null
        val file = File.createTempFile("new-", ".json", root)
        val dir = File(app.cacheDir, "test-files-${System.nanoTime()}")
        check(dir.mkdir())
        val core = NativeBridge.create(app, dir.absolutePath, "Android")
        fun command(action: String, text: String = ""): Workspace {
            val request = JSONObject().put("op", "sync_settings").put("action", action).put("value", text)
            return Workspace.read(JSONObject(NativeBridge.call(core, request.toString())))
        }
        try {
            val export = command("export")
            val json = export.syncPreview
            assertFalse(export.syncSignedIn)
            assertEquals(1, JSONObject(json).getInt("version"))
            assertFalse(json.contains("default_agents"))
            val share = SettingsDocument.share(app, json)
            assertEquals(Intent.ACTION_SEND, share.action)
            assertEquals("application/json", share.type)
            assertEquals(Intent.FLAG_GRANT_READ_URI_PERMISSION, share.flags)
            val source = share.clipData!!.getItemAt(0).uri!!
            shared = source
            assertEquals("${app.packageName}.settings", source.authority)
            val resolver = app.contentResolver
            assertEquals(json, resolver.openInputStream(source)!!.use(SettingsDocument::read))
            val uri = FileProvider.getUriForFile(app, "${app.packageName}.settings", file)
            SettingsDocument.save(resolver, uri, json)
            assertEquals(json, file.readText())
            assertTrue(runCatching { SettingsDocument.save(resolver, uri, "{}") }.isFailure)
            assertEquals(json, file.readText())
            assertTrue(runCatching { SettingsDocument.save(resolver, Uri.fromFile(file), "{}") }.isFailure)
            command("cancel_file", json)
            val changed = JSONObject(json).put("theme", "dark").put("chat_size", 24).put("terminal_size", 10).toString()
            val review = command("import", changed)
            assertEquals("import", review.syncStatus)
            assertEquals(export.prefs, review.prefs)
            val result = command("apply_file", review.syncPreview)
            assertEquals("dark", result.prefs.theme)
            assertEquals(24, result.prefs.chatSize)
            assertEquals(10, result.prefs.terminalSize)
            assertEquals("applied", result.syncStatus)
        } finally {
            NativeBridge.destroy(core)
            dir.deleteRecursively()
            file.delete()
            shared?.let { app.contentResolver.delete(it, null, null) }
        }
    }

    @Test
    fun readsExactlySixteenKiBAndRejectsEmptyOrInvalidDocuments() {
        fun read(bytes: ByteArray) = ByteArrayInputStream(bytes).use(SettingsDocument::read)
        val bytes = ByteArray(SettingsDocument.limit) { 97 }
        assertEquals(bytes.size, read(bytes).length)
        for (bad in listOf(ByteArray(0), byteArrayOf(0xc3.toByte()), bytes + 97.toByte())) {
            assertTrue(runCatching { read(bad) }.isFailure)
        }
    }
}
