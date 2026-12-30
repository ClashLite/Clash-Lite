package app.clashlite.android

import java.io.File
import java.io.FileNotFoundException
import java.nio.file.Files
import java.util.zip.ZipEntry
import java.util.zip.ZipFile
import java.util.zip.ZipOutputStream
import org.junit.Assert.*
import org.junit.Test

class UpdateArchiveTest {
    private val runtime = "libclashlite_android_ffi.so"
    private val core = listOf("libconcord.so", "libconcord_mobile.so", "liblite.so", "libenhance.so")
    private fun accepts(files: List<String>, version: String = "0.7.0", abi: String = "arm64-v8a"): Boolean {
        val file = File.createTempFile("fixture-", ".apk")
        return try {
            ZipOutputStream(file.outputStream()).use { zip ->
                files.forEach { name ->
                    zip.putNextEntry(ZipEntry("lib/arm64-v8a/$name"))
                    zip.write(byteArrayOf(1))
                    zip.closeEntry()
                }
            }
            ZipFile(file).use { UpdateArchive.supports(it, "ClashLite-0.7.0-android-arm64-v8a.apk", version, arrayOf(abi)) }
        } finally { file.delete() }
    }

    @Test fun systemAliasIsAllowedOnlyAboveTheUpdatesDirectory() {
        val files = Files.createTempDirectory("update-private").toFile().canonicalFile
        val dir = File(files, "updates")
        val name = "ClashLite-0.6.3-android-arm64-v8a.apk"
        val apk = File(dir, name)
        try {
            assertTrue(dir.mkdir())
            assertTrue(apk.createNewFile())
            // Also runs on Windows hosts without permission to create symlinks.
            val alias = File(files, "updates/..")
            assertEquals(apk, UpdateArchive.resolve(alias, name))
            for (invalid in listOf("../$name", "updates/$name", "$name.tmp", "", null)) {
                assertThrows(FileNotFoundException::class.java) { UpdateArchive.resolve(alias, invalid) }
            }
            assertTrue(apk.delete())
            // Hosts that support symlinks also exercise actual redirected files.
            val target = File(files, "other.apk")
            assertTrue(target.createNewFile())
            try {
                if (runCatching { Files.createSymbolicLink(apk.toPath(), target.toPath()) }.isSuccess) {
                    assertThrows(FileNotFoundException::class.java) { UpdateArchive.resolve(files, name) }
                    Files.delete(apk.toPath())
                    assertTrue(dir.delete())
                    val other = File(files, "other")
                    val otherApk = File(other, name)
                    try {
                        assertTrue(other.mkdir())
                        assertTrue(otherApk.createNewFile())
                        Files.createSymbolicLink(dir.toPath(), other.toPath())
                        assertThrows(FileNotFoundException::class.java) { UpdateArchive.resolve(files, name) }
                    } finally {
                        Files.deleteIfExists(dir.toPath())
                        otherApk.delete()
                        other.delete()
                    }
                }
            } finally {
                target.delete()
            }
            assertThrows(FileNotFoundException::class.java) { UpdateArchive.resolve(alias, name) }
        } finally {
            apk.delete()
            dir.delete()
            files.delete()
        }
    }

    @Test fun matchingComposeRuntimeAcceptedWithoutNsh() {
        assertTrue(accepts(core + runtime))
        assertTrue(accepts(core + "libnsh.so"))
        assertFalse(accepts(core))
        assertFalse(accepts(core + runtime + "libnsh.so"))
        core.forEach { assertFalse(accepts(core - it + runtime)) }
    }
    @Test fun mislabeledApkNotAccepted() {
        assertFalse(accepts(core + runtime, abi = "x86_64"))
        assertFalse(accepts(core + runtime, version = "0.7.1"))
        assertFalse(accepts(emptyList()))
    }
}
