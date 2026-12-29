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
    fun accountAndPairingUseDifferentEncryptedRecords() = isolated { dir ->
        val alias = "test.stoat." + UUID.randomUUID()
        val pairing = CredentialVault(dir, alias)
        fun account() = CredentialVault(dir, "$alias.account", "account.credential")
        try {
            pairing.save("phone")
            account().saveBytes("login".toByteArray())
            assertEquals("login", account().read())
            account().saveBytes("revoke".toByteArray())
            assertEquals("phone", pairing.read())
            pairing.forget()
            assertEquals("revoke", account().read())
            pairing.save("new phone")
            account().forget()
            assertEquals("new phone", pairing.read())
            assertNull(account().read())
        } finally {
            pairing.forget()
            account().forget()
        }
    }

    @Test
    fun failedAccountLookupCanRetryWithoutPublishingTheCredential() = isolated { dir ->
        val core = NativeBridge.create(app, dir.absolutePath, "Android")
        fun poll() = JSONObject(NativeBridge.call(core, """{"op":"poll"}"""))
        try {
            val initial = poll()
            val read = initial.getJSONObject("account_vault")
            assertEquals("load", read.getString("op"))
            val id = read.getLong("id")
            assertNull(NativeBridge.accountValue(core, id))
            NativeBridge.accountComplete(core, id, false, ByteArray(0))
            assertEquals("locked", Workspace.read(poll()).account.status)
            val reply = NativeBridge.call(core, """{"op":"sync_settings","action":"retry_account"}""")
            val next = JSONObject(reply).getJSONObject("account_vault").getLong("id")
            assertNotEquals(id, next)
            NativeBridge.accountComplete(core, id, true, ByteArray(0))
            NativeBridge.accountComplete(core, next, true, "private-fixture".toByteArray())
            val result = poll()
            assertEquals("damaged", Workspace.read(result).account.status)
            assertFalse(result.toString().contains("private-fixture"))
            assertEquals("unpaired", Workspace.read(result).connection)
        } finally {
            NativeBridge.destroy(core)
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

    @Test
    fun privateRelayMetadataNeverContainsTheToken() = isolated { dir ->
        val core = NativeBridge.create(app, dir.absolutePath, "Phone")
        try {
            val token = "x".repeat(40)
            val config = JSONObject().put("url", "https://127.0.0.1:49234/").put("token", token)
            val command = JSONObject().put("op", "import_relay").put("config", config.toString())
            val response = NativeBridge.call(core, command.toString())
            assertFalse(response.contains(token))
            val view = Workspace.read(JSONObject(response))
            assertEquals("offline", view.link.path)
            assertEquals("disabled", view.link.relay)
            assertNull(view.link.rttMs)
            assertNull(view.retryAtMs)
            assertFalse(view.canRenew)
            assertTrue(view.copy(connection = "relay_expired").canRenew)
            assertFalse(view.copy(connection = "revoked").canRenew)
            assertFalse(view.copy(connection = "offline", retrying = true).canRenew)
            val changed = JSONObject(NativeBridge.call(core, """{"op":"network_change"}"""))
            assertEquals("unpaired", Workspace.read(changed).connection)
            assertEquals("", changed.getString("error"))
        } finally {
            NativeBridge.destroy(core)
        }
    }
}
