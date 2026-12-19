package io.github.caocaochan.hanstat

import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.backupExport
import io.github.caocaochan.hanstat.readerbridge.backupStage
import io.github.caocaochan.hanstat.readerbridge.backupInspect
import io.github.caocaochan.hanstat.readerbridge.backupProfileJson
import java.io.File
import java.nio.file.Files
import java.util.UUID
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class Phase9Test {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    @Test fun notebookEditsAndDeletesConvergeWithoutChangingContext() {
        val names = listOf("phase9-a-${UUID.randomUUID()}.db", "phase9-b-${UUID.randomUUID()}.db")
        val a = SavedWordsStore(context, names[0])
        val b = SavedWordsStore(context, names[1])
        try {
            a.saveWord("book", "word", mapOf("sentence" to "Captured context", "language" to "en"), 100)
            b.mergeSyncJson(requireNotNull(a.exportSyncJson()))
            a.saveWord("book", "word", mapOf("sentence" to "Captured context", "language" to "en", "custom_definition" to "Personal note"), 101)
            b.mergeSyncJson(requireNotNull(a.exportSyncJson()))
            assertEquals("Personal note", b.list().single().fields["custom_definition"])
            assertEquals("Captured context", b.list().single().fields["sentence"])
            val stale = requireNotNull(a.exportSyncJson())
            a.deleteWord("word", 102)
            b.mergeSyncJson(requireNotNull(a.exportSyncJson()))
            b.mergeSyncJson(stale)
            assertTrue(b.list().isEmpty())
            assertTrue(requireNotNull(b.exportSyncJson()).getJSONObject("deleted").getLong("word") > 0)
        } finally { a.close(); b.close(); names.forEach { context.deleteDatabase(it) } }
    }
    @Test fun portableBackupStreamsAndRestoresInScratchStorage() {
        val root = Files.createTempDirectory(context.cacheDir.toPath(), "phase9-backup-").toFile()
        try {
            val text = File(root, "book.txt").apply { outputStream().use { out -> repeat(64) { out.write(ByteArray(65536) { 7 }) } } }
            val profile = File(root, "profile.json").apply {
                writeText(backupProfileJson(JSONObject().put("settings", JSONObject())
                    .put("books", JSONArray()).put("sessions", JSONArray()).put("tombstones", JSONObject()).toString()))
            }
            val sources = JSONArray()
                .put(JSONObject().put("path", "profile.json").put("scope", "profile").put("source", profile.path))
                .put(JSONObject().put("path", "books/id/book.txt").put("scope", "books").put("source", text.path))
            val archive = File(root, "test.yedubak")
            backupExport(archive.path, "android-test", sources.toString())
            assertEquals(2, JSONObject(backupInspect(archive.path)).getJSONArray("files").length())
            val stage = File(root, "verified")
            backupStage(archive.path, stage.path)
            assertEquals(text.length(), File(stage, "books/id/book.txt").length())
            assertEquals(profile.readText(), File(stage, "profile.json").readText())
        } finally { root.deleteRecursively() }
    }

    @Test fun tamperedBackupIsRejectedBeforeStaging() {
        val root = Files.createTempDirectory(context.cacheDir.toPath(), "phase9-tamper-").toFile()
        try {
            val text = File(root, "book.txt").apply { writeText("Original content") }
            val profile = File(root, "profile.json").apply {
                writeText(backupProfileJson(JSONObject().put("settings", JSONObject())
                    .put("books", JSONArray()).put("sessions", JSONArray()).put("tombstones", JSONObject()).toString()))
            }
            val sources = JSONArray()
                .put(JSONObject().put("path", "profile.json").put("scope", "profile").put("source", profile.path))
                .put(JSONObject().put("path", "books/id/book.txt").put("scope", "books").put("source", text.path))
            val archive = File(root, "good.yedubak")
            backupExport(archive.path, "android-test", sources.toString())
            // Corrupt a byte inside the stored book entry payload while preserving ZIP framing?
            // Simpler: rewrite the ZIP with a mismatched manifest SHA-256.
            val bad = File(root, "tampered.yedubak")
            val inspected = JSONObject(backupInspect(archive.path))
            inspected.getJSONArray("files").getJSONObject(1).put("sha256", "0".repeat(64))
            java.util.zip.ZipOutputStream(bad.outputStream()).use { zos ->
                fun putStored(name: String, bytes: ByteArray) {
                    val crc = java.util.zip.CRC32().apply { update(bytes) }.value
                    val entry = java.util.zip.ZipEntry(name).apply {
                        method = java.util.zip.ZipEntry.STORED
                        size = bytes.size.toLong()
                        compressedSize = bytes.size.toLong()
                        this.crc = crc
                    }
                    zos.putNextEntry(entry)
                    zos.write(bytes)
                    zos.closeEntry()
                }
                putStored("profile.json", profile.readBytes())
                putStored("books/id/book.txt", text.readBytes())
                putStored("manifest.json", inspected.toString().toByteArray(Charsets.UTF_8))
            }
            val badStage = File(root, "bad-stage")
            var threw = false
            try {
                backupStage(bad.path, badStage.path)
            } catch (_: Throwable) {
                threw = true
            }
            assertTrue("Tampered SHA-256 must be rejected", threw)
            assertFalse("Failed stage directory must not remain", badStage.exists())
        } finally { root.deleteRecursively() }
    }
}

