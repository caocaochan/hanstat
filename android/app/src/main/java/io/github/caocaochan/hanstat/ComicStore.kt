package io.github.caocaochan.hanstat

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import io.github.caocaochan.hanstat.readerbridge.ComicAdded
import io.github.caocaochan.hanstat.readerbridge.ComicDocument
import io.github.caocaochan.hanstat.readerbridge.ComicDocuments
import io.github.caocaochan.hanstat.readerbridge.ComicEntry
import io.github.caocaochan.hanstat.readerbridge.ComicList
import io.github.caocaochan.hanstat.readerbridge.ComicProgress
import io.github.caocaochan.hanstat.readerbridge.ComicShelf
import io.github.caocaochan.hanstat.readerbridge.OpenComic
import io.github.caocaochan.hanstat.readerbridge.comicBackupName
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException

/** A comic that can only be added as a copy, waiting for the user's yes. */
internal data class ComicToCopy(val uri: Uri, val name: String, val bytes: Long, val read: Boolean = false)

/**
 * The comics on this device (docs/comics-plan.md §6). Documents stay where they are; 夜读 keeps
 * the permission to open them again. All calls block.
 */
internal class ComicStore(private val context: Context) {
    private val resolver = context.contentResolver
    val shelf by lazy {
        ComicShelf(context.filesDir.path, File(context.cacheDir, "comics").path)
    }
    private val quiet = object : ComicProgress {
        override fun report(done: ULong, total: ULong) = true
    }

    fun list(): List<ComicEntry> = shelf.list()

    /** The shelf as it is searched, filtered and sorted. */
    fun view(find: String, language: String?, sort: String): ComicList = shelf.view(find, language, sort)

    /** `null` when the comic must be copied, which [needsCopy] then describes. */
    fun add(uri: Uri): ComicAdded? {
        if (!keepPermission(uri)) return null
        val file = descriptor(uri)
        if (!file.seekable()) {
            file.close()
            release(uri)
            return null
        }
        return shelf.add(file.detachFd(), name(uri), uri.toString(), quiet)
    }

    /** Whether an EPUB is made of pictures. */
    fun isComicEpub(uri: Uri): Boolean = runCatching {
        val file = descriptor(uri)
        if (file.seekable()) shelf.holdsPictures(file.detachFd()) else false.also { file.close() }
    }.getOrDefault(false)

    fun needsCopy(uri: Uri): ComicToCopy {
        val bytes = descriptor(uri).use { it.statSize }
        return ComicToCopy(uri, name(uri), bytes)
    }

    fun addCopy(comic: ComicToCopy): ComicAdded = shelf.addCopy(
        descriptor(comic.uri).detachFd(), comic.name, comic.bytes.coerceAtLeast(0).toULong(), quiet,
    )

    /** A folder of pictures, or of comics. Returns what was added and what was not. */
    fun addFolder(tree: Uri, report: (Int, Int) -> Unit = { _, _ -> }): Pair<List<ComicAdded>, List<String>> {
        keepPermission(tree)
        val root = root(tree)
        val files = documentsIn(root)
        val comics = files.filter { isComicFile(it.name) }
        if (comics.isEmpty()) return listOf(addPictures(tree, root, files)) to emptyList()
        var done = 0
        val texts = files.filter { it.name.endsWith(".mokuro", true) }.associateBy { it.name.substringBeforeLast('.') }
        val failed = mutableListOf<String>()
        val added = comics.mapNotNull { file ->
            val name = file.name.substringAfterLast('/')
            report(++done, comics.size)
            runCatching {
                val comic = shelf.add(descriptor(file.uri).detachFd(), name, file.uri.toString(), quiet)
                texts[file.name.substringBeforeLast('.')]?.let { addText(comic.comic, it.uri) }
                comic
            }.getOrElse {
                failed += "$name: ${bookError(it as? Exception ?: Exception(it))}"
                null
            }
        }
        return added to failed
    }

    private fun addPictures(tree: Uri, root: Uri, files: List<Found>): ComicAdded =
        shelf.addFolder(files.map { it.document }, opener(files), name(root), tree.toString(), quiet)

