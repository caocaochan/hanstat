package io.github.caocaochan.hanstat

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.IOException
import java.io.EOFException
import java.io.OutputStream
import java.net.SocketTimeoutException
import java.nio.file.Files
import javax.net.ssl.SSLException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal sealed interface LanState {
    data object Scan : LanState
    data object Connecting : LanState
    data class Review(
        val offers: List<LanOffer>,
        val settings: LanPortableSettings,
        val sessions: List<LanSyncSession>,
        val localSessionsCount: Int,
        val localSavedCounts: Map<String, Int>,
    ) : LanState
    data class Transferring(val message: String) : LanState
    data class Finished(val phone: LanReceipt, val desktop: LanReceipt) : LanState
    data class Failed(val message: String) : LanState
}

internal class LanSyncModel(private val library: OfflineLibraryModel, private val scope: CoroutineScope) {
    var state by mutableStateOf<LanState>(LanState.Scan)
        private set
    private var connection: LanClient? = null
    private var operation: Job? = null

    fun pair(raw: String) {
        if (state != LanState.Scan) return
        val code = try {
            LanCode.parse(raw)
        } catch (failure: Exception) {
            state = LanState.Failed(bookError(failure))
            return
        }
        val session = LanClient(code)
        connection = session
        state = LanState.Connecting
        operation = scope.launch {
            try {
                val manifest = withContext(Dispatchers.IO) { session.connect() }
                val localSessionsCount = library.exportSyncSessions().size
                val localSavedCounts = library.books.associate { book ->
                    book.id to library.exportSavedItems(book).size
                }
                state = LanState.Review(
                    manifest.offers,
                    manifest.settings,
                    manifest.sessions,
                    localSessionsCount,
                    localSavedCounts,
                )
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                fail(session, failure)
            }
        }
    }

