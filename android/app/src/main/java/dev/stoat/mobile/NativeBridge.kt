package dev.stoat.mobile

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject

internal object NativeBridge {
    init {
        System.loadLibrary("stoat_mobile")
    }

    external fun create(context: Context, dir: String, name: String): Long

    external fun call(core: Long, json: String): String

    // Only the serial storage worker calls these. No credentials in Workspace.
    external fun accountValue(core: Long, request: Long): ByteArray?
    external fun accountComplete(core: Long, request: Long, ok: Boolean, bytes: ByteArray)

    external fun destroy(core: Long)
}

internal data class Session(
    val id: String,
    val title: String,
    val cwd: String,
    val host: String,
    val kind: String,
    val status: String,
    val online: Boolean,
    val unread: Boolean,
) {
    val folder
        get() =
            cwd.trimEnd('/', '\\').substringAfterLast('/').substringAfterLast('\\').ifEmpty { cwd }

    val label
        get() = title.ifBlank { program(kind) }
}

internal data class Host(
    val name: String,
    val online: Boolean,
    val agents: List<String>,
    val label: String = name,
    val defaultAgent: String? = null,
)

internal data class Run(
    val start: Int,
    val end: Int,
    val fg: Int,
    val bg: Int,
    val bold: Boolean,
    val italic: Boolean,
    val underline: Boolean,
    val inverse: Boolean,
)

internal data class ClosePrompt(val task: Boolean, val input: String)

internal data class DeliveryReview(
    val ticket: Long,
    val target: String,
    val caption: String,
    val text: String,
)

internal data class Entry(
    val role: String,
    val text: String,
    val detail: String,
    val added: Int? = null,
    val removed: Int? = null,
)

internal data class ModelOption(
    val id: String,
    val label: String,
    val efforts: List<String>,
    val defaultEffort: String,
) {
    fun effortFor(current: String): String =
        current.takeIf { it in efforts } ?: defaultEffort.takeIf { it in efforts }
            ?: efforts.firstOrNull().orEmpty()
}

internal data class ModelChoices(
    val models: List<ModelOption> = emptyList(),
    val model: String = "",
    val effort: String = "",
) {
    companion object {
        fun read(json: JSONObject?): ModelChoices {
            if (json == null) return ModelChoices()
            val models = json.optJSONArray("models")?.objects { option ->
                val levels = option.optJSONArray("efforts") ?: JSONArray()
                val id = option.getString("id")
                ModelOption(
                    id,
                    option.optString("label").ifBlank { id },
                    List(levels.length()) { levels.getString(it) },
                    option.optString("default_effort"),
                )
            }.orEmpty()
            return ModelChoices(models, json.optString("model"), json.optString("effort"))
        }
    }
}

internal data class Preferences(
    val language: String = "auto",
    val theme: String = "auto",
    val chatSize: Int = 16,
    val terminalSize: Int = 14,
    val sendOnEnter: Boolean = false,
    val lineHeight: Float = 1.5f,
    val cursor: String = "block",
    val ligatures: Boolean = false,
    val restore: Boolean = true,
    val confirm: Boolean = true,
    val startTerminal: Boolean = false,
    val defaultAgents: Map<String, String> = emptyMap(),
) {
    companion object {
        // Must match the portable v1 settings document on every platform.
        val chatSizes = 12..24
        val terminalSizes = 10..22
    }

    fun json(): JSONObject =
        JSONObject()
            .put("language", language)
            .put("theme", theme)
            .put("chat_size", chatSize)
            .put("terminal_size", terminalSize)
            .put("send_on_enter", sendOnEnter)
            .put("restore", restore)
            .put("confirm", confirm)
            .put("start_terminal", startTerminal)
            .put("default_agents", JSONObject(defaultAgents))
            .put("line_height", lineHeight.toDouble())
            .put("cursor", cursor)
            .put("ligatures", ligatures)
}

internal data class AccountInfo(
    val status: String = "guest",
    val message: String = "",
    val busy: Boolean = false,
    val retry: Boolean = false,
    val canLogin: Boolean = false,
    val canRetry: Boolean = false,
    val canLogout: Boolean = false,
    val emailHint: String = "",
    val providers: List<String> = emptyList(),
    val linkable: List<String> = emptyList(),
    val linkProvider: String = "",
    val linkCode: String = "",
    val emailEnabled: Boolean = false,
    val expiresAt: Long = 0,
) {
    companion object {
        fun read(json: JSONObject?): AccountInfo {
            if (json == null) return AccountInfo()
            val providers = json.optJSONArray("providers") ?: JSONArray()
            val linkable = json.optJSONArray("linkable") ?: JSONArray()
            return AccountInfo(
                status = json.optString("status", "guest"),
                message = json.optString("message"),
                busy = json.optBoolean("busy"),
                retry = json.optBoolean("retry"),
                canLogin = json.optBoolean("can_login"),
                canRetry = json.optBoolean("can_retry"),
                canLogout = json.optBoolean("can_logout"),
                emailHint = json.optString("email_hint"),
                providers = List(providers.length()) { providers.getString(it) },
                linkable = List(linkable.length()) { linkable.getString(it) },
                linkProvider = json.optString("link_provider"),
                linkCode = json.optString("link_code"),
                emailEnabled = json.optBoolean("email_enabled"),
                expiresAt = json.optLong("expires_at"),
            )
        }
    }
}

