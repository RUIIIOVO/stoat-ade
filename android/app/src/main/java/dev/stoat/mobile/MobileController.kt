package dev.stoat.mobile

import android.app.Application
import android.content.ContentResolver
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

/** All JNI calls, credential updates and final destruction share one queue. */
internal class MobileController(app: Application) : AndroidViewModel(app) {
    private val thread = HandlerThread("StoatCore").apply { start() }
    private val io = Handler(thread.looper)
    private val main = Handler(Looper.getMainLooper())
    private val vault = CredentialVault(app.noBackupFilesDir)
    private val accountVault = CredentialVault.account(app.noBackupFilesDir)
    private var core = 0L
    private val visible = AtomicBoolean(false)
    private val current = MutableStateFlow(Workspace())
    private val connectivity = app.getSystemService(ConnectivityManager::class.java)
    // Registered and invoked on the serial bridge handler (API 26+). No probes.
    private var watcher: ConnectivityManager.NetworkCallback? = null
    private val changedNetwork = Runnable {
        if (visible.get() && watcher != null) {
            execute("network_change", "if_revision" to current.value.revision)
        }
    }

    private fun watchNetwork() {
        val w = current.value
        if (!visible.get() || !(w.connected || w.retrying || w.connection == "connecting")) {
            val old = watcher ?: return
            watcher = null
            io.removeCallbacks(changedNetwork)
            runCatching { connectivity.unregisterNetworkCallback(old) }
            return
        }
        if (watcher != null) return
        val callback = object : ConnectivityManager.NetworkCallback() {
            private var last: Network? = null
            private var properties: LinkProperties? = null
            private var initialized = false

            private fun notifyChange() {
                if (watcher !== this || !visible.get()) return
                io.removeCallbacks(changedNetwork)
                io.postDelayed(changedNetwork, 350)
            }

            override fun onAvailable(network: Network) {
                if (network != last) {
                    if (initialized || current.value.retrying) notifyChange()
                    initialized = true
                    last = network
                    properties = null
                }
            }

            override fun onLinkPropertiesChanged(network: Network, value: LinkProperties) {
                if (last != network) return
                if (properties != null && properties != value) notifyChange()
                properties = value
            }

            override fun onLost(network: Network) {
                if (network != last) return
                last = null
                properties = null
                notifyChange()
            }
        }
        runCatching { connectivity.registerDefaultNetworkCallback(callback, io) }
            .onSuccess { watcher = callback }
    }

    val state = current.asStateFlow()
    private val localError = MutableStateFlow("")
    val issue = localError.asStateFlow()
    private var queuedDraft: Runnable? = null
    private var pendingSave: String? = null
    // Scheduling belongs to the bridge queue, not Compose's observable model.
    private var linkWakeMs: Long? = null
    val settingsFiles = SettingsFileTransfer(app, viewModelScope) {
        dispatch("sync_settings", "action" to "import", "value" to it)
    }

    private val poll = Runnable {
        if (visible.get() && core != 0L) {
            execute("poll", "if_revision" to current.value.revision)
        }
    }

    init {
        io.post {
            try {
                core =
                    NativeBridge.create(
                        app.applicationContext,
                        app.noBackupFilesDir.absolutePath,
                        Build.MODEL,
                    )
                check(core != 0L)
                execute("locale", "language" to java.util.Locale.getDefault().language)
                val secret =
                    try {
                        vault.read()
                    } catch (_: Exception) {
                        localError.value = "read"
                        null
                    }
                if (secret != null) execute("restore", "secret" to secret) else execute("poll")
            } catch (_: Exception) {
                localError.value = "core"
            } catch (_: LinkageError) {
                localError.value = "core"
            }
        }
    }

    private fun schedulePoll() {
        io.removeCallbacks(poll)
        watchNetwork()
        if (visible.get()) current.value.nextDelay(linkWakeMs = linkWakeMs)?.let { io.postDelayed(poll, it) }
    }

    fun foreground(active: Boolean, suspendLink: Boolean = !active) {
        visible.set(active)
        io.removeCallbacks(poll)
        if (!active) flushDraft()
        io.post {
            execute("sync_foreground", "active" to active, "suspend" to suspendLink)
            if (active) execute("locale", "language" to java.util.Locale.getDefault().language)
        }
    }

    fun sync(cloud: SyncState, action: String, fields: Map<String, Any>) {
        val request = JSONObject().put("action", action)
        for ((key, value) in fields) request.put(key, value)
        dispatch("sync_cloud", "epoch" to cloud.epoch, "request" to request)
    }

    private fun saveCredential(secret: String) {
        try {
            vault.save(secret)
            pendingSave = null
            if (localError.value == "save") localError.value = ""
        } catch (_: Exception) {
            pendingSave = secret
            localError.value = "save"
        }
    }

    private fun accountStorage(request: JSONObject) {
        val id = request.getLong("id")
        var data = ByteArray(0)
        var ok = false
        try {
            when (request.getString("op")) {
                "load" -> data = accountVault.readBytes() ?: ByteArray(0)
                "store" -> {
                    val value = checkNotNull(NativeBridge.accountValue(core, id))
                    try {
                        accountVault.saveBytes(value)
                    } finally {
                        value.fill(0)
                    }
                }
                "clear" -> accountVault.forget()
                else -> return
            }
            ok = true
        } catch (_: Exception) {
            // Rust retains the pending operation. A locked Keystore must not
            // disconnect a terminal or look like an absent account.
        } finally {
            try {
                NativeBridge.accountComplete(core, id, ok, data)
            } finally {
                data.fill(0)
            }
        }
    }

