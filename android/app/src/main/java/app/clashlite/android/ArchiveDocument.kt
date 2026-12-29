package app.clashlite.android

import android.content.Context
import android.net.Uri
import app.clashlite.R
import java.io.File
import java.io.OutputStream
import kotlinx.coroutines.*

internal const val BackupLimit = 32L * 1024 * 1024

// The service owns temporary files. The UI may only stream an issued export into the SAF URI.
internal fun exportFile(cache: File, name: String, length: Long): File {
    require(length in 1..BackupLimit)
    require(name.matches(Regex("export-[A-Za-z0-9_-]{1,80}\\.json")))
    val folder = File(cache.canonicalFile, "backup-export")
    val source = File(folder, name)
    require(source.canonicalFile == source && source.isFile && source.length() == length)
    return source
}

internal fun transferArchive(file: File, expected: Long, stream: OutputStream) {
    require(expected in 1..BackupLimit)
    file.inputStream().use { input ->
        val buffer = ByteArray(65536)
        var remaining = expected
        while (remaining > 0) {
            val size = input.read(buffer, 0, minOf(remaining, buffer.size.toLong()).toInt())
            check(size > 0)
            stream.write(buffer, 0, size)
            remaining -= size
        }
        check(input.read() == -1)
        stream.flush()
    }
}

internal suspend fun ServiceClient.exportBackup(context: Context, uri: Uri, links: Boolean) {
    if (uri.scheme != "content" || uri.authority.isNullOrBlank()) {
        problem(context.getString(R.string.mobile_bad_document))
        return
    }
    val response = request("backup_export", "links" to links) ?: return
    if (response.has("issue")) {
        problem(response.text("issue"))
        return
    }
    val token = response.getLong("token")
    try {
        val bytes = response.getLong("size")
        withContext(Dispatchers.IO) {
            val source = exportFile(context.cacheDir, response.text("file"), bytes)
            checkNotNull(context.contentResolver.openOutputStream(uri, "wt")).use { transferArchive(source, bytes, it) }
        }
        val skipped = response.getInt("skipped")
        if (skipped == 0) success(context.getString(R.string.archive_written))
        else say(context.getString(R.string.archive_skipped, response.optInt("profiles"), skipped))
    } finally {
        withContext(NonCancellable) { request("backup_drop", "token" to token) }
    }
}
