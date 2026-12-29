package app.clashlite.android

import android.content.Context
import android.os.CancellationSignal
import android.provider.OpenableColumns
import app.clashlite.R
import java.io.File
import java.io.FileNotFoundException
import java.io.InputStream
import java.util.concurrent.*
import java.util.concurrent.atomic.AtomicReference
import kotlin.coroutines.resume
import kotlinx.coroutines.*
import kotlinx.coroutines.CancellationException

// A content provider may block before returning a stream. Bound outstanding reads and
// detach the UI timeout from the provider thread, including cancellation before open.
private val readers = ThreadPoolExecutor(0, 2, 10, TimeUnit.SECONDS, SynchronousQueue()) { job ->
    Thread(job, "clashlite-document").apply { isDaemon = true }
}
private class DocumentFailure(val messageId: Int) : Exception()

private enum class DocumentUse { Profile, Backup, Migration }

private class SelectedStream(private val context: Context, private val pick: Pick, private val use: DocumentUse) {
    private val signal = CancellationSignal()
    private val stream = AtomicReference<InputStream?>()
    private val pending = AtomicReference<File?>()

    private fun open(): File {
        val uri = pick.uri
        if (uri.scheme != "content" || uri.authority.isNullOrBlank()) throw DocumentFailure(R.string.mobile_bad_document)
        val resolver = context.contentResolver
        val limit = if (use != DocumentUse.Profile) BackupLimit else (if (pick.image) 16L else 8L) * 1024L * 1024L
        val displayName = OpenableColumns.DISPLAY_NAME
        val size = OpenableColumns.SIZE
        var label: String? = null
        try {
            resolver.query(uri, arrayOf(displayName, size), null, null, null, signal)?.use {
                if (it.moveToFirst()) {
                    val i = it.getColumnIndex(displayName)
                    val n = it.getColumnIndex(size)
                    if (i >= 0) label = it.getString(i)
                    if (n >= 0 && !it.isNull(n) && it.getLong(n) > limit) throw DocumentFailure(R.string.mobile_large)
                }
            }
        } catch (_: IllegalArgumentException) {
            // Some providers do not implement the optional metadata query.
        } catch (_: UnsupportedOperationException) { }
        signal.throwIfCanceled()
        val name = DocumentCache.sanitizeFileName(label).let {
            if (use == DocumentUse.Backup) "restore-backup.json" else if (pick.image) "qr.png" else if ('.' in it) it else "$it.yaml"
        }
        val dir = File(context.cacheDir, "picked")
        check(dir.isDirectory || dir.mkdirs())
        val dest = File(dir, "${System.currentTimeMillis()}-$name")
        check(dest.createNewFile())
        pending.set(dest)
        signal.throwIfCanceled()
        val oversized = booleanArrayOf(false)
        val fd = resolver.openAssetFileDescriptor(uri, "r", signal) ?: throw FileNotFoundException()
        fd.use { asset ->
            if (asset.declaredLength > limit) throw DocumentFailure(R.string.mobile_large)
            asset.createInputStream().use { input ->
                stream.set(input)
                signal.throwIfCanceled()
                return DocumentCache.stage(input, dest, oversized, limit)
                    ?: throw DocumentFailure(if (oversized[0]) R.string.mobile_large else R.string.mobile_storage)
            }
        }
    }

    suspend fun read(): File = suspendCancellableCoroutine { result ->
        val worker = try {
            readers.submit {
                try {
                    result.resume(open())
                } catch (e: Exception) {
                    result.resumeWith(Result.failure(e))
                } finally {
                    stream.set(null)
                    if (result.isCancelled) discard()
                }
            }
        } catch (_: RejectedExecutionException) {
            result.resumeWith(Result.failure(DocumentFailure(R.string.mobile_busy)))
            return@suspendCancellableCoroutine
        }
        result.invokeOnCancellation {
            worker.cancel(true)
            Dispatchers.IO.dispatch(kotlin.coroutines.EmptyCoroutineContext) {
                runCatching { signal.cancel() }
                runCatching { stream.getAndSet(null)?.close() }
                discard()
            }
        }
    }

    fun transferred() { pending.set(null) }
    fun discard() { pending.getAndSet(null)?.delete() }
}

/** The selected stream stays in private cache. Only its basename crosses Binder. */
internal suspend fun ServiceClient.importDocument(context: Context, pick: Pick): String? =
    consumeDocument(context, pick, DocumentUse.Profile)?.text("text")?.takeIf { it.isNotBlank() }

internal suspend fun ServiceClient.previewBackup(context: Context, uri: android.net.Uri): org.json.JSONObject? =
    consumeDocument(context, Pick(uri, false), DocumentUse.Backup)

internal suspend fun ServiceClient.previewMigration(context: Context, uri: android.net.Uri): org.json.JSONObject? =
    consumeDocument(context, Pick(uri, false), DocumentUse.Migration)

private suspend fun ServiceClient.consumeDocument(context: Context, pick: Pick, use: DocumentUse): org.json.JSONObject? {
    val source = SelectedStream(context.applicationContext, pick, use)
    try {
        val file = withTimeout(30_000) { source.read() }
        currentCoroutineContext().ensureActive()
        return withContext(NonCancellable) {
            val op = when (use) {
                DocumentUse.Profile -> if (pick.image) "decode_image" else "import_file"
                DocumentUse.Backup -> "backup_preview"
                DocumentUse.Migration -> "migration_file"
            }
            val response = request(op, "file" to file.name)
            if (response != null) source.transferred()
            else if (!ready) problem(context.getString(R.string.mobile_service_failed))
            response
        }
    } catch (e: CancellationException) {
        if (e !is TimeoutCancellationException) throw e
        problem(context.getString(R.string.mobile_document_timeout))
    } catch (e: Exception) {
        problem(context.getString(when (e) {
            is DocumentFailure -> e.messageId
            is SecurityException, is FileNotFoundException -> R.string.mobile_bad_document
            else -> R.string.mobile_storage
        }))
    } finally {
        withContext(NonCancellable + Dispatchers.IO) { source.discard() }
    }
    return null
}
