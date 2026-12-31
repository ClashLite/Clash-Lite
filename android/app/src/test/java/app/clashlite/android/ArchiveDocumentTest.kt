package app.clashlite.android

import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.OutputStream
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class ArchiveDocumentTest {
    @get:Rule val temp = TemporaryFolder()

    @Test fun onlyPrivateMatchingRegularFilesAreReadable() {
        val dir = temp.newFolder("backup-export")
        val f = File(dir, "export-ABC123.json").apply { writeText("safe") }
        assertEquals(f.canonicalFile, exportFile(temp.root, f.name, 4))
        listOf("wrong.json", "../" + f.name, f.absolutePath, "export-.json", "export-a/b.json").forEach {
            assertTrue(runCatching { exportFile(temp.root, it, 4) }.isFailure)
        }
        listOf(-1L, 0L, 3L, 5L, BackupLimit + 1L).forEach {
            assertTrue(runCatching { exportFile(temp.root, f.name, it) }.isFailure)
        }
    }

    @Test fun copyUsesExactReportedSizeAndDetectsWriteFailures() {
        val payload = ByteArray(65537) { (it % 255).toByte() }
        val file = temp.newFile().apply { writeBytes(payload) }
        val out = ByteArrayOutputStream()
        transferArchive(file, file.length(), out)
        assertArrayEquals(payload, out.toByteArray())
        for (size in listOf(0L, file.length() - 1, file.length() + 1, BackupLimit + 1)) {
            assertTrue(runCatching { transferArchive(file, size, ByteArrayOutputStream()) }.isFailure)
        }
        val broken = object : OutputStream() {
            override fun write(b: Int) { throw IOException("provider failed") }
        }
        assertTrue(runCatching { transferArchive(file, file.length(), broken) }.exceptionOrNull() is IOException)
    }
}
