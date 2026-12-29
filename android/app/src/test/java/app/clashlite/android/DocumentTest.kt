package app.clashlite.android

import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.ByteArrayInputStream
import java.io.IOException
import java.io.InputStream

class DocumentTest {
    @get:Rule val folder = TemporaryFolder()

    @Test fun labelCannotChangeDirectoryOrHideExtension() {
        val label = DocumentCache.sanitizeFileName("..\\a/\u202e\n文件.yaml")
        assertFalse(label.any { it in "/\\\n\u202e" })
        assertFalse(".." in label)
        val long = DocumentCache.sanitizeFileName("中🟦".repeat(101) + ".yaml")
        assertTrue(long.endsWith(".yaml"))
        assertTrue(long.toByteArray().size <= 230)
        assertFalse(long.first().isLowSurrogate())
    }

    @Test fun stageAllowsExactLimitAndDeletesPartialInput() {
        for (size in listOf(65535, 65536, 65537)) {
            val file = folder.newFile()
            val tooLarge = booleanArrayOf(false)
            val written = DocumentCache.stage(ByteArrayInputStream(ByteArray(size)), file, tooLarge, 65536L)
            assertEquals(size > 65536, tooLarge[0])
            assertEquals(size > 65536, written == null)
            assertEquals(size <= 65536, file.exists())
            if (file.exists()) assertEquals(size.toLong(), file.length())
        }
    }

    @Test fun readFailureSupportsRetryWithoutLeakingPartialFile() {
        val bad = object : InputStream() {
            override fun read(): Int = throw IOException("interrupted")
        }
        val file = folder.newFile()
        val tooLarge = booleanArrayOf(false)
        assertNull(DocumentCache.stage(bad, file, tooLarge, 12L))
        assertFalse(tooLarge[0])
        assertFalse(file.exists())
        assertEquals(file, DocumentCache.stage("ok".byteInputStream(), file, tooLarge, 12L))
        assertEquals("ok", file.readText())
    }

    @Test fun sharedTextIsBoundedByUtf8Bytes() {
        assertTrue(IncomingShare.text(" ") is IncomingShare.Error)
        assertTrue(IncomingShare.text("中".repeat(16385)) is IncomingShare.Error)
        val text = IncomingShare.text("  https://qa.invalid/  ")
        assertEquals("https://qa.invalid/", (text as IncomingShare.Text).value)
    }
}
