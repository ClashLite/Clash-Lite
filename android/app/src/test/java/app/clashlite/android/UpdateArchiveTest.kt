package app.clashlite.android

import java.io.File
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
