package io.github.caocaochan.hanstat

import android.app.Application
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import io.github.caocaochan.hanstat.readerbridge.ReaderException
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal class OfflineLibraryModel(application: Application) : AndroidViewModel(application) {
    private val storage = PrivateLibrary(application)
    private val resolver = application.contentResolver

    var ready by mutableStateOf(false)
        private set
    var books by mutableStateOf(emptyList<ImportedBook>())
        private set
    var places by mutableStateOf(emptyMap<String, ImportedPlace>())
        private set
    var pendingImport by mutableStateOf<PendingImport?>(null)
        private set
    var working by mutableStateOf<String?>(null)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    var addedBook by mutableStateOf<String?>(null)
        private set
    internal val lan = LanSyncModel(this, viewModelScope)

    init {
        runLibraryTask(null) {
            val (books, places) = withContext(Dispatchers.IO) {
                val books = storage.readBooks()
                books to books.mapNotNull { book -> storage.place(book)?.let { book.id to it } }.toMap()
            }
            this.books = books
            this.places = places
            ready = true
        }
    }

    fun select(uri: Uri) = runLibraryTask("Opening document…") {
        pendingImport = withContext(Dispatchers.IO) { resolver.describeBook(uri) }
    }

    fun cancelImport() {
        pendingImport = null
    }

    fun dismissError() {
        error = null
    }

    fun consumeAddedBook() {
        addedBook = null
    }

    fun add(options: ImportOptions) {
        val pick = pendingImport ?: return
        pendingImport = null
        runLibraryTask("Importing book…") {
            val book = withContext(Dispatchers.IO) { storage.add(pick, options) }
            if (books.none { it.id == book.id }) books = books + book
            addedBook = book.id
        }
    }

    fun update(book: ImportedBook, options: ImportOptions) {
        if (book.options == options) return
        runLibraryTask("Updating reading options…") {
            withContext(Dispatchers.IO) { applyOptions(book.id, options) }
        }
    }

    fun savePosition(book: ImportedBook, position: SourcePosition, progress: Int, openedAt: Long) {
        val previous = places[book.id]
        val revision = previous?.takeIf { it.position == position }?.revision ?: newPlaceRevision()
        val place = ImportedPlace(position, progress, openedAt, revision, previous?.base)
        rememberPlace(book, place)
    }

    suspend fun receive(offer: LanOffer, input: IncomingBook, options: ImportOptions?): ImportedBook {
        val book = storage.receive(offer, input, options)
        withContext(Dispatchers.Main) {
            if (books.none { it.id == book.id }) books = books + book
        }
        return book
    }

    suspend fun applyOptions(id: String, options: ImportOptions): Boolean {
        val book = withContext(Dispatchers.Main) { books.firstOrNull { it.id == id } } ?: return false
        if (book.options == options) return true
        val updated = storage.update(book, options)
        val place = storage.place(updated)
        withContext(Dispatchers.Main) {
            books = books.map { if (it.id == id) updated else it }
            places = if (place == null) places - id else places + (id to place)
        }
        return true
    }

    suspend fun receivePlace(offer: LanOffer, expected: ImportedPlace?): Boolean {
        val incoming = offer.place ?: return false
        val book = withContext(Dispatchers.Main) { books.firstOrNull { it.id == offer.id } } ?: return false
        if (incoming.position.spine >= book.chapterCount.toUInt()) return false
        val valid = book.open().use { reader ->
            val excerpt = reader.sourceExcerpt(incoming.position) ?: return@use false
            val evidence = incoming.passage
            if (evidence != null && (reader.info().textEncoding != evidence.encoding || excerpt != evidence.excerpt)) {
                throw java.io.IOException("The desktop and phone decoded this passage differently. Match the book’s reading options.")
            }
            true
        }
        if (!valid) return false
        return withContext(Dispatchers.Main) {
            val current = places[offer.id]
            if (current?.revision != expected?.revision) return@withContext false
            val progress = current?.takeIf { it.position == incoming.position }?.progress
                ?: (100L * incoming.position.spine.toLong() / book.chapterCount).toInt()
            val place = ImportedPlace(
                incoming.position, progress, current?.openedAt ?: System.currentTimeMillis(),
                incoming.revision, incoming.revision,
            )
            rememberPlace(book, place)
            true
        }
    }

    fun acknowledge(offer: LanOffer) {
        val book = books.firstOrNull { it.id == offer.id } ?: return
        val current = places[offer.id] ?: return
        if (current.revision == offer.place?.revision) rememberPlace(book, current.copy(base = current.revision))
    }

    private fun rememberPlace(book: ImportedBook, place: ImportedPlace) {
        if (places[book.id] == place) return
        places = places + (book.id to place)
        storage.savePlace(book, place)
    }

    private fun runLibraryTask(label: String?, work: suspend () -> Unit) {
        if (working != null) return
        working = label
        viewModelScope.launch {
            try {
                work()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                error = bookError(failure)
            } finally {
                working = null
            }
        }
    }

    override fun onCleared() {
        lan.reset()
        super.onCleared()
    }
}

internal fun bookError(error: Exception): String = when (error) {
    is ReaderException.Open -> error.detail
    is SecurityException -> "Android did not grant access to this document. Choose it again."
    else -> error.localizedMessage ?: "The document could not be opened."
}