    fun send(
        download: List<LanChoice>,
        upload: List<LanChoice>,
        downloadSettings: LanSettingsChoice,
        uploadSettings: LanSettingsChoice,
        downloadSessions: Boolean,
        uploadSessions: Boolean,
        appDark: Boolean,
    ) {
        val review = state as? LanState.Review ?: return
        val session = connection ?: return
        val offered = review.offers.associateBy { it.id }
        val local = library.books.associateBy { it.id }
        val places = library.places
        state = LanState.Transferring("Waiting for desktop confirmation…")
        operation = scope.launch {
            try {
                val (phone, desktop) = withContext(Dispatchers.IO) {
                    val submissions = upload.map { choice ->
                        val book = local.getValue(choice.id)
                        val bytes = if (choice.file) Files.size(book.document.toPath()).also { size ->
                            if (size !in 1..book.format.maxMiB.toLong() * 1024 * 1024) throw IOException("${book.title} exceeds the transfer limit.")
                        } else null
                        val place = places[book.id]?.portable?.takeIf { choice.place }?.let { saved ->
                            book.open().use { reader ->
                                val excerpt = reader.sourceExcerpt(saved.position)
                                    ?: throw IOException("${book.title}: The saved reading position is outside this chapter.")
                                saved.copy(passage = LanPassage(
                                    reader.info().textEncoding,
                                    book.chapterTitle(saved.position.spine.toInt()).take(250),
                                    excerpt,
                                ))
                            }
                        }
                        val shelf = if (choice.shelf) {
                            LanShelfMeta(
                                title = book.title.take(250),
                                series = book.series.take(250),
                                seriesIndexTenths = book.seriesIndexTenths,
                                read = book.read,
                            )
                        } else null
                        val savedItems = if (choice.savedItems) {
                            library.exportSavedItems(book).takeIf { it.isNotEmpty() }
                        } else null
                        val filename = book.filename.filterNot { it.isISOControl() || it in "/\\:" }.take(60).ifBlank { "Book" }
                        LanOffer(
                            book.id, book.title.take(250), filename, book.format, bytes, place,
                            book.options.takeIf { choice.options }, shelf, savedItems,
                        )
                    }
                    val offeredSettings = library.exportPortableSettings(uploadSettings, appDark)
                    val outgoingSessions = if (uploadSessions) library.exportSyncSessions() else emptyList()
                    val proposal = LanProposal(
                        download,
                        submissions,
                        downloadSettings,
                        offeredSettings,
                        downloadSessions && review.sessions.isNotEmpty(),
                        outgoingSessions,
                    )
                    val plan = session.confirm(proposal)
                    val stored = mutableListOf<String>()
                    val relocated = mutableListOf<String>()
                    val updated = mutableListOf<String>()
                    val shelfUpdated = mutableListOf<String>()
                    val savedUpdated = mutableListOf<String>()
                    val errors = mutableListOf<String>()
                    for (choice in plan.download) {
                        val offer = offered.getValue(choice.id)
                        val options = offer.options.takeIf { choice.options }
                        if (choice.file) {
                            report(session, "Receiving ${offer.title}…")
                            val input = session.incoming(requireNotNull(offer.bytes))
                            try {
                                library.receive(offer, input, options)
                                stored.add(offer.id)
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (failure: Exception) {
                                errors.add("${offer.title}: ${bookError(failure)}")
                                input.copyTo(Discard, 64 * 1024)
                            }
                        }
                        var expected = places[offer.id]
                        if (options != null) {
                            try {
                                if (library.applyOptions(offer.id, options)) {
                                    updated.add(offer.id)
                                    expected = withContext(Dispatchers.Main) { library.places[offer.id] }
                                } else errors.add("${offer.title}: Reading options require the matching book.")
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (failure: Exception) {
                                errors.add("${offer.title}: ${bookError(failure)}")
                            }
                        }
                        if (choice.shelf && offer.shelf != null) {
                            try {
                                if (library.applyShelf(offer.id, offer.shelf)) shelfUpdated.add(offer.id)
                                else errors.add("${offer.title}: Shelf metadata requires the matching book.")
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (failure: Exception) {
                                errors.add("${offer.title}: ${bookError(failure)}")
                            }
                        }
                        if (choice.savedItems && !offer.savedItems.isNullOrEmpty()) {
                            try {
                                if (library.mergeSavedItems(offer.id, offer.savedItems)) savedUpdated.add(offer.id)
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (failure: Exception) {
                                errors.add("${offer.title}: ${bookError(failure)}")
                            }
                        }
                        if (choice.place && (options == null || offer.id in updated)) {
                            try {
                                if (library.receivePlace(offer, expected)) relocated.add(offer.id)
                                else errors.add("${offer.title}: The phone could not apply the offered reading position.")
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (failure: Exception) {
                                errors.add("${offer.title}: ${bookError(failure)}")
                            }
                        }
                    }
                    val appliedSettings = if (plan.downloadSettings.any) {
                        try {
                            library.applyPortableSettings(review.settings, plan.downloadSettings)
                        } catch (cancelled: CancellationException) {
                            throw cancelled
                        } catch (failure: Exception) {
                            errors.add(bookError(failure))
                            LanSettingsChoice()
                        }
                    } else LanSettingsChoice()
                    val appliedSessions = if (plan.downloadSessions && review.sessions.isNotEmpty()) {
                        try {
                            library.mergeSyncSessions(review.sessions)
                        } catch (cancelled: CancellationException) {
                            throw cancelled
                        } catch (failure: Exception) {
                            errors.add(bookError(failure))
                            0
                        }
                    } else 0
                    val receipt = LanReceipt(
                        stored, relocated, errors.take(MaxLanBooks), updated, shelfUpdated,
                        appliedSettings, savedUpdated, appliedSessions,
                    )
                    session.downloaded(receipt)
                    val submitted = submissions.associateBy { it.id }
                    for (choice in plan.upload) {
                        if (choice.file) {
                            report(session, "Sending ${submitted.getValue(choice.id).title}…")
                            session.upload(submitted.getValue(choice.id), local.getValue(choice.id).document)
                        }
                    }
                    report(session, "Waiting for desktop to save the transfer…")
                    receipt to session.finish(plan, outgoingSessions.size)
                }
                for (id in desktop.places) {
                    // The sending snapshot is the one the desktop approved.
                    val book = local.getValue(id)
                    val place = places[id]?.portable
                    library.acknowledge(LanOffer(id, book.title, book.filename, book.format, null, place))
                }
                closeSession()
                state = LanState.Finished(phone, desktop)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                fail(session, failure)
            }
        }
    }

    fun reset() {
        closeSession()
        operation?.cancel()
        operation = null
        state = LanState.Scan
    }

    private suspend fun report(session: LanClient, message: String) = withContext(Dispatchers.Main) {
        if (connection === session) state = LanState.Transferring(message)
    }

    private fun fail(session: LanClient, error: Exception) {
        if (connection !== session) return
        closeSession()
        val message = when (error) {
            is SocketTimeoutException -> "The desktop did not respond. Check the network and show a new pairing code."
            is SSLException -> "Could not verify the desktop connection. Show a new code and scan it again."
            is EOFException -> "The desktop closed the connection. Show a new code and try again."
            else -> bookError(error)
        }
        state = LanState.Failed(message)
    }

    private fun closeSession() {
        try {
            connection?.close()
        } catch (_: IOException) {
            // The socket may already have been closed by Android or the peer.
        }
        connection = null
    }
}

private object Discard : OutputStream() {
    override fun write(value: Int) = Unit
    override fun write(bytes: ByteArray, offset: Int, length: Int) = Unit
}
