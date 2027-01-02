package io.github.caocaochan.hanstat

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.caocaochan.hanstat.readerbridge.Dropbox
import io.github.caocaochan.hanstat.readerbridge.DropboxEnd
import io.github.caocaochan.hanstat.readerbridge.DropboxSpan
import io.github.caocaochan.hanstat.readerbridge.SyncAskSpace
import io.github.caocaochan.hanstat.readerbridge.SyncCloudFile
import io.github.caocaochan.hanstat.readerbridge.coverPicturesOf
import io.github.caocaochan.hanstat.readerbridge.reviewSyncCloud
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.security.MessageDigest
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

internal data class DropboxPositionConflict(
    val deviceName: String,
    val bookId: String,
    val bookTitle: String,
    val phoneChapter: Int,
    val cloudChapter: Int,
    val cloudExcerpt: String,
    val cloudOffer: LanOffer,
)

internal data class RemoteCloudBook(
    val id: String,
    val title: String,
    val filename: String,
    val format: ImportFormat,
    val bytes: Long?,
    val deviceName: String,
    val offer: LanOffer,
    /** Its file in Dropbox. */
    val file: SyncCloudFile,
)

internal class DropboxSyncModel(
    private val library: OfflineLibraryModel,
    context: Context,
    private val scope: CoroutineScope,
) {
    private val appContext = context.applicationContext
    private val store = DropboxSyncStore(appContext)
    private val identityStore = LanPeerStore(appContext)

    /** Settings are written one after the other, in the order of the changes. */
    @OptIn(ExperimentalCoroutinesApi::class)
    private val saves = Dispatchers.IO.limitedParallelism(1)

    var config by mutableStateOf(DropboxSyncConfig())
        private set
    var openScreenTick by mutableIntStateOf(0)
        private set
    private var signingIn by mutableStateOf(false)
    private var note by mutableStateOf<String?>(null)
    private var problem by mutableStateOf<String?>(null)
    private var conflicts by mutableStateOf<List<DropboxPositionConflict>>(emptyList())
    var remoteBooks by mutableStateOf<List<RemoteCloudBook>>(emptyList())
        private set
    var cloudFileIds by mutableStateOf<Set<String>>(emptySet())
        private set

    /** Dictionaries wait for an answer: they need much of the free space in Dropbox. */
    var askSpace by mutableStateOf<SyncAskSpace?>(null)
        private set

    val last: SyncResult? get() = SyncResults.all[SyncJob.DropboxKey]
    val job: SyncJob? get() = SyncJobs.jobs.firstOrNull { isDropbox(it.key) }
    val authExpired: Boolean get() = config.connected && last?.let { !it.ok && it.needsUser } == true
    val busyMessage: String? get() = if (signingIn) "Finishing the sign-in…" else job?.text

    /** Of the last step the user took, and whether it failed. */
    val message: Pair<String, Boolean>? get() = problem?.let { it to true } ?: note?.let { it to false }

    /** One that a computer also reported is shown there. */
    val pendingConflicts: List<DropboxPositionConflict>
        get() = conflicts.filterNot { library.lan.reports(it.bookId, it.cloudOffer.place?.revision) }

    val leftPlaces: List<LeftPlace> get() = library.leftPlaces

    private var foregrounded = false
    private var lastAppDark = false
    private var debounceJob: Job? = null
    private var periodicJob: Job? = null
    private var lastAutoSyncMs = 0L
    private var changedMeanwhile = false
    private val running = mutableSetOf<Job>()

    @Volatile
    var activeReaderBookId: String? = null
        private set

    /** Track which book is currently open in the reader so TTS audio packs flush on close instead of every few lines. */
    fun setActiveReaderBook(bookId: String?) {
        val prev = activeReaderBookId
        activeReaderBookId = bookId
        if (prev != null && prev != bookId) {
            library.followReplacements()
            notifyLocalChange()
        }
    }

    init {
        scope.launch {
            config = withContext(saves) {
                SyncResults.load(appContext)
                store.load()
            }
        }
    }

    fun onAppForeground(appDark: Boolean) {
        lastAppDark = appDark
        if (foregrounded) return
        foregrounded = true
        scope.launch {
            config = withContext(saves) { store.load() }
            delay(900L)
            if (foregrounded) maybeAutoSync(force = true)
        }
        periodicJob?.cancel()
        periodicJob = scope.launch {
            while (isActive && foregrounded) {
                delay(180_000L)
                if (foregrounded) maybeAutoSync(force = false)
            }
        }
    }

    fun onAppBackground() {
        foregrounded = false
        debounceJob?.cancel()
        debounceJob = null
        periodicJob?.cancel()
        periodicJob = null
    }

    fun notifyLocalChange() {
        if (!foregrounded || !config.connected || !config.autoSync || authExpired) return
        debounceJob?.cancel()
        debounceJob = scope.launch {
            delay(8_000L)
            // The running sync may have read that already.
            if (job != null) changedMeanwhile = true else if (foregrounded) maybeAutoSync(force = true)
        }
    }

    fun beginSignIn(activityContext: Context) {
        if (signingIn) return
        val (verifier, challenge) = DropboxSyncClient.generatePkcePair()
        val state = DropboxSyncClient.generateState()
        store.savePendingOAuth(verifier, state)
        val url = DropboxSyncClient.authorizeUrl(challenge, state)
        say("Continue in your browser…")
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        runCatching {
            activityContext.startActivity(intent)
        }.onFailure { failure ->
            store.clearPendingOAuth()
            fail("The browser for the Dropbox sign-in could not be opened: ${failure.message ?: "there is none"}")
        }
    }

    fun handleAuthCallback(uri: Uri) {
        if (uri.scheme != "yedu" || uri.host != "dropbox") return
        openScreenTick++
        val oauthError = uri.getQueryParameter("error")
        if (!oauthError.isNullOrBlank()) {
            store.clearPendingOAuth()
            fail("The Dropbox sign-in was cancelled ($oauthError).")
            return
        }
        val code = uri.getQueryParameter("code")?.trim().orEmpty()
        val state = uri.getQueryParameter("state")?.trim().orEmpty()
        val pending = store.consumePendingOAuth()
        if (pending == null || state != pending.state || code.isEmpty()) {
            fail("This Dropbox sign-in has expired. Try again.")
            return
        }
        signingIn = true
        say(null)
        scope.launch {
            try {
                stopSyncs()
                val (token, label) = withContext(Dispatchers.IO) {
                    val token = DropboxSyncClient.exchangeCode(code, pending.codeVerifier)
                    val label = runCatching { dropbox(DropboxHttp(currentCoroutineContext()[Job]!!), token).account() }
                    token to (label.getOrNull() ?: "Dropbox account")
                }
                change { it.copy(connected = true, accountLabel = label, refreshToken = token, lastSyncMs = 0L, uploadedBookIds = emptySet()) }
                withContext(saves) { SyncResults.forget(appContext, SyncJob.DropboxKey) }
                forgetAccount()
                say("Signed in to Dropbox.")
                syncNow(manual = true, appDark = lastAppDark)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                fail(failure.told ?: "The Dropbox sign-in failed.")
            } finally {
                signingIn = false
            }
        }
    }

    private fun say(text: String?) {
        note = text
        problem = null
    }

    private fun fail(text: String) {
        note = null
        problem = text
    }

    /** Only the fields that [with] changes, so nothing that was set meanwhile is lost. */
    private fun change(with: (DropboxSyncConfig) -> DropboxSyncConfig) {
        config = with(config)
        scope.launch(saves) { store.update(with) }
    }

    fun setAutoSync(enabled: Boolean) = change { it.copy(autoSync = enabled) }

    fun updatePrefs(transform: (LanPeerSyncPrefs) -> LanPeerSyncPrefs) = change { it.copy(prefs = transform(it.prefs)) }

    fun answerSpace(upload: Boolean) {
        val ask = askSpace ?: return
        askSpace = null
        if (upload) {
            // Some room for what is added before the next sync.
            change { it.copy(dictBytesAllowed = (ask.need + ask.need / 10u).toLong()) }
        } else {
            updatePrefs { it.copy(dictBundles = false) }
        }
        syncNow(manual = true, appDark = lastAppDark)
    }

    fun cancel() = SyncJobs.jobs.filter { isDropbox(it.key) }.forEach { SyncJobs.cancel(it.key) }

    private suspend fun stopSyncs() {
        cancel()
        running.toList().joinAll()
    }

    private fun forgetAccount() {
        conflicts = emptyList()
        remoteBooks = emptyList()
        cloudFileIds = emptySet()
        askSpace = null
    }

    fun signOut() {
        debounceJob?.cancel()
        debounceJob = null
        config = DropboxSyncConfig()
        scope.launch {
            stopSyncs()
            withContext(saves) {
                store.clear()
                SyncResults.forget(appContext, SyncJob.DropboxKey)
            }
            config = DropboxSyncConfig()
            forgetAccount()
            say("Signed out of Dropbox. Your books stay on this phone.")
        }
    }

    /** The user has chosen a position for this book, here or for a computer. */
    fun settled(bookId: String, revision: String?) {
        conflicts = conflicts.filterNot { it.bookId == bookId && (revision == null || it.cloudOffer.place?.revision == revision) }
    }

    fun resolveConflict(bookId: String, useCloud: Boolean, deviceName: String? = null) {
        val conflict = conflicts.firstOrNull {
            it.bookId == bookId && (deviceName == null || it.deviceName == deviceName)
        } ?: return
        scope.launch {
            val error = library.settlePlace(conflict.cloudOffer, useCloud)
            if (error != null) {
                fail("“${conflict.bookTitle}” was not changed: $error")
                return@launch
            }
            say(
                if (useCloud) "“${conflict.bookTitle}” is now at the position from ${conflict.deviceName}."
                else "Kept this phone’s position in “${conflict.bookTitle}”.",
            )
            syncNow(manual = false, appDark = lastAppDark)
        }
    }

    fun goBackToLeftPlace(bookId: String) {
        val left = leftPlaces.firstOrNull { it.bookId == bookId } ?: return
        scope.launch {
            val error = library.goBackToLeftPlace(bookId)
            if (error != null) {
                fail("“${left.title}” was not changed: $error")
                return@launch
            }
            say("“${left.title}” is back at chapter ${left.place.position.spine.toInt() + 1}.")
            syncNow(manual = false, appDark = lastAppDark)
        }
    }

    fun dismissLeftPlace(bookId: String) {
        library.dismissLeftPlace(bookId)
    }

    private fun isDropbox(key: String) = key.startsWith(SyncJob.DropboxKey)

    private fun dropbox(http: DropboxHttp, token: String) = Dropbox(http, token, appContext.filesDir.path)

    /**
     * Run [work] with the account when it is its turn, and take the settings only then. [failed] gets
     * the reason why it stopped, except that the user cancelled it.
     */
    private fun start(
        key: String,
        failed: suspend (String, DropboxEnd?) -> Unit,
        work: suspend (Dropbox, DropboxSyncConfig) -> Unit,
    ) {
        val task = scope.launch(start = kotlinx.coroutines.CoroutineStart.LAZY) {
            val http = DropboxHttp(currentCoroutineContext()[Job]!!) { SyncJobs.report(appContext, key, it) }
            SyncJobs.run(appContext, key, "Dropbox", cancel = {
                http.job.cancel()
                scope.launch(Dispatchers.IO) { http.close() }
            }) {
                val now = withContext(saves) { store.load() }
                if (!now.connected) return@run
                val dropbox = dropbox(http, now.refreshToken)
                try {
                    work(dropbox, now)
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failure: Exception) {
                    currentCoroutineContext().ensureActive()
                    failed(failure.told ?: "Dropbox sync failed.", dropbox.ended())
                }
            }
        }
        running += task
        task.invokeOnCompletion { scope.launch { running -= task } }
        task.start()
    }

    fun syncNow(manual: Boolean, appDark: Boolean) {
        lastAppDark = appDark
        if (!config.connected || SyncJobs.of(SyncJob.DropboxKey) != null) return
        if (manual) say(null)
        lastAutoSyncMs = System.currentTimeMillis()
        start(
            SyncJob.DropboxKey,
            failed = { text, end ->
                withContext(Dispatchers.IO) {
                    SyncResults.failed(
                        appContext, SyncJob.DropboxKey, text,
                        needsUser = end == DropboxEnd.SIGN_IN,
                        // A phone that is just offline needs no attention.
                        quiet = !manual && end == DropboxEnd.OFFLINE,
                    )
                }
            },
        ) { dropbox, now ->
            val outcome = withContext(Dispatchers.IO) { runSyncExchange(dropbox, now, appDark, manual) }
            val at = System.currentTimeMillis()
            val inCloud = outcome.cloudFiles
            change {
                if (it.refreshToken != now.refreshToken) it
                else it.copy(lastSyncMs = at, uploadedBookIds = inCloud ?: it.uploadedBookIds)
            }
            inCloud?.let { cloudFileIds = it }
            remoteBooks = outcome.remoteBooks
            conflicts = outcome.conflicts
            askSpace = outcome.askSpace
            withContext(Dispatchers.IO) {
                SyncResults.good(
                    appContext, SyncJob.DropboxKey, outcome.summary, outcome.warnings, needsUser = outcome.askSpace != null,
                )
            }
            lastAutoSyncMs = System.currentTimeMillis()
            if (changedMeanwhile) {
                changedMeanwhile = false
                notifyLocalChange()
            }
        }
    }

    fun uploadBook(book: ImportedBook) {
        if (!config.connected) return
        say(null)
        start("${SyncJob.DropboxKey}:${book.id}", failed = { text, _ -> fail("“${book.title}” was not uploaded: $text") }) { dropbox, now ->
            withContext(Dispatchers.IO) { uploadFile(dropbox, book, DropboxSpan(book.title, 0u, book.document.length().toULong())) }
            change { if (it.refreshToken != now.refreshToken) it else it.copy(uploadedBookIds = it.uploadedBookIds + book.id) }
            cloudFileIds = cloudFileIds + book.id
            say("“${book.title}” is now in Dropbox.")
            // Other devices learn of it from this phone's list.
            syncNow(manual = false, appDark = lastAppDark)
        }
    }

    private fun uploadFile(dropbox: Dropbox, book: ImportedBook, span: DropboxSpan) {
        if (book.document.length() !in 1L..book.format.maxMiB.toLong() * 1024 * 1024) throw IOException("The file is too large.")
        if (sha256File(book.document) != book.id) throw IOException("The file has changed. Import it again.")
        dropbox.upload(DropboxSyncClient.cloudBookPath(book.id, book.format), book.document.path, span)
    }

    /** Fetch a book's file and add it to the Library. */
    private suspend fun fetchBook(dropbox: Dropbox, entry: RemoteCloudBook, span: DropboxSpan, manual: Boolean) {
        if (entry.file.bytes > entry.format.maxMiB.toULong() * 1024u * 1024u) throw IOException("The file is too large.")
        val file = staged(entry.id)
        try {
            dropbox.download(entry.file, file.path, span)
            if (sha256File(file) != entry.id) throw IOException("The file in Dropbox is damaged.")
            val size = file.length()
            file.inputStream().use {
                library.receive(entry.offer.copy(bytes = size), IncomingBook(it, size), entry.offer.options, manualDownload = manual)
            }
        } finally {
            file.delete()
        }
    }

    /** On the disk of the app's files: a download is moved there. */
    private fun staged(name: String): File {
        val folder = File(appContext.filesDir, ".sync-tmp")
        folder.mkdirs()
        return File(folder, name)
    }

    fun downloadCloudBook(entry: RemoteCloudBook) {
        if (!config.connected) return
        say(null)
        start("${SyncJob.DropboxKey}:${entry.id}", failed = { text, _ -> fail("“${entry.title}” was not downloaded: $text") }) { dropbox, _ ->
            val missed = mutableListOf<String>()
            withContext(Dispatchers.IO) {
                fetchBook(dropbox, entry, DropboxSpan(entry.title, 0u, entry.file.bytes), manual = true)
                entry.offer.shelf?.let { dropbox.each(missed, "Its shelf details were not taken over") { library.applyShelf(entry.id, it) } }
                entry.offer.savedItems?.takeIf { it.isNotEmpty() }?.let {
                    dropbox.each(missed, "Its saved passages were not taken over") { library.mergeSavedItems(entry.id, it) }
                }
                if (entry.offer.place != null) {
                    val expected = withContext(Dispatchers.Main) { library.currentPlace(entry.id) }
                    dropbox.each(missed, "Your place in it was not taken over") { library.receivePlace(entry.offer, expected) }
                }
            }
            say((listOf("“${entry.title}” is now on this phone.") + missed).joinToString("\n"))
        }
    }

    private fun maybeAutoSync(force: Boolean) {
        if (!config.connected || !config.autoSync || authExpired || job != null) return
        val now = System.currentTimeMillis()
        val minInterval = if (force) 6_000L else 120_000L
        if (now - lastAutoSyncMs < minInterval) return
        syncNow(manual = false, appDark = lastAppDark)
    }

    private fun sha256File(file: File): String {
        val digest = MessageDigest.getInstance("SHA-256")
        file.inputStream().buffered().use { ins ->
            val buf = ByteArray(64 * 1024)
            while (true) {
                val n = ins.read(buf)
                if (n < 0) break
                digest.update(buf, 0, n)
            }
        }
        return digest.digest().toHexString()
    }

    private fun shouldUploadAudioBatch(
        manual: Boolean,
        isActiveReaderBook: Boolean,
        missing: List<Pair<String, File>>,
        nowMs: Long,
    ): Boolean {
        val newestMtimeSecs = missing.maxOfOrNull { (_, f) -> f.lastModified() }
            ?.takeIf { it > 0L }
            ?.let { (it / 1000L).toULong() }
        return io.github.caocaochan.hanstat.readerbridge.dropboxShouldUploadAudioBatch(
            manual,
            isActiveReaderBook,
            missing.map { it.first },
            newestMtimeSecs,
            (nowMs / 1000L).coerceAtLeast(0L).toULong(),
        )
    }

    /** One thing that fails is told and doesn't stop the rest, unless Dropbox is gone as a whole. */
    private inline fun <T> Dropbox.each(problems: MutableList<String>, what: String, block: () -> T): T? = try {
        block()
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (failure: Exception) {
        if (ended() != null) throw failure
        problems += "$what: ${failure.told ?: failure.javaClass.simpleName}"
        null
    }

    private suspend fun runSyncExchange(
        dropbox: Dropbox,
        currentConfig: DropboxSyncConfig,
        appDark: Boolean,
        manual: Boolean,
    ): SyncOutcome {
        fun step(step: SyncStep) = SyncJobs.report(appContext, SyncJob.DropboxKey, SyncProgress(step))
        dropbox.signIn()
        step(SyncStep.Preparing)
        val deviceId = identityStore.deviceId()
        val deviceName = identityStore.deviceName()
        val ownPath = DropboxSyncClient.deviceStatePath(deviceId)
        val ownExtraPath = DropboxSyncClient.deviceExtraStatePath(deviceId)

        val devicePaths = dropbox.list(DropboxDevicesFolder, false).map { it.path }
        val extraPathsByLower = devicePaths
            .filter { it.endsWith("_extra.json", ignoreCase = true) }
            .associateBy { it.lowercase() }
        val ownHadExtra = ownExtraPath.lowercase() in extraPathsByLower
        val remotes = mutableListOf<DeviceCloudState>()
        var allRead = true
        val warnings = mutableListOf<String>()
        var ownPreviousState: DeviceCloudState? = null
        for (path in devicePaths) {
            if (!path.endsWith(".json", ignoreCase = true) || path.endsWith("_extra.json", ignoreCase = true)) continue
            val own = path.equals(ownPath, ignoreCase = true)
            // What this phone said before is needed. Without an answer the sync stops.
            val bytes = if (own) dropbox.get(path, DropboxMaxStateBytes.toULong()) else {
                dropbox.each(warnings, "Another device was left out") { dropbox.get(path, DropboxMaxStateBytes.toULong()) }
                    ?: run { allRead = false; null } ?: continue
            }
            // Its words are in a second file if there are many.
            val extraPath = extraPathsByLower[path.lowercase().removeSuffix(".json") + "_extra.json"]
            val extra = extraPath?.let {
                dropbox.each(warnings, "The words of a device were left out") { dropbox.get(it, DropboxMaxStateBytes.toULong()) }
                    ?: run { allRead = false; null }
            }
            val notes = mutableListOf<String>()
            val parsed = try {
                DeviceCloudState.read(bytes, extra, notes)
            } catch (failure: Exception) {
                allRead = false
                if (!own) warnings += "A device was left out: its list in Dropbox can’t be read. Update 夜读 on all your devices."
                continue
            }
            warnings += notes.map { "“${parsed.deviceName}”: $it" }
            if (own || parsed.deviceId == deviceId) {
                ownPreviousState = parsed
            } else {
                remotes.add(parsed)
            }
        }
        remotes.sortBy { it.updatedAt }

        // A folder that can't be listed is not an empty one: leave out that kind of file.
        val bookFiles = dropbox.each(warnings, "Books were not synced") { dropbox.list(DropboxBooksFolder, false) }
        val booksListed = bookFiles != null
        val cloudBooks = linkedMapOf<String, SyncCloudFile>()
        for (file in bookFiles.orEmpty()) {
            val stem = file.path.substringAfterLast('/').substringBeforeLast('.', "")
            if (stem.length == 64 && stem.all { it in '0'..'9' || it in 'a'..'f' }) {
                cloudBooks[stem] = file
            }
        }
        val cloudFiles = cloudBooks.keys.toMutableSet()

        val prefs = currentConfig.prefs
        if (prefs.progressMask() != 0) {
            dropbox.each(warnings, "The history for Progress was not synced") {
                warnings += library.history.syncCloud(dropbox, prefs.progressMask()) {
                    SyncJobs.report(appContext, SyncJob.DropboxKey, it)
                }
            }
        }
        var reviewSyncedItems = 0
        var reviewSyncedMedia = 0
        if (library.review.enabled && prefs.reviewCards) {
            dropbox.each(warnings, "Review cards were not synced") {
                val review = reviewSyncCloud(appContext.filesDir.path, dropbox, prefs.reviewMedia)
                reviewSyncedItems = review.items.toInt()
                reviewSyncedMedia = review.media.toInt()
                warnings += review.problems
            }
            withContext(Dispatchers.Main) { library.review.onSynced() }
        }
        val audioFiles = if (prefs.audio) {
            dropbox.each(warnings, "Read-aloud audio was not synced") { dropbox.list(DropboxAudioFolder, true) }
        } else {
            emptyList()
        }
        val audioListed = audioFiles != null
        val cloudAudio = audioFiles.orEmpty().associateBy { it.path.lowercase() }
        val cloudAudioPaths = cloudAudio.keys.toHashSet()
        val analysisFiles = if (prefs.bookAnalysis) {
            dropbox.each(warnings, "Book analyses were not synced") { dropbox.list(DropboxAnalysisFolder, true) }
        } else {
            emptyList()
        }
        val analysesListed = analysisFiles != null
        val cloudAnalyses = analysisFiles.orEmpty().associateBy { it.path.lowercase() }
        val cloudAnalysisPaths = cloudAnalyses.keys.toHashSet()
        var booksDownloaded = 0
        var booksUploaded = 0
        var audioDownloaded = 0
        var audioUploaded = 0
        var analysesDownloaded = 0
        var analysesUploaded = 0
        var placesUpdated = 0
        var sessionsMerged = 0
        var savedMerged = 0
        var settingsApplied = false
        val conflictsByBook = linkedMapOf<Pair<String, String>, DropboxPositionConflict>()
        val discoveredBooks = linkedMapOf<String, RemoteCloudBook>()
        val mergedAudioPacks = linkedMapOf<String, LinkedHashMap<String, CloudAudioPack>>()

        // Seed known audio packs from our own previous list (only those still on Dropbox)
        // so we never re-pack and re-upload audio we already uploaded earlier.
        ownPreviousState?.books?.forEach { (bookId, book) ->
            for (pack in book.audioPacks) {
                val expectedPath = DropboxSyncClient.cloudAudioPackPath(bookId, pack.hash).lowercase()
                if (expectedPath in cloudAudioPaths) {
                    mergedAudioPacks.getOrPut(bookId) { linkedMapOf() }[pack.hash] = pack
                }
            }
        }

        // Merge incoming tombstones from our own previous cloud state & all remote devices FIRST.
        var combinedRemoteTombstones = ownPreviousState?.tombstones ?: LanSyncTombstones()
        for (remote in remotes) {
            combinedRemoteTombstones = combinedRemoteTombstones.mergedWith(remote.tombstones)
        }
        val tombOutcome = library.applyRemoteTombstones(combinedRemoteTombstones, prefs)
        val mergedTombstones = tombOutcome.tombstones
        val booksDeleted = tombOutcome.booksDeleted
        savedMerged += tombOutcome.savedPruned

        // Collect all remote books and audio pack metadata across remote devices.
        val maxLiveAddedAt = linkedMapOf<String, Long>()
        withContext(Dispatchers.Main) { library.books }.forEach { b ->
            maxLiveAddedAt[b.id] = maxOf(maxLiveAddedAt[b.id] ?: 0L, mergedTombstones.addedAt(b.id))
        }
        for (remote in remotes) {
            for ((bookId, book) in remote.books) {
                maxLiveAddedAt[bookId] = maxOf(maxLiveAddedAt[bookId] ?: 0L, book.addedAt)
                if (mergedTombstones.synced.isBookDeleted(bookId, book.addedAt)) continue
                val file = cloudBooks[bookId]
                if (file != null) {
                    val prevAdded = discoveredBooks[bookId]?.offer?.addedAt ?: 0L
                    discoveredBooks[bookId] = RemoteCloudBook(
                        id = book.id,
                        title = book.title,
                        filename = book.filename,
                        format = book.format,
                        bytes = book.bytes,
                        deviceName = remote.deviceName,
                        offer = book.toOffer().copy(addedAt = maxOf(prevAdded, book.addedAt)),
                        file = file,
                    )
                }
                for (pack in book.audioPacks) {
                    val expectedPath = DropboxSyncClient.cloudAudioPackPath(bookId, pack.hash).lowercase()
                    if (expectedPath in cloudAudioPaths) {
                        mergedAudioPacks.getOrPut(bookId) { linkedMapOf() }[pack.hash] = pack
                    }
                }
            }
        }

        // Also surface orphan cloud book files under /books/<sha256>.<ext> not listed in any remote state.
        for ((bookId, file) in cloudBooks) {
            val remotePath = file.path
            if (bookId in discoveredBooks) continue
            val liveAdded = maxLiveAddedAt[bookId] ?: 0L
            if (mergedTombstones.synced.isBookDeleted(bookId, liveAdded)) continue
            val fmt = if (remotePath.endsWith(".txt", ignoreCase = true)) ImportFormat.TXT else ImportFormat.EPUB
            val fallbackName = "$bookId.${fmt.extension}"
            discoveredBooks[bookId] = RemoteCloudBook(
                id = bookId,
                title = fallbackName,
                filename = fallbackName,
                format = fmt,
                bytes = null,
                deviceName = "Dropbox",
                offer = LanOffer(
                    id = bookId,
                    title = fallbackName,
                    filename = fallbackName,
                    format = fmt,
                    bytes = null,
                    place = null,
                ),
                file = file,
            )
        }

        // Clean up cloud book binaries & audio folders in Dropbox for globally deleted books.
        val cloudToDelete = cloudBooks.entries
            .filter { (bookId, _) ->
                val liveAdded = maxLiveAddedAt[bookId] ?: 0L
                mergedTombstones.synced.isBookDeleted(bookId, liveAdded)
            }
            .map { it.key to it.value.path }
        for ((bookId, remotePath) in cloudToDelete) {
            runCatching { dropbox.delete(remotePath) }
                .onSuccess {
                    cloudBooks.remove(bookId)
                    cloudFiles.remove(bookId)
                }
            val audioFolder = "$DropboxAudioFolder/$bookId"
            val audioPrefix = "${audioFolder.lowercase()}/"
            if (cloudAudioPaths.any { it.startsWith(audioPrefix) }) {
                runCatching { dropbox.delete(audioFolder) }
                    .onSuccess {
                        cloudAudioPaths.removeAll { it.startsWith(audioPrefix) }
                        mergedAudioPacks.remove(bookId)
                    }
            }
        }

        // 1. Auto-download missing cloud books BEFORE merging reading state & audio so they arrive in one pass.
        var localBooks = withContext(Dispatchers.Main) { library.books.associateBy { it.id } }
        val pendingDeletes = withContext(Dispatchers.Main) { library.pendingDeleteBookIds() }
        if (prefs.bookFiles) {
            val missing = discoveredBooks.values.filter {
                it.id !in localBooks && it.id !in pendingDeletes &&
                    !mergedTombstones.isAutoDownloadSuppressed(it.id, it.offer.addedAt)
            }.sortedBy { it.file.bytes }
            val total = missing.sumOf { it.file.bytes }
            var before = 0uL
            for (entry in missing) {
                currentCoroutineContext().ensureActive()
                val span = DropboxSpan(entry.title, before, total)
                before += entry.file.bytes
                dropbox.each(warnings, "“${entry.title}” was not downloaded") {
                    fetchBook(dropbox, entry, span, manual = false)
                    booksDownloaded++
                }
            }
            if (booksDownloaded > 0) {
                localBooks = withContext(Dispatchers.Main) { library.books.associateBy { it.id } }
            }
        }

        // 2. Merge places, shelf metadata, saved items, sessions, and settings from all remote devices.
        // Collect remote reading places per book across all remote devices first, then reduce
        // in memory to a single winning place per book (zero redundant multi-device applies).
        val remotePlaceCandidates = linkedMapOf<String, MutableList<Pair<DeviceCloudState, CloudBookState>>>()
        for (remote in remotes) {
            for ((bookId, book) in remote.books) {
                if (bookId !in localBooks) continue
                if (mergedTombstones.synced.isBookDeleted(bookId, book.addedAt)) continue

                val resetTs = mergedTombstones.synced.bookResets[bookId] ?: 0L
                if (prefs.places && book.place != null && (resetTs == 0L || book.place.updatedAt > resetTs)) {
                    remotePlaceCandidates.getOrPut(bookId) { mutableListOf() }.add(remote to book)
                }

                if (prefs.shelf && book.options != null) {
                    dropbox.each(warnings, "The import options of “${localBooks.getValue(bookId).title}” were not synced") {
                        library.applyOptions(bookId, book.options, book.optionsUpdatedAt)
                    }
                }

                if (prefs.shelf && book.shelf != null) {
                    dropbox.each(warnings, "The shelf details of “${localBooks.getValue(bookId).title}” were not synced") {
                        library.applyShelf(bookId, book.shelf)
                    }
                }

                if (prefs.savedItems && book.savedItems.isNotEmpty()) {
                    if (dropbox.each(warnings, "The saved passages of “${localBooks.getValue(bookId).title}” were not synced") { library.mergeSavedItems(bookId, book.savedItems) } == true) {
                        savedMerged++
                    }
                }

                if (prefs.bookAnalysis && book.analysisMetaJson != null) {
                    val incomingMeta = book.analysisMetaJson
                    val curMeta = library.readSyncedAnalysisMeta(bookId)
                    if (io.github.caocaochan.hanstat.readerbridge.syncAnalysisMetaBeats(incomingMeta.toString(), curMeta?.toString())) {
                        val hash = incomingMeta.optString("hash", "")
                        val remotePath = DropboxSyncClient.cloudAnalysisPath(bookId, hash)
                        val file = cloudAnalyses[remotePath.lowercase()]
                        if (file != null && file.bytes in 1uL..DropboxMaxAnalysisBytes.toULong()) {
                            val title = localBooks.getValue(bookId).title
                            val imported = dropbox.each(warnings, "The analysis of “$title” was not downloaded") {
                                val bytes = dropbox.get(file.path, DropboxMaxAnalysisBytes.toULong())
                                library.importSyncedAnalysisBytes(bookId, bytes)
                            }
                            if (imported == true) analysesDownloaded++
                        }
                    }
                }
            }

            if (prefs.sessions && remote.sessions.isNotEmpty()) {
                sessionsMerged += dropbox.each(warnings, "Reading sessions from “${remote.deviceName}” were not synced") {
                    library.mergeSyncSessions(remote.sessions)
                } ?: 0
            }

            // NEVER inflate scalar timestamps with remote.updatedAt (fallbackTs bug removed)!
            val desired = prefs.settingsChoice()
            val ts = remote.settings.updatedAt
            val choice = LanSettingsChoice(
                direction = desired.direction && remote.settings.direction != null &&
                    library.shouldApplyScalarSetting("direction", ts["direction"] ?: 0L),
                typography = desired.typography && remote.settings.typography != null &&
                    library.shouldApplyScalarSetting("typography", ts["typography"] ?: 0L),
                theme = desired.theme && remote.settings.theme != null &&
                    library.shouldApplyScalarSetting("theme", ts["theme"] ?: 0L),
                dictOrder = desired.dictOrder && remote.settings.dictionaries != null &&
                    library.shouldApplyScalarSetting("dict_order", ts["dict_order"] ?: 0L),
                dictEnabled = desired.dictEnabled && remote.settings.dictionaries != null &&
                    library.shouldApplyScalarSetting("dict_enabled", ts["dict_enabled"] ?: 0L),
                vocabulary = desired.vocabulary && remote.settings.vocabulary != null,
                tracker = desired.tracker && remote.settings.tracker != null &&
                    library.shouldApplyScalarSetting("tracker", ts["tracker"] ?: 0L),
                customColumns = desired.customColumns && remote.settings.customColumns != null,
                skipHapax = desired.skipHapax && remote.settings.skipHapax != null &&
                    library.shouldApplyScalarSetting("skip_hapax", ts["skip_hapax"] ?: 0L),
                lastingtales = desired.lastingtales && remote.settings.lastingtales != null,
                studiedLanguages = desired.studiedLanguages && remote.settings.studiedLanguages != null &&
                    library.shouldApplyScalarSetting("studied_languages", ts["studied_languages"] ?: 0L),
                readingPlan = desired.readingPlan && remote.settings.readingPlanJson != null,
                analysisOverrides = desired.analysisOverrides && remote.settings.analysisOverridesJson != null,
                hiddenRecent = desired.hiddenRecent && remote.settings.hiddenRecentJson != null,
                goalHistory = desired.goalHistory && remote.settings.goalHistoryJson != null,
                customThemes = desired.customThemes && remote.settings.customThemesJson != null,
                readerPresets = desired.readerPresets && remote.settings.readerPresetsJson != null,
                catalogues = desired.catalogues && remote.settings.cataloguesJson != null,
                ankiSettings = desired.ankiSettings && remote.settings.ankiConfigJson != null,
                ankiKnown = desired.ankiKnown && remote.settings.ankiKnownJson != null,
                popupSettings = desired.popupSettings && remote.settings.popupSettingsJson != null,
                readerPrefs = desired.readerPrefs && remote.settings.readerPrefsJson != null,
                readingSpeeds = desired.readingSpeeds && remote.settings.readingSpeedsJson != null,
                savedWords = desired.savedWords && remote.settings.savedWordsJson != null,
                comics = desired.comics && remote.settings.comicsJson != null,
                mascotSound = desired.mascotSound && remote.settings.mascotSoundJson != null,
                columnLayout = desired.columnLayout && remote.settings.columnLayoutJson != null,
                shortcuts = desired.shortcuts && remote.settings.shortcutsJson != null,
                dictManifest = desired.dictManifest && remote.settings.dictManifestJson != null,
                ttsPrefs = desired.ttsPrefs && remote.settings.ttsPrefsJson != null,
                bookStyleRatings = desired.bookStyleRatings && remote.settings.bookStyleRatingsJson != null,
                userDictOverrides = desired.userDictOverrides && remote.settings.userDictOverridesJson != null,
                appAppearance = desired.appAppearance && remote.settings.appAppearanceJson != null,
            )
            if (choice.any) {
                val applied = library.applyPortableSettings(
                    remote.settings,
                    choice,
                    syncLayoutAcrossFormFactors = prefs.syncLayoutAcrossFormFactors,
                    problems = warnings,
                )
                if (applied.replaces) settingsApplied = true
            }
        }

        // Reduce and batch-apply winning remote reading positions (0 book opens, 1 batch write).
        if (prefs.places && remotePlaceCandidates.isNotEmpty()) {
            val snapshotPlaces = withContext(Dispatchers.Main) {
                remotePlaceCandidates.keys.mapNotNull { id -> library.currentPlace(id)?.let { id to it } }.toMap()
            }
            val batchRequests = mutableListOf<OfflineLibraryModel.PlaceReceiveRequest>()
            val sameAcks = linkedMapOf<String, String>()
            for ((bookId, candidates) in remotePlaceCandidates) {
                val initialImported = snapshotPlaces[bookId]
                var effective: LanPlace? = initialImported?.portable
                var winning: Pair<DeviceCloudState, CloudBookState>? = null
                val bookConflicts = linkedMapOf<String, Pair<DeviceCloudState, CloudBookState>>()
                for ((remote, book) in candidates) {
                    val incoming = book.place ?: continue
                    when (comparePlaces(effective, incoming)) {
                        LanPlaceChange.Apply -> {
                            bookConflicts.remove(remote.deviceId)
                            val mergedHist = appendPlaceHistory(
                                appendPlaceHistory(incoming.history, incoming.base),
                                incoming.revision,
                            )
                            effective = incoming.copy(base = incoming.revision, history = mergedHist)
                            winning = remote to book
                        }
                        LanPlaceChange.Same -> {
                            bookConflicts.remove(remote.deviceId)
                            if (winning == null) {
                                sameAcks[bookId] = incoming.revision
                            }
                        }
                        LanPlaceChange.Conflict -> {
                            if (effective != null) {
                                bookConflicts[remote.deviceId] = remote to book
                            } else {
                                val mergedHist = appendPlaceHistory(
                                    appendPlaceHistory(incoming.history, incoming.base),
                                    incoming.revision,
                                )
                                effective = incoming.copy(base = incoming.revision, history = mergedHist)
                                winning = remote to book
                            }
                        }
                        LanPlaceChange.Older -> Unit
                    }
                }
                winning?.let { (remote, book) ->
                    batchRequests += OfflineLibraryModel.PlaceReceiveRequest(
                        offer = book.toOffer(),
                        expected = initialImported,
                        sourceDevice = remote.deviceName,
                    )
                }
                val eff = effective
                for ((devId, pair) in bookConflicts) {
                    val (remote, book) = pair
                    val incoming = book.place ?: continue
                    if (eff != null && comparePlaces(eff, incoming) == LanPlaceChange.Conflict) {
                        conflictsByBook[bookId to devId] = DropboxPositionConflict(
                            deviceName = remote.deviceName,
                            bookId = bookId,
                            bookTitle = localBooks.getValue(bookId).title,
                            phoneChapter = eff.position.spine.toInt() + 1,
                            cloudChapter = incoming.position.spine.toInt() + 1,
                            cloudExcerpt = incoming.passage?.excerpt.orEmpty(),
                            cloudOffer = book.toOffer(),
                        )
                    }
                }
            }
            if (batchRequests.isNotEmpty()) {
                val applied = dropbox.each(warnings, "Reading positions were not synced") {
                    library.receivePlaces(batchRequests)
                }.orEmpty()
                placesUpdated += applied.size
            }
            if (sameAcks.isNotEmpty()) {
                library.acknowledgeRevisions(sameAcks)
            }
        }

        // 3. Auto-download missing audio packs for local books (skipping audio cleared by tombstone).
        if (prefs.audio) {
            val bookRemoteUpdatedMs = linkedMapOf<String, Long>()
            for (remote in remotes) {
                val rMs = remote.updatedAt * 1000L
                for (bid in remote.books.keys) {
                    val prev = bookRemoteUpdatedMs[bid] ?: 0L
                    if (rMs > prev) bookRemoteUpdatedMs[bid] = rMs
                }
            }
            val missing = mergedAudioPacks.flatMap { (bookId, packMap) ->
                if (bookId !in localBooks) return@flatMap emptyList()
                val localAudio = library.collectBookAudioFiles(bookId)
                val remoteMtimeMs = bookRemoteUpdatedMs[bookId] ?: 0L
                packMap.values.filter { pack ->
                    pack.files.isEmpty() || pack.files.any { rel ->
                        rel !in localAudio && !mergedTombstones.synced.isAudioDeleted(bookId, rel, remoteMtimeMs)
                    }
                }.mapNotNull { pack ->
                    cloudAudio[DropboxSyncClient.cloudAudioPackPath(bookId, pack.hash).lowercase()]?.let { Triple(bookId, pack, it) }
                }
            }.sortedBy { it.third.bytes }
            val total = missing.sumOf { it.third.bytes }
            var before = 0uL
            for ((bookId, pack, file) in missing) {
                currentCoroutineContext().ensureActive()
                val what = "Audio of “${localBooks.getValue(bookId).title}”"
                val span = DropboxSpan(what, before, total)
                before += file.bytes
                val zip = staged("audio_${pack.hash}.zip")
                try {
                    dropbox.each(warnings, "$what was not downloaded") {
                        if (file.bytes > DropboxMaxAudioPackBytes.toULong()) throw IOException("The file is too large.")
                        dropbox.download(file, zip.path, span)
                        audioDownloaded += library.extractAudioPackZip(bookId, pack.hash, zip)
                    }
                } finally {
                    zip.delete()
                }
            }
        }

        // 4. Auto-upload missing local books and incremental audio packs.
        val (freshBooks, freshPlaces, freshPendingDeletes) = withContext(Dispatchers.Main) {
            val bList = library.books
            val pMap = bList.mapNotNull { b -> library.currentPlace(b.id)?.let { b.id to it } }.toMap()
            Triple(bList, pMap, library.pendingDeleteBookIds())
        }
        // One whose new file is not here yet stays on this device only.
        val marks = library.tombstonesStore.load()
        val sharedBooks = freshBooks.filterNot { it.id in freshPendingDeletes || marks.replacedBy(it.id) != null }
        // Other devices refuse a longer list.
        val cappedBooks = if (sharedBooks.size <= MaxSyncBooks) sharedBooks else {
            warnings += "Positions and notes of ${sharedBooks.size - MaxSyncBooks} books were left out: Dropbox sync has those of the $MaxSyncBooks books you opened last."
            sharedBooks.sortedByDescending { freshPlaces[it.id]?.openedAt ?: 0L }.take(MaxSyncBooks)
        }
        if (prefs.bookFiles && booksListed) {
            val missing = sharedBooks.filter { it.id !in cloudFiles }.sortedBy { it.document.length() }
            val total = missing.sumOf { it.document.length() }.toULong()
            var before = 0uL
            for (book in missing) {
                currentCoroutineContext().ensureActive()
                val span = DropboxSpan(book.title, before, total)
                before += book.document.length().toULong()
                dropbox.each(warnings, "“${book.title}” was not uploaded") {
                    uploadFile(dropbox, book, span)
                    cloudFiles.add(book.id)
                    booksUploaded++
                }
            }
        }
        if (prefs.audio && audioListed) {
            val nowMs = System.currentTimeMillis()
            val openBookId = activeReaderBookId
            for (book in cappedBooks) {
                currentCoroutineContext().ensureActive()
                val what = "Audio of “${book.title}”"
                val localAudio = library.collectBookAudioFiles(book.id)
                if (localAudio.isEmpty()) continue
                val existingPacks = mergedAudioPacks.getOrPut(book.id) { linkedMapOf() }
                val covered = existingPacks.values.flatMapTo(hashSetOf()) { it.files }
                val missing = localAudio.entries
                    .filter { it.key !in covered }
                    .map { it.key to it.value }
                if (!shouldUploadAudioBatch(manual, openBookId == book.id, missing, nowMs)) continue
                val compacting = existingPacks.size >= AudioPackCompactThreshold
                val toPack = if (compacting) {
                    localAudio.entries.map { it.key to it.value }
                } else {
                    missing
                }
                val packs = runCatching { library.buildAudioPackZips(toPack) }.getOrDefault(emptyList())
                if (compacting) {
                    val compacted = linkedMapOf<String, CloudAudioPack>()
                    var allOk = packs.isNotEmpty()
                    for ((pack, zipFile) in packs) {
                        try {
                            if (compacted.size >= DropboxMaxAudioPacksPerBook) continue
                            val packPath = DropboxSyncClient.cloudAudioPackPath(book.id, pack.hash)
                            val sent = dropbox.each(warnings, "$what was not uploaded") {
                                if (packPath.lowercase() !in cloudAudioPaths) {
                                    dropbox.upload(packPath, zipFile.path, DropboxSpan(what, 0u, zipFile.length().toULong()))
                                    cloudAudioPaths.add(packPath.lowercase())
                                }
                                compacted[pack.hash] = pack
                            }
                            if (sent == null) allOk = false
                        } finally {
                            zipFile.delete()
                        }
                    }
                    if (allOk && compacted.isNotEmpty()) {
                        val oldPacks = existingPacks.values.toList()
                        val newPacks = compacted.values.toList()
                        val otherPacks = remotes.flatMap { it.books[book.id]?.audioPacks.orEmpty() }
                        existingPacks.clear()
                        existingPacks.putAll(compacted)
                        audioUploaded += missing.size
                        // Delete obsolete pre-compaction audio pack ZIPs in Dropbox not referenced by other devices.
                        val obsolete = DropboxSyncClient.obsoleteAudioPackPaths(
                            book.id,
                            oldPacks,
                            newPacks,
                            otherPacks,
                        )
                        for (oldPath in obsolete) {
                            runCatching { dropbox.delete(oldPath) }
                                .onSuccess { cloudAudioPaths.remove(oldPath.lowercase()) }
                        }
                    }
                } else {
                    for ((pack, zipFile) in packs) {
                        try {
                            if (existingPacks.size >= DropboxMaxAudioPacksPerBook) continue
                            val packPath = DropboxSyncClient.cloudAudioPackPath(book.id, pack.hash)
                            dropbox.each(warnings, "$what was not uploaded") {
                                if (packPath.lowercase() !in cloudAudioPaths) {
                                    dropbox.upload(packPath, zipFile.path, DropboxSpan(what, 0u, zipFile.length().toULong()))
                                    cloudAudioPaths.add(packPath.lowercase())
                                    audioUploaded += pack.files.size
                                }
                                existingPacks[pack.hash] = pack
                            }
                        } finally {
                            zipFile.delete()
                        }
                    }
                }
            }
        }

        // 4b. Fonts, reader backgrounds, the goal sound and dictionaries.
        val latestTombstones = library.tombstonesStore.load()
        if (prefs.dictBundles) migrateLegacyDropboxDictFolder(dropbox)
        // Nothing is deleted there while a device could not be asked what it uses.
        val theirCovers = if (!allRead) null else coverPicturesOf(
            remotes.flatMap { r -> r.books.values.mapNotNull { it.shelf?.json()?.toString() } },
            remotes.mapNotNull { it.settings.comicsJson?.toString() },
        )
        val files = SyncFiles(appContext)
            .syncCloud(library.dictStore.openEngine(), dropbox, prefs, currentConfig.dictBytesAllowed, theirCovers)
        library.makeCovers()
        if (files.dictionariesChanged) dropbox.each(warnings, "The new dictionaries could not be opened") { library.reloadDictionariesFromDisk() }
        warnings.addAll(files.warnings)
        dropbox.clockWarning()?.let { warnings += it }
        // Throws the reason if the connection is gone.
        if (dropbox.ended() != null) dropbox.signIn()
        currentCoroutineContext().ensureActive()
        step(SyncStep.Saving)
        val assetsSynced = (files.downloaded + files.uploaded).toInt()

        // 5. Export refreshed local state (after applying non-conflicting remote updates) and upload our own device file.
        val exportedBooks = linkedMapOf<String, CloudBookState>()
        val exportedPlaceRevisions = linkedMapOf<String, String>()
        val exportPassages = if (prefs.places) {
            val entries = cappedBooks.mapNotNull { book -> freshPlaces[book.id]?.let { book to it } }
            library.resolvePassagesForExport(entries) { done, total ->
                SyncJobs.report(
                    appContext,
                    SyncJob.DropboxKey,
                    SyncProgress(SyncStep.Saving, "Preparing reading positions: $done of $total", done.toLong(), total.toLong()),
                )
            }
        } else {
            emptyMap()
        }
        for (book in cappedBooks) {
            val size = runCatching { Files.size(book.document.toPath()) }.getOrNull()
            val place = freshPlaces[book.id]?.portable?.takeIf { prefs.places }?.let { saved ->
                exportedPlaceRevisions[book.id] = saved.revision
                val passage = saved.passage ?: exportPassages[book.id]
                if (passage != null) saved.copy(passage = passage) else saved
            }
            val shelf = if (prefs.shelf) library.shelfMeta(book) else null
            val savedItems = if (prefs.savedItems) library.exportSavedItems(book) else emptyList()
            val before = ownPreviousState?.books?.get(book.id)
            val audioPacks = when {
                !prefs.audio -> emptyList()
                !audioListed -> before?.audioPacks.orEmpty()
                else -> mergedAudioPacks[book.id]?.values?.toList().orEmpty().take(DropboxMaxAudioPacksPerBook)
            }
            val analysisMeta = if (prefs.bookAnalysis && !analysesListed) before?.analysisMetaJson else if (prefs.bookAnalysis) {
                val localMeta = library.readSyncedAnalysisMeta(book.id)
                if (localMeta != null) {
                    val hash = localMeta.optString("hash", "")
                    val remotePath = DropboxSyncClient.cloudAnalysisPath(book.id, hash)
                    val lower = remotePath.lowercase()
                    val ready = if (lower in cloudAnalysisPaths) {
                        true
                    } else {
                        val f = library.syncedAnalysisFile(book.id)
                        if (f.isFile && f.length() in 1L..DropboxMaxAnalysisBytes) {
                            dropbox.each(warnings, "The analysis of “${book.title}” was not uploaded") {
                                dropbox.put(remotePath, f.readBytes())
                                cloudAnalysisPaths.add(lower)
                                analysesUploaded++
                                true
                            } == true
                        } else false
                    }
                    if (ready) localMeta else null
                } else null
            } else null
            val filename = book.filename.filterNot { it.isISOControl() || it in "/\\:" }.take(60).ifBlank { "Book" }
            exportedBooks[book.id] = CloudBookState(
                id = book.id,
                title = book.title.take(250),
                filename = filename,
                format = book.format,
                bytes = size,
                hasCloudFile = if (booksListed) book.id in cloudFiles else before?.hasCloudFile == true,
                place = place,
                options = book.options,
                optionsUpdatedAt = library.getBookMetaTs("options", book.id),
                shelf = shelf,
                savedItems = savedItems,
                audioPacks = audioPacks,
                analysisMetaJson = analysisMeta,
                addedAt = latestTombstones.addedAt(book.id),
            )
        }
        val exportedSettings = library.exportPortableSettings(prefs.settingsChoice(), appDark, warnings)
        val exportedSessions = if (prefs.sessions) library.exportSyncSessions(MaxSyncSessions) else emptyList()
        val localState = DeviceCloudState(
            version = DropboxStateVersion,
            deviceId = deviceId,
            deviceName = deviceName,
            platform = "android",
            updatedAt = System.currentTimeMillis() / 1000L,
            books = exportedBooks,
            settings = exportedSettings,
            sessions = exportedSessions,
            tombstones = latestTombstones.synced,
            voicesJson = ownPreviousState?.voicesJson,
        )
        val upload = io.github.caocaochan.hanstat.readerbridge.dropboxDeviceUpload(localState.json().toString())
        warnings += upload.leftOut
        upload.extra?.let { dropbox.put(ownExtraPath, it) }
        dropbox.put(ownPath, upload.main)
        if (upload.extra == null && ownHadExtra) {
            quietly { dropbox.delete(ownExtraPath) }
        }
        // Analyses replaced by newer ones, or of books deleted everywhere. Only when every device's
        // list was read: what one of them names is in use.
        if (prefs.bookAnalysis && analysesListed && allRead) {
            val kept = (remotes + localState).flatMap { device ->
                device.books.values.mapNotNull { b ->
                    b.analysisMetaJson?.optString("hash")?.takeIf { it.isNotEmpty() }?.let { DropboxSyncClient.cloudAnalysisPath(b.id, it) }
                }
            }
            val files = analysisFiles.orEmpty()
            io.github.caocaochan.hanstat.readerbridge.dropboxObsoleteAnalysisPaths(
                files.map { it.path }, files.map { it.serverMs }, kept, System.currentTimeMillis().toULong(),
            ).forEach { path -> quietly { dropbox.delete(path) } }
        }
        if (exportedPlaceRevisions.isNotEmpty()) {
            library.acknowledgeRevisions(exportedPlaceRevisions)
        }

        val parts = buildList {
            fun part(n: Int, one: String, many: String, what: String = "") {
                if (n > 0) add("$n ${if (n == 1) one else many}$what")
            }
            part(booksDownloaded, "book", "books", " received")
            part(booksUploaded, "book", "books", " sent")
            part(booksDeleted, "book", "books", " deleted")
            part(audioDownloaded + audioUploaded, "audio file", "audio files")
            part(assetsSynced, "dictionary, font or other file", "dictionaries, fonts and other files")
            part(placesUpdated, "position", "positions")
            part(sessionsMerged, "reading session", "reading sessions")
            part(savedMerged, "book’s notes", "books’ notes")
            part(reviewSyncedItems, "review update", "review updates")
            part(reviewSyncedMedia, "card media file", "card media files")
            part(analysesDownloaded + analysesUploaded, "book analysis", "book analyses")
            if (settingsApplied) add("settings")
        }
        val summary = when {
            parts.isNotEmpty() -> "Synced: ${parts.joinToString()}"
            remotes.isEmpty() -> "Uploaded. No other device uses this Dropbox yet."
            else -> "Everything is up to date."
        }
        // A place taken later may have settled one that was found earlier.
        val open = withContext(Dispatchers.Main) {
            conflictsByBook.values.filter { conflict ->
                val place = conflict.cloudOffer.place
                place != null && comparePlaces(library.currentPlace(conflict.bookId)?.portable, place) == LanPlaceChange.Conflict
            }
        }
        return SyncOutcome(
            summary = summary,
            conflicts = open,
            remoteBooks = discoveredBooks.values.toList(),
            cloudFiles = cloudFiles.takeIf { booksListed },
            warnings = warnings,
            askSpace = files.ask,
        )
    }

    private fun migrateLegacyDropboxDictFolder(dropbox: Dropbox) {
        val prefs = appContext.getSharedPreferences("dropbox_sync_migrations", Context.MODE_PRIVATE)
        if (prefs.getBoolean("migrated_dicts_folder_v1", false)) return
        val legacyEntries = runCatching { dropbox.list(DropboxLegacyAndroidDictsFolder, false) }.getOrNull() ?: return
        if (legacyEntries.isEmpty()) {
            prefs.edit().putBoolean("migrated_dicts_folder_v1", true).apply()
            return
        }
        var allHandled = true
        for (fromPath in legacyEntries.map { it.path }) {
            val fname = fromPath.substringAfterLast('/')
            val toPath = "$DropboxAssetsDictsFolder/$fname"
            val moved = runCatching { dropbox.rename(fromPath, toPath) }.getOrNull()
            if (moved == false) {
                // Destination already exists in `/assets/dicts`; remove the legacy duplicate.
                quietly { dropbox.delete(fromPath) }
            } else if (moved == null) {
                allHandled = false
            }
        }
        if (allHandled) {
            quietly { dropbox.delete(DropboxLegacyAndroidDictsFolder) }
            prefs.edit().putBoolean("migrated_dicts_folder_v1", true).apply()
        }
    }

    private data class SyncOutcome(
        val summary: String,
        val conflicts: List<DropboxPositionConflict>,
        val remoteBooks: List<RemoteCloudBook>,
        /** The books with a file in Dropbox. Null: that could not be found out. */
        val cloudFiles: Set<String>?,
        val warnings: List<String>,
        val askSpace: SyncAskSpace?,
    )

    companion object {
        private const val AutoAudioBatchMinFiles = 20
        private const val AutoAudioQuietMs = 5 * 60 * 1000L
        private const val AudioPackCompactThreshold = 48
    }
}
