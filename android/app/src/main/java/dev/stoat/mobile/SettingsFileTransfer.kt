package dev.stoat.mobile

import android.content.ClipData
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.core.content.FileProvider
import java.io.File
import java.io.InputStream
import java.nio.ByteBuffer
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class SettingsShareProvider : FileProvider()

internal object SettingsDocument {
    const val name = "stoat-settings.json"
    const val mime = "application/json"
    const val limit = 16 * 1024

    // Some document providers cannot report their size. Bound the stream
    // itself and reject partial reads and invalid UTF-8 before calling Rust.
    fun read(stream: InputStream): String {
        val bytes = ByteArray(limit + 1)
        try {
            var size = 0
            while (size < bytes.size) {
                val count = stream.read(bytes, size, bytes.size - size)
                if (count < 0) break
                require(count > 0)
                size += count
            }
            require(size in 1..limit)
            return Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(bytes, 0, size)).toString()
        } finally {
            bytes.fill(0)
        }
    }

    fun save(resolver: ContentResolver, uri: Uri, json: String) {
        require(uri.scheme == ContentResolver.SCHEME_CONTENT)
        val bytes = json.toByteArray()
        require(bytes.size in 1..limit)
        // ACTION_CREATE_DOCUMENT normally creates an empty, uniquely named file.
        // A provider returning a populated document must not cause a truncation.
        resolver.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)?.use { cursor ->
            if (cursor.moveToFirst() && !cursor.isNull(0)) require(cursor.getLong(0) <= 0)
        }
        checkNotNull(resolver.openOutputStream(uri)).use { it.write(bytes) }
    }

    fun share(context: Context, json: String): Intent {
        val directory = File(context.cacheDir, "settings-share")
        check(directory.isDirectory || directory.mkdir())
        val cutoff = System.currentTimeMillis() - 24 * 60 * 60 * 1000L
        directory.listFiles()?.filter { it.lastModified() < cutoff }?.forEach { it.delete() }
        val file = File.createTempFile("settings-", ".json", directory)
        try {
            file.writeText(json)
            val uri = FileProvider.getUriForFile(context, "${context.packageName}.settings", file, name)
            return Intent(Intent.ACTION_SEND).apply {
                type = mime
                putExtra(Intent.EXTRA_STREAM, uri)
                clipData = ClipData.newRawUri(name, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
        } catch (error: Exception) {
            file.delete()
            throw error
        }
    }
}

// Keep document I/O off both the main thread and the terminal's ordered
// command queue. The ViewModel owns the transfer across activity recreation.
internal class SettingsFileTransfer(
    private val context: Context,
    private val scope: CoroutineScope,
    private val review: (String) -> Unit,
) {
    enum class Status { Idle, Busy, Saved, Copied, ReadError, WriteError, ShareError }
    private val state = MutableStateFlow(Status.Idle)
    val status = state.asStateFlow()

    fun report(next: Status = Status.Idle) {
        if (state.value != Status.Busy) state.value = next
    }

    private fun transfer(error: Status, block: suspend () -> Status) {
        if (state.value == Status.Busy) return
        state.value = Status.Busy
        scope.launch {
            state.value = try {
                block()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                error
            }
        }
    }

    fun read(uri: Uri, onFailure: () -> Unit) = transfer(Status.ReadError) {
        try {
            val json = withContext(Dispatchers.IO) {
                require(uri.scheme == ContentResolver.SCHEME_CONTENT)
                checkNotNull(context.contentResolver.openInputStream(uri)).use(SettingsDocument::read)
            }
            review(json)
            Status.Idle
        } catch (error: Exception) {
            onFailure()
            throw error
        }
    }

    fun save(uri: Uri, json: String) = transfer(Status.WriteError) {
        withContext(Dispatchers.IO) { SettingsDocument.save(context.contentResolver, uri, json) }
        Status.Saved
    }

    fun share(json: String) = transfer(Status.ShareError) {
        val intent = withContext(Dispatchers.IO) { SettingsDocument.share(context, json) }
        context.startActivity(Intent.createChooser(intent, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        Status.Idle
    }
}