    private fun execute(op: String, vararg fields: Pair<String, Any>) {
        if (core == 0L) return
        try {
            val request = JSONObject().put("op", op)
            for ((key, value) in fields) request.put(key, value)
            if (op == "write" || op == "resize") request.put("if_revision", current.value.revision)
            val response = JSONObject(NativeBridge.call(core, request.toString()))
            linkWakeMs = if (response.has("link_wake_ms")) response.getLong("link_wake_ms") else null
            if (response.optBoolean("unchanged")) return
            response.optJSONObject("account_vault")?.let(::accountStorage)
            if (response.has("relay_save")) {
                // The original identity stays in force until the atomic
                // replacement is known to be readable from the secure store.
                val success = runCatching {
                    val value = response.getString("secret")
                    check(value.isNotBlank())
                    vault.save(value)
                }.isSuccess
                if (success) {
                    pendingSave = null
                    if (localError.value == "save") localError.value = ""
                }
                execute("relay_saved", "id" to response.getLong("relay_save"), "success" to success)
                return
            }
            if (response.optBoolean("forget_secret")) {
                pendingSave = null
                try {
                    vault.forget()
                } catch (_: Exception) {
                    localError.value = "erase"
                }
            }
            response.optString("secret").takeIf { it.isNotBlank() }?.let(::saveCredential)
            current.value = Workspace.read(response)
        } catch (_: Exception) {
            localError.value = "core"
        } finally {
            schedulePoll()
        }
    }

    fun resetCredential() {
        localError.value = ""
        dispatch("forget")
    }

    fun dismissIssue() {
        val issue = localError.value
        localError.value = ""
        io.post {
            when (issue) {
                "save" -> pendingSave?.let(::saveCredential)
                "read" ->
                    try {
                        vault.read()?.let { execute("restore", "secret" to it) }
                    } catch (_: Exception) {
                        localError.value = "read"
                    }
                "erase" ->
                    try {
                        vault.forget()
                    } catch (_: Exception) {
                        localError.value = "erase"
                    }
                else -> execute("clear_error")
            }
        }
    }

    // A late edit must never be applied to a different pane after a selection.
    fun draft(id: String, recipient: String, text: String) {
        queuedDraft?.let(main::removeCallbacks)
        val write = Runnable {
            queuedDraft = null
            io.post { execute("draft", "text" to text, "expected" to id, "expected_recipient" to recipient) }
        }
        queuedDraft = write
        main.postDelayed(write, 110)
    }

    private fun flushDraft() {
        queuedDraft?.let {
            main.removeCallbacks(it)
            it.run()
        }
    }

    fun dispatch(op: String, vararg fields: Pair<String, Any>) {
        flushDraft()
        io.post { execute(op, *fields) }
    }

    // Bind sensitive actions to the frame the user actually saw, even if
    // another device replaces the active session before this queue drains.
    fun pane(shown: Workspace, op: String, vararg fields: Pair<String, Any>) {
        flushDraft()
        val expected = shown.active
        val recipient = shown.recipient
        io.post {
            if (op == "send") {
                execute(op, *fields, "expected" to expected, "expected_recipient" to recipient)
            } else execute(op, *fields, "expected" to expected)
        }
    }

    fun choose(id: String) {
        dispatch("select", "id" to id)
    }

    fun prefs(value: Preferences) = dispatch("prefs", "prefs" to value.json())

    fun pair(raw: String) {
        val code = raw.trim()
        if (!code.startsWith("stoat://pair/v1/") || code.length !in 17..4096) {
            localError.value = "code"
            return
        }
        dispatch("pair", "code" to code)
    }

    // Read only the user-selected document and only in memory. The shared
    // parser validates the relay URL, expiry, certificate and credentials.
    fun importRelay(uri: Uri, renew: Boolean) {
        val resolver = getApplication<Application>().contentResolver
        viewModelScope.launch {
            val config =
                withContext(Dispatchers.IO) {
                    val buffer = ByteArray(8192 + 1)
                    try {
                        require(uri.scheme == ContentResolver.SCHEME_CONTENT)
                        resolver.openInputStream(uri)?.use { stream ->
                            var size = 0
                            while (size < buffer.size) {
                                val count = stream.read(buffer, size, buffer.size - size)
                                if (count <= 0) break
                                size += count
                            }
                            require(size in 1 until buffer.size)
                            String(buffer, 0, size, Charsets.UTF_8)
                        }
                    } catch (_: Exception) {
                        null
                    } finally {
                        buffer.fill(0)
                    }
                }
            if (config == null) localError.value = "relay"
            else dispatch(if (renew) "renew_relay" else "import_relay", "config" to config)
        }
    }

    override fun onCleared() {
        foreground(false)
        io.post {
            if (core != 0L) NativeBridge.destroy(core)
            core = 0L
            pendingSave = null
            thread.quitSafely()
        }
    }
}