// The selected peer path and the relay's availability are distinct.
internal data class ConnectionPath(
    val path: String = "unknown",
    val node: String = "",
    val rttMs: Long? = null,
    val relay: String = "disabled",
) {
    companion object {
        fun read(json: JSONObject): ConnectionPath {
            val link = json.optJSONObject("link")
            return ConnectionPath(
                path = link?.optString("path").orEmpty(),
                node = link?.optString("node").orEmpty(),
                rttMs = link?.optLong("rtt_ms")?.takeIf { it > 0 },
                relay = json.optJSONObject("relay_status")?.optString("state") ?: "disabled",
            )
        }
    }
}

// Never expose the transport credential in a UI or saved-instance-state object.
internal data class Workspace(
    val connection: String = "loading",
    val computer: String = "",
    val verification: String = "",
    val recoverable: List<String> = emptyList(),
    val preview: Pair<String, String>? = null,
    val relayUrl: String = "",
    val relayTarget: String = "",
    val link: ConnectionPath = ConnectionPath(),
    val retryAtMs: Long? = null,
    val retrying: Boolean = false,
    val relayUpdating: Boolean = false,
    val officialRelay: Boolean = false,
    val busy: Boolean = false,
    val error: String = "",
    val sessions: List<Session> = emptyList(),
    val active: String = "",
    val confirmClose: String = "",
    val closePrompt: ClosePrompt? = null,
    val delivery: DeliveryReview? = null,
    val entries: List<Entry> = emptyList(),
    val screen: String = "",
    val choices: ModelChoices = ModelChoices(),
    val runs: List<Run> = emptyList(),
    val cursor: Int = -1,
    val draft: String = "",
    val recipient: String = "",
    val terminal: Boolean = false,
    val terminalReady: Boolean = false,
    val agents: List<String> = emptyList(),
    val hosts: List<Host> = emptyList(),
    val prefs: Preferences = Preferences(),
    val account: AccountInfo = AccountInfo(),
    val cloud: SyncState? = null,
    val syncCheck: String = "",
    val syncLogin: String = "",
    val syncSignedIn: Boolean = false,
    val syncStatus: String = "",
    val syncPreview: String = "",
    val revision: Long = 0,
) {
    val connected
        get() = connection == "connected"

    val paired
        get() = connected || connection in setOf("connecting", "offline", "relay_expired", "unavailable")

    val canRenew
        get() = !busy && !retrying && relayUrl.isNotBlank() &&
            connection in setOf("offline", "relay_expired", "unavailable")

    val current
        get() = sessions.firstOrNull { it.id == active }

    val target
        get() = sessions.firstOrNull { it.id == recipient }

    val writable
        get() = connected && current?.online == true && !busy

    fun suffix(s: Session): String {
        val matching =
            sessions.filter { it.host == s.host && it.cwd == s.cwd && it.label == s.label }
        val n = matching.indexOfFirst { it.id == s.id }
        return if (matching.size > 1 && n >= 0) "#" + (n + 1) else ""
    }

    // Keep an explicit destination even if it goes offline while the picker opens.
    fun newSessionHost(requested: String?): String =
        requested ?: current?.host ?: hosts.firstOrNull { it.online }?.name.orEmpty()

    fun agentsFor(host: String): List<String> =
        hosts.firstOrNull { it.name == host }?.agents
            ?: if (current?.host.orEmpty() == host) agents else emptyList()

    fun defaultAgent(host: String): String? {
        val kinds = agentsFor(host)
        val hostDefault = hosts.firstOrNull { it.name == host }?.defaultAgent
        return prefs.defaultAgents[host]?.takeIf { it in kinds }
            ?: hostDefault?.takeIf { it in kinds }
            ?: kinds.singleOrNull()
    }

    fun initialProgram(host: String, available: List<String>): String =
        defaultAgent(host)?.takeIf { it in available }
            ?: available.firstOrNull { it == "codex" }
            ?: available.firstOrNull { it != "terminal" }
            ?: "terminal"

    companion object {
        fun read(json: JSONObject): Workspace {
            val prefs = json.getJSONObject("prefs")
            val agents = json.getJSONArray("agents")
            return Workspace(
                connection = json.getString("connection"),
                computer = json.getString("computer"),
                verification = json.optString("verification"),
                recoverable = json.optJSONArray("recoverable")?.let { ids ->
                    List(ids.length()) { ids.getString(it) }
                }.orEmpty(),
                preview = json.optJSONObject("preview")?.let { it.getString("id") to it.getString("text") },
                relayUrl = json.optString("relay_url"),
                relayTarget = json.optString("relay_target"),
                link = ConnectionPath.read(json),
                retryAtMs = json.optLong("retry_at_ms").takeIf { it > 0 },
                retrying = json.optBoolean("retrying"),
                relayUpdating = json.optBoolean("relay_updating"),
                officialRelay = json.optBoolean("official_relay"),
                busy = json.getBoolean("busy"),
                error = json.optString("error"),
                sessions =
                    json.getJSONArray("sessions").objects { s ->
                        Session(
                            s.getString("id"),
                            s.optString("title"),
                            s.optString("cwd"),
                            s.optString("host"),
                            s.getString("kind"),
                            s.getString("status"),
                            s.getBoolean("online"),
                            s.getBoolean("unread"),
                        )
                    },
                active = json.optString("active"),
                confirmClose = json.optString("confirm_close"),
                closePrompt = json.optJSONObject("close_prompt")?.let {
                    ClosePrompt(it.getBoolean("task"), it.getString("input"))
                },
                delivery = json.optJSONObject("delivery")?.let {
                    DeliveryReview(it.getLong("ticket"), it.getString("target"),
                        it.getString("caption"), it.getString("text"))
                },
                entries =
                    json.getJSONArray("entries").objects { e ->
                        Entry(
                            e.getString("role"),
                            e.getString("text"),
                            e.optString("detail"),
                            e.optInt("added", -1).takeIf { it >= 0 },
                            e.optInt("removed", -1).takeIf { it >= 0 },
                        )
                    },
                screen = json.optString("screen"),
                choices = ModelChoices.read(json.optJSONObject("choices")),
                runs =
                    json
                        .optJSONArray("runs")
                        ?.objects { r ->
                            Run(
                                r.getInt("start"),
                                r.getInt("end"),
                                r.optInt("fg", -1),
                                r.optInt("bg", -1),
                                r.optBoolean("bold"),
                                r.optBoolean("italic"),
                                r.optBoolean("underline"),
                                r.optBoolean("inverse"),
                            )
                        }
                        .orEmpty(),
                cursor = json.optInt("cursor", -1),
                draft = json.optString("draft"),
                recipient = json.optString("recipient"),
                terminal = json.getBoolean("terminal"),
                terminalReady = json.optBoolean("terminal_ready"),
                hosts =
                    json
                        .optJSONArray("hosts")
                        ?.objects { h ->
                            val kinds = h.optJSONArray("agents") ?: JSONArray()
                            Host(
                                h.getString("name"),
                                h.getBoolean("online"),
                                List(kinds.length()) { kinds.getString(it) },
                                h.optString("label"),
                                h.optString("default_agent").takeIf {
                                    !h.isNull("default_agent") && it.isNotBlank()
                                },
                            )
                        }
                        .orEmpty(),
                agents = List(agents.length()) { agents.getString(it) },
                prefs =
                    Preferences(
                        prefs.getString("language"),
                        prefs.getString("theme"),
                        prefs.getInt("chat_size").coerceIn(Preferences.chatSizes),
                        prefs.getInt("terminal_size").coerceIn(Preferences.terminalSizes),
                        prefs.getBoolean("send_on_enter"),
                        prefs.optDouble("line_height", 1.5).toFloat(),
                        prefs.optString("cursor", "block"),
                        prefs.optBoolean("ligatures"),
                        prefs.optBoolean("restore", true),
                        prefs.optBoolean("confirm", true),
                        prefs.optBoolean("start_terminal"),
                        prefs
                            .optJSONObject("default_agents")
                            ?.let { defaults ->
                                defaults.keys().asSequence().associateWith {
                                    defaults.getString(it)
                                }
                            }
                            .orEmpty(),
                    ),
                account = AccountInfo.read(json.optJSONObject("account")),
                cloud = json.optJSONObject("cloud")?.let { SyncState.read(it) },
                syncCheck = json.optString("sync_check"),
                syncLogin = json.optString("sync_login"),
                syncSignedIn = json.optBoolean("sync_signed_in"),
                syncStatus = json.optString("sync_status"),
                syncPreview = json.optString("sync_preview"),
                revision = json.getLong("revision"),
            )
        }
    }
}

internal inline fun <T> JSONArray.objects(read: (JSONObject) -> T): List<T> =
    List(length()) { read(getJSONObject(it)) }

internal fun program(kind: String): String =
    when (kind) {
        "codex" -> "Codex"
        "pi" -> "Pi"
        "claude" -> "Claude Code"
        else -> "Terminal"
    }
