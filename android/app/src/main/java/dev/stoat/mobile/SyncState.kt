package dev.stoat.mobile

import org.json.JSONObject

// Native views receive no account identifier, sync checkpoint or key bindings.
internal data class SyncState(
    val epoch: Long,
    val status: String,
    val automatic: Boolean = false,
    val pendingLocal: Boolean = false,
    val revision: Long = 0,
    val syncedAt: Long = 0,
    val wakeMs: Long? = null,
    val review: SyncReview? = null,
    val history: SyncHistory? = null,
) {
    val busy get() = status == "checking" || status == "uploading"
    val blocksFile get() = busy || review != null || history != null

    companion object {
        fun read(json: JSONObject) = SyncState(
            epoch = json.getLong("epoch"),
            status = json.getString("status"),
            automatic = json.getBoolean("automatic"),
            pendingLocal = json.getBoolean("pending_local"),
            revision = json.optLong("revision"),
            syncedAt = json.optLong("synced_at"),
            wakeMs = json.optLong("wake_ms").takeIf { it > 0 },
            review = json.optJSONObject("review")?.let {
                SyncReview(
                    it.getLong("id"), it.getString("reason"), it.getLong("revision"),
                    it.optLong("history_revision").takeIf { n -> n > 0 },
                    it.getJSONArray("changes").objects(::readChange),
                    it.getJSONArray("cloud_changes").objects(::readChange),
                    it.getBoolean("can_confirm"),
                )
            },
            history = json.optJSONObject("history")?.let {
                SyncHistory(
                    it.getString("status"), it.optLong("id"), it.optBoolean("enabled"),
                    it.optLong("current_revision"), it.optString("error"),
                    it.optJSONArray("versions")?.objects { v ->
                        SyncVersion(v.getLong("revision"), v.getLong("archived_at"), v.getLong("expires_at"))
                    }.orEmpty(),
                )
            },
        )

        private fun readChange(json: JSONObject) = SyncChange(
            json.getString("field"), json.getString("title"),
            json.getString("local"), json.getString("cloud"),
            json.optString("choice").takeIf { !json.isNull("choice") },
            json.getBoolean("conflict"),
        )
    }
}

internal data class SyncReview(
    val id: Long,
    val reason: String,
    val revision: Long,
    val historyRevision: Long?,
    val changes: List<SyncChange>,
    val cloudChanges: List<SyncChange>,
    val canConfirm: Boolean,
)

internal data class SyncChange(
    val field: String,
    val title: String,
    val local: String,
    val cloud: String,
    val choice: String?,
    val conflict: Boolean,
)

internal data class SyncHistory(
    val status: String,
    val id: Long,
    val enabled: Boolean,
    val currentRevision: Long,
    val error: String,
    val versions: List<SyncVersion>,
)

internal data class SyncVersion(val revision: Long, val archivedAt: Long, val expiresAt: Long)

// A signed-out, unpaired device with no outstanding work has no periodic wake.
internal fun Workspace.nextDelay(nowMs: Long = System.currentTimeMillis(), linkWakeMs: Long? = null): Long? {
    val terminalDelay = when {
        linkWakeMs != null -> linkWakeMs.takeIf { it > 0L }
        connected && terminal -> 120L
        busy || connection in setOf("connecting", "pairing", "connected") -> 400L
        connection == "offline" -> 2_000L
        else -> null
    }
    return listOfNotNull(
        terminalDelay,
        cloud?.wakeMs?.coerceAtLeast(50L),
        if (account.busy) 250L else null,
        if (account.retry) 5_000L else null,
        if (syncSignedIn) (account.expiresAt * 1000L - nowMs + 1000L).coerceAtLeast(60_000L) else null,
    ).minOrNull()
}
