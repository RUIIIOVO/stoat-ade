package dev.stoat.mobile

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.UUID
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class PlatformTest {
    private val app = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext

    private fun isolated(block: (File) -> Unit) {
        val dir = File(app.cacheDir, UUID.randomUUID().toString())
        check(dir.mkdir())
        try {
            block(dir)
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun encryptedPairingSurvivesRelaunchAndCanBeForgotten() = isolated { dir ->
        val alias = "test.stoat." + UUID.randomUUID()
        val secret = UUID.randomUUID().toString()
        val first = CredentialVault(dir, alias)
        try {
            assertNull(first.read())
            first.save(secret)
            val data = dir.listFiles()!!.single()
            val written = data.readBytes()
            assertFalse(written.toString(Charsets.ISO_8859_1).contains(secret))
            val restored = CredentialVault(dir, alias)
            assertEquals(secret, restored.read())
            restored.save(secret)
            assertFalse(data.readBytes().contentEquals(written))
            restored.forget()
            assertNull(first.read())
        } finally {
            first.forget()
        }
    }

    @Test
    fun nativeLifecycleAndPreferencesAreIsolated() = isolated { dir ->
        fun start() = NativeBridge.create(app, dir.absolutePath, "Android 验收")
        fun call(core: Long, data: JSONObject): Workspace =
            Workspace.read(JSONObject(NativeBridge.call(core, data.toString())))
        val first = start()
        assertTrue(first != 0L)
        try {
            assertEquals("unpaired", call(first, JSONObject().put("op", "poll")).connection)
            val invalid = call(first, JSONObject().put("op", "pair").put("code", "not-a-ticket"))
            assertTrue(invalid.error.isNotBlank())
            assertFalse(invalid.connected)
            assertTrue(call(first, JSONObject().put("op", "clear_error")).error.isEmpty())
            val prefs = Preferences("zh", "dark", 18, 15, true)
            assertEquals(
                prefs,
                call(first, JSONObject().put("op", "prefs").put("prefs", prefs.json())).prefs,
            )
        } finally {
            NativeBridge.destroy(first)
        }
        assertEquals("{}", NativeBridge.call(first, "{}"))
        val next = start()
        try {
            val prefs = call(next, JSONObject().put("op", "poll")).prefs
            assertEquals(Preferences("zh", "dark", 18, 15, true), prefs)
        } finally {
            NativeBridge.destroy(next)
        }
    }
}