    /** Mokuro's text for a comic. Copied: Android cannot see a document's neighbours later. */
    fun addText(comic: ComicEntry, text: Uri): Int {
        val file = File(File(context.filesDir, "comic-texts").apply { mkdirs() }, "${comic.id}.mokuro")
        val part = File("${file.path}.part")
        val input = resolver.openInputStream(text) ?: throw IOException("Could not read the text file.")
        input.use { from -> part.outputStream().use { from.copyTo(it) } }
        val old = File("${file.path}.old")
        if (file.exists()) file.renameTo(old)
        if (!part.renameTo(file)) throw IOException("Could not save the text file.")
        return try {
            shelf.addText(comic.id, file(comic).detachFd(), file.path).toInt().also { old.delete() }
        } catch (e: Exception) {
            file.delete()
            old.renameTo(file)
            throw e
        }
    }

    fun get(id: String): ComicEntry? = shelf.get(id)

    /** The volume or chapter to read after this one. */
    fun after(comic: ComicEntry): ComicEntry? = shelf.after(comic.id)

    fun setPlace(id: String, page: Int, offset: Float, finished: Boolean) {
        shelf.setPlace(id, page.toUInt(), offset)
        if (finished) shelf.setFinished(id, true)
    }

    fun setFinished(id: String) = shelf.setFinished(id, true)

    fun setUnread(id: String) = shelf.setUnread(id)

    fun setDetails(id: String, d: ComicDetails) =
        shelf.setDetails(id, d.title, d.series, d.number, d.language, d.rightToLeft)

    /** [cover] is a mark as JSON; `null` leaves the cover. */
    fun setLooks(id: String, author: String, cover: String? = null) =
        shelf.setLooks(id, author, cover, System.currentTimeMillis().toULong())

    /** `false` when there is none to make. Archives that must be unpacked get theirs when they are opened. */
    fun makeCover(comic: ComicEntry): Boolean = runCatching {
        when {
            // What the user chose needs no file of the comic; a title card needs none at all.
            shelf.makeChosenCover(comic.id) -> true
            shelf.hasCover(comic.id) || comic.kind == "7z" || comic.kind == "rar" -> false
            isTree(comic) -> open(comic).use { shelf.hasCover(comic.id) }
            else -> shelf.makeCover(comic.id, file(comic).detachFd())
        }
    }.getOrDefault(false)

    /** A copy in 夜读's own storage; the original is not needed any more. */
    fun keepCopy(comic: ComicEntry) {
        if (isTree(comic)) {
            val files = documentsIn(root(Uri.parse(comic.location)))
            shelf.keepCopyOfFolder(comic.id, files.map { it.document }, opener(files), quiet)
        } else {
            val file = file(comic)
            val bytes = file.statSize.coerceAtLeast(0).toULong()
            shelf.keepCopy(comic.id, file.detachFd(), name(Uri.parse(comic.location)), bytes, quiet)
        }
        letGo(comic)
    }

    /** `at` is a folder's tree when the comic was one. `false` when it is another comic and `force` is off. */
    fun findAgain(comic: ComicEntry, at: Uri, force: Boolean): Boolean {
        if (!keepPermission(at)) throw IOException("夜读 cannot open this file again later. Choose it in another app or folder.")
        val found = if (DocumentsContract.isTreeUri(at)) {
            val files = documentsIn(root(at))
            shelf.findFolderAgain(comic.id, files.map { it.document }, opener(files), at.toString(), force)
        } else shelf.findAgain(comic.id, descriptor(at).detachFd(), at.toString(), force)
        if (found && comic.location != at.toString()) letGo(comic)
        return found
    }

    /** Language, direction, mode and pairs. */
    fun setReading(comic: ComicEntry) = shelf.setReading(comic)

    /** [report] hears how much of a packed comic is unpacked; `false` stops it. */
    fun open(comic: ComicEntry, report: ((ULong, ULong) -> Boolean)? = null): OpenComic {
        val progress = if (report == null) quiet else object : ComicProgress {
            override fun report(done: ULong, total: ULong) = report(done, total)
        }
        if (!isTree(comic)) return shelf.open(comic.id, file(comic).detachFd(), progress)
        val files = documentsIn(root(Uri.parse(comic.location)))
        if (files.isEmpty()) throw FileNotFoundException(comic.location)
        return shelf.openFolder(comic.id, files.map { it.document }, opener(files))
    }

    /** A folder of pictures. A comic found in a folder has a document's address instead. */
    private fun isTree(comic: ComicEntry): Boolean {
        val location = Uri.parse(comic.location)
        return !comic.copied && DocumentsContract.isTreeUri(location) && !DocumentsContract.isDocumentUri(context, location)
    }

    private fun root(tree: Uri) =
        DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))

    private fun file(comic: ComicEntry): ParcelFileDescriptor =
        if (comic.copied) ParcelFileDescriptor.open(File(comic.location), ParcelFileDescriptor.MODE_READ_ONLY)
        else descriptor(Uri.parse(comic.location))

    fun remove(comic: ComicEntry) {
        shelf.remove(comic.id)
        File(context.filesDir, "comic-texts/${comic.id}.mokuro").delete()
        letGo(comic)
    }

    /** Gives back the permission for a file that is not needed; a folder's when no comic is in it. */
    private fun letGo(comic: ComicEntry) {
        if (comic.copied) return
        val location = Uri.parse(comic.location)
        if (!DocumentsContract.isTreeUri(location)) return release(location)
        val tree = { at: Uri -> DocumentsContract.buildTreeDocumentUri(at.authority, DocumentsContract.getTreeDocumentId(at)) }
        val ours = tree(location)
        val others = shelf.list().filter { !it.copied && it.id != comic.id }.map { Uri.parse(it.location) }
        if (others.none { DocumentsContract.isTreeUri(it) && tree(it) == ours }) release(ours)
    }

    /** The list for a backup, or `null` without comics. */
    fun writeBackup(folder: File): File? =
        shelf.backup()?.let { File(folder, comicBackupName()).apply { writeText(it) } }

    /** A backup without comics leaves these alone. */
    fun readBackup(folder: File, replace: Boolean) {
        val file = File(folder, comicBackupName())
        if (file.isFile) shelf.restore(file.readText(), replace)
    }

    private fun name(uri: Uri) = resolver.bookName(uri) ?: "Comic"

    private fun descriptor(uri: Uri): ParcelFileDescriptor =
        resolver.openFileDescriptor(uri, "r") ?: throw IOException("This comic cannot be opened.")

    private fun ParcelFileDescriptor.seekable(): Boolean = try {
        Os.lseek(fileDescriptor, 0, OsConstants.SEEK_CUR)
        true
    } catch (_: ErrnoException) {
        false
    }

    /** Files from the picker can be kept; files another app opened with 夜读 usually cannot. */
    private fun keepPermission(uri: Uri): Boolean = try {
        resolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        true
    } catch (_: SecurityException) {
        false
    }

    private fun release(uri: Uri) {
        try {
            resolver.releasePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        } catch (_: SecurityException) {
            // Part of a folder's permission, or gone already.
        }
    }

    private class Found(val uri: Uri, val name: String, bytes: Long) {
        val document = ComicDocument(name, bytes.coerceAtLeast(0).toULong())
    }

    private fun opener(files: List<Found>) = object : ComicDocuments {
        override fun open(index: UInt): Int =
            runCatching { descriptor(files[index.toInt()].uri).detachFd() }.getOrDefault(-1)
    }

    private fun documentsIn(root: Uri): List<Found> {
        val found = mutableListOf<Found>()
        val folders = ArrayDeque(listOf(Triple(DocumentsContract.getDocumentId(root), "", 0)))
        val columns = arrayOf(
            Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE, Document.COLUMN_SIZE,
        )
        while (folders.isNotEmpty()) {
            val (id, prefix, depth) = folders.removeFirst()
            val children = DocumentsContract.buildChildDocumentsUriUsingTree(root, id)
            resolver.query(children, columns, null, null, null)?.use { row ->
                while (row.moveToNext()) {
                    val name = prefix + (row.getString(1) ?: continue).replace('/', '_')
                    if (row.getString(2) == Document.MIME_TYPE_DIR) {
                        if (depth < 6) folders += Triple(row.getString(0), "$name/", depth + 1)
                    } else if (found.size < 50_000) {
                        found += Found(DocumentsContract.buildDocumentUriUsingTree(root, row.getString(0)), name, row.getLong(3))
                    }
                }
            }
        }
        return found
    }

    companion object {
        private val sure = setOf("cbz", "cbr", "cb7", "cbt")

        /** Whether a comic could not be opened because its file is gone, or may not be read any more. */
        fun isMissing(why: Throwable) = why is FileNotFoundException || why is SecurityException

        fun isComicFile(name: String) = name.substringAfterLast('.', "").lowercase() in sure
    }
}
