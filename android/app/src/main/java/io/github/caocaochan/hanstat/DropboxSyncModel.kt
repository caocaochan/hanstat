package io.github.caocaochan.hanstat

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.security.MessageDigest
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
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
)

internal class DropboxSyncModel(
    private val library: OfflineLibraryModel,
    context: Context,
    private val scope: CoroutineScope,
) {
    private val appContext = context.applicationContext
    private val store = DropboxSyncStore(appContext)
    private val identityStore = LanPeerStore(appContext)

    var config by mutableStateOf(DropboxSyncConfig())
        private set
    var busyMessage by mutableStateOf<String?>(null)
        private set
    var authExpired by mutableStateOf(false)
        private set
    var statusMessage by mutableStateOf<String?>(null)
        private set
    var errorMessage by mutableStateOf<String?>(null)
        private set
    var pendingConflicts by mutableStateOf<List<DropboxPositionConflict>>(emptyList())
        private set
    var remoteBooks by mutableStateOf<List<RemoteCloudBook>>(emptyList())
        private set
    var cloudFileIds by mutableStateOf<Set<String>>(emptySet())
        private set
    var openScreenTick by mutableIntStateOf(0)
        private set

    private var foregrounded = false
    private var lastAppDark = false
    private var debounceJob: Job? = null
    private var periodicJob: Job? = null
    private var activeJob: Job? = null
    private var lastAutoSyncMs = 0L
    @Volatile
    private var activeReaderBookId: String? = null

    /** Track which book is currently open in the reader so TTS audio packs flush on close instead of every few lines. */
    fun setActiveReaderBook(bookId: String?) {
        val prev = activeReaderBookId
        activeReaderBookId = bookId
        if (prev != null && prev != bookId) {
            notifyLocalChange()
        }
    }

    init {
        scope.launch {
            config = withContext(Dispatchers.IO) { store.load() }
        }
    }

    fun onAppForeground(appDark: Boolean) {
        lastAppDark = appDark
        if (foregrounded) return
        foregrounded = true
        scope.launch {
            val loaded = withContext(Dispatchers.IO) { store.load() }
            config = loaded
            if (loaded.connected && loaded.autoSync && !authExpired) {
                delay(900L)
                if (foregrounded) maybeAutoSync(force = true)
            }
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
            if (foregrounded) maybeAutoSync(force = true)
        }
    }

    fun beginSignIn(activityContext: Context) {
        if (busyMessage != null) return
        val (verifier, challenge) = DropboxSyncClient.generatePkcePair()
        val state = DropboxSyncClient.generateState()
        store.savePendingOAuth(verifier, state)
        val url = DropboxSyncClient.authorizeUrl(challenge, state)
        errorMessage = null
        statusMessage = "Continue sign-in in your browser…"
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        runCatching {
            activityContext.startActivity(intent)
        }.onFailure { failure ->
            store.clearPendingOAuth()
            errorMessage = "Could not open browser for Dropbox sign-in: ${failure.message ?: "No browser available"}"
        }
    }

    fun handleAuthCallback(uri: Uri) {
        if (uri.scheme != "yedu" || uri.host != "dropbox") return
        openScreenTick++
        val oauthError = uri.getQueryParameter("error")
        if (!oauthError.isNullOrBlank()) {
            store.clearPendingOAuth()
            errorMessage = "Dropbox sign-in was cancelled ($oauthError)."
            statusMessage = null
            return
        }
        val code = uri.getQueryParameter("code")?.trim().orEmpty()
        val state = uri.getQueryParameter("state")?.trim().orEmpty()
        val pending = store.consumePendingOAuth()
        if (pending == null || state != pending.state || code.isEmpty()) {
            errorMessage = "Dropbox sign-in expired or did not match. Please try again."
            statusMessage = null
            return
        }
        activeJob?.cancel()
        busyMessage = "Completing Dropbox sign-in…"
        errorMessage = null
        activeJob = scope.launch {
            try {
                val (tokens, label) = withContext(Dispatchers.IO) {
                    val pair = DropboxSyncClient.exchangeCode(code, pending.codeVerifier)
                    val account = runCatching {
                        DropboxSyncClient.fetchAccountLabel(pair.accessToken)
                    }.getOrDefault("Dropbox account")
                    pair to account
                }
                val updated = config.copy(
                    connected = true,
                    accountLabel = label,
                    refreshToken = tokens.refreshToken,
                )
                withContext(Dispatchers.IO) { store.save(updated) }
                config = updated
                authExpired = false
                busyMessage = null
                statusMessage = "Signed in to Dropbox. Starting first sync…"
                syncNow(manual = true, appDark = lastAppDark)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                busyMessage = null
                errorMessage = bookError(failure)
            }
        }
    }

    fun setAutoSync(enabled: Boolean) {
        val updated = config.copy(autoSync = enabled)
        config = updated
        scope.launch(Dispatchers.IO) { store.save(updated) }
    }

    fun updatePrefs(transform: (LanPeerSyncPrefs) -> LanPeerSyncPrefs) {
        val updated = config.copy(prefs = transform(config.prefs))
        config = updated
        scope.launch(Dispatchers.IO) { store.save(updated) }
    }

    fun signOut() {
        activeJob?.cancel()
        activeJob = null
        debounceJob?.cancel()
        debounceJob = null
        scope.launch {
            withContext(Dispatchers.IO) { store.clear() }
            config = DropboxSyncConfig()
            busyMessage = null
            authExpired = false
            pendingConflicts = emptyList()
            remoteBooks = emptyList()
            cloudFileIds = emptySet()
            errorMessage = null
            statusMessage = "Signed out of Dropbox. Local books stay untouched."
        }
    }

    fun resolveConflict(bookId: String, useCloud: Boolean) {
        val conflict = pendingConflicts.firstOrNull { it.bookId == bookId } ?: return
        pendingConflicts = pendingConflicts.filterNot { it.bookId == bookId }
        scope.launch {
            if (useCloud) {
                val expected = library.places[bookId]
                val ok = withContext(Dispatchers.IO) {
                    runCatching { library.receivePlace(conflict.cloudOffer, expected) }.getOrDefault(false)
                }
                if (ok) {
                    statusMessage = "Applied cloud position for ${conflict.bookTitle}."
                }
            } else {
                conflict.cloudOffer.place?.revision?.let { rev ->
                    library.adoptBaseRevision(bookId, rev)
                }
                statusMessage = "Kept phone position for ${conflict.bookTitle}."
                syncNow(manual = false, appDark = lastAppDark)
            }
        }
    }

    fun syncNow(manual: Boolean, appDark: Boolean) {
        lastAppDark = appDark
        if (!config.connected || config.refreshToken.isEmpty() || busyMessage != null) return
        if (manual) {
            errorMessage = null
            busyMessage = "Syncing with Dropbox…"
        }
        val currentConfig = config
        activeJob = scope.launch {
            try {
                val outcome = withContext(Dispatchers.IO) {
                    runSyncExchange(currentConfig, appDark, manual)
                }
                val updated = config.copy(
                    lastSyncMs = System.currentTimeMillis(),
                    uploadedBookIds = config.uploadedBookIds + outcome.uploadedBookIds,
                )
                withContext(Dispatchers.IO) { store.save(updated) }
                config = updated
                authExpired = false
                cloudFileIds = outcome.cloudFiles
                remoteBooks = outcome.remoteBooks
                pendingConflicts = outcome.conflicts
                statusMessage = outcome.summary
                errorMessage = null
                lastAutoSyncMs = System.currentTimeMillis()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (expired: DropboxAuthExpiredException) {
                authExpired = true
                errorMessage = expired.message ?: "Dropbox authorization expired. Tap Reconnect."
            } catch (failure: Exception) {
                if (manual) {
                    errorMessage = bookError(failure)
                }
            } finally {
                if (manual) busyMessage = null
            }
        }
    }

    fun uploadBook(book: ImportedBook) {
        if (!config.connected || config.refreshToken.isEmpty() || busyMessage != null) return
        val refreshToken = config.refreshToken
        busyMessage = "Uploading ${book.title} to Dropbox…"
        errorMessage = null
        activeJob = scope.launch {
            try {
                withContext(Dispatchers.IO) {
                    val fileSize = book.document.length()
                    val maxBytes = book.format.maxMiB.toLong() * 1024 * 1024
                    if (fileSize <= 0L || fileSize > maxBytes) {
                        throw IOException("${book.title} exceeds the cloud upload limit.")
                    }
                    val digest = sha256File(book.document)
                    if (digest != book.id) {
                        throw IOException("${book.title} changed on disk; re-import before uploading.")
                    }
                    val access = DropboxSyncClient.refreshAccessToken(refreshToken)
                    DropboxSyncClient.uploadFile(
                        access,
                        DropboxSyncClient.cloudBookPath(book.id, book.format),
                        book.document,
                    )
                }
                val updated = config.copy(uploadedBookIds = config.uploadedBookIds + book.id)
                withContext(Dispatchers.IO) { store.save(updated) }
                config = updated
                cloudFileIds = cloudFileIds + book.id
                statusMessage = "Uploaded ${book.title} to Dropbox."
                busyMessage = null
                // Push updated state file so other devices see has_cloud_file = true.
                syncNow(manual = false, appDark = lastAppDark)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (expired: DropboxAuthExpiredException) {
                authExpired = true
                busyMessage = null
                errorMessage = expired.message ?: "Dropbox authorization expired. Tap Reconnect."
            } catch (failure: Exception) {
                busyMessage = null
                errorMessage = bookError(failure)
            }
        }
    }

    fun downloadCloudBook(entry: RemoteCloudBook) {
        if (!config.connected || config.refreshToken.isEmpty() || busyMessage != null) return
        val refreshToken = config.refreshToken
        busyMessage = "Downloading ${entry.title} from Dropbox…"
        errorMessage = null
        activeJob = scope.launch {
            try {
                withContext(Dispatchers.IO) {
                    val access = DropboxSyncClient.refreshAccessToken(refreshToken)
                    val maxBytes = entry.format.maxMiB.toLong() * 1024 * 1024
                    val tmpFile = File(appContext.cacheDir, "dropbox_book_${entry.id}_${System.nanoTime()}.tmp")
                    try {
                        val size = DropboxSyncClient.downloadToFile(
                            access,
                            DropboxSyncClient.cloudBookPath(entry.id, entry.format),
                            tmpFile,
                            maxBytes,
                        )
                        val digest = sha256File(tmpFile)
                        if (digest != entry.id) {
                            throw IOException("Downloaded book failed SHA-256 verification.")
                        }
                        val offer = entry.offer.copy(bytes = size)
                        tmpFile.inputStream().use { ins ->
                            library.receive(
                                offer,
                                IncomingBook(ins, size),
                                entry.offer.options,
                                manualDownload = true,
                            )
                        }
                        if (entry.offer.shelf != null) {
                            runCatching { library.applyShelf(entry.id, entry.offer.shelf) }
                        }
                        if (!entry.offer.savedItems.isNullOrEmpty()) {
                            runCatching { library.mergeSavedItems(entry.id, entry.offer.savedItems) }
                        }
                        if (entry.offer.place != null) {
                            val expected = withContext(Dispatchers.Main) { library.places[entry.id] }
                            runCatching { library.receivePlace(offer, expected) }
                        }
                    } finally {
                        tmpFile.delete()
                    }
                }
                statusMessage = "Downloaded ${entry.title} from Dropbox."
                busyMessage = null
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (expired: DropboxAuthExpiredException) {
                authExpired = true
                busyMessage = null
                errorMessage = expired.message ?: "Dropbox authorization expired. Tap Reconnect."
            } catch (failure: Exception) {
                busyMessage = null
                errorMessage = bookError(failure)
            }
        }
    }

    private fun maybeAutoSync(force: Boolean) {
        if (!config.connected || !config.autoSync || authExpired || busyMessage != null) return
        val now = System.currentTimeMillis()
        val minInterval = if (force) 6_000L else 120_000L
        if (now - lastAutoSyncMs < minInterval) return
        lastAutoSyncMs = now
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

    private suspend fun runSyncExchange(
        currentConfig: DropboxSyncConfig,
        appDark: Boolean,
        manual: Boolean,
    ): SyncOutcome {
        val access = DropboxSyncClient.refreshAccessToken(currentConfig.refreshToken)
        val deviceId = identityStore.deviceId()
        val deviceName = identityStore.deviceName()
        val ownPath = DropboxSyncClient.deviceStatePath(deviceId)

        val devicePaths = DropboxSyncClient.listFolderPaths(access, DropboxDevicesFolder)
        val remotes = mutableListOf<DeviceCloudState>()
        var ownPreviousState: DeviceCloudState? = null
        for (path in devicePaths) {
            if (!path.endsWith(".json", ignoreCase = true)) continue
            val parsed = runCatching {
                val bytes = DropboxSyncClient.downloadBytes(access, path, DropboxMaxStateBytes)
                DeviceCloudState.fromJson(JSONObject(String(bytes, Charsets.UTF_8)))
            }.getOrNull() ?: continue
            if (path.equals(ownPath, ignoreCase = true) || parsed.deviceId == deviceId) {
                ownPreviousState = parsed
            } else {
                remotes.add(parsed)
            }
        }
        remotes.sortBy { it.updatedAt }

        val bookPaths = DropboxSyncClient.listFolderPaths(access, DropboxBooksFolder)
        val cloudBookPaths = linkedMapOf<String, String>()
        for (path in bookPaths) {
            val fileName = path.substringAfterLast('/')
            val stem = fileName.substringBeforeLast('.', "")
            if (stem.length == 64 && stem.all { it in '0'..'9' || it in 'a'..'f' }) {
                cloudBookPaths[stem] = path
            }
        }
        val cloudFiles = cloudBookPaths.keys.toMutableSet()

        val audioPaths = DropboxSyncClient.listFolderPaths(access, DropboxAudioFolder, recursive = true)
        val cloudAudioPaths = audioPaths.mapTo(hashSetOf()) { it.lowercase() }

        val prefs = currentConfig.prefs
        var booksDownloaded = 0
        var booksUploaded = 0
        var audioDownloaded = 0
        var audioUploaded = 0
        var placesUpdated = 0
        var sessionsMerged = 0
        var savedMerged = 0
        var settingsApplied = false
        val conflictsByBook = linkedMapOf<String, DropboxPositionConflict>()
        val discoveredBooks = linkedMapOf<String, RemoteCloudBook>()
        val mergedAudioPacks = linkedMapOf<String, LinkedHashMap<String, CloudAudioPack>>()
        val newlyUploadedBookIds = linkedSetOf<String>()

        // Seed known audio packs from our own previous cloud snapshot (only those still on Dropbox)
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
        val tombOutcome = library.applyRemoteTombstones(combinedRemoteTombstones)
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
                if (book.hasCloudFile || bookId in cloudFiles) {
                    val prevAdded = discoveredBooks[bookId]?.offer?.addedAt ?: 0L
                    discoveredBooks[bookId] = RemoteCloudBook(
                        id = book.id,
                        title = book.title,
                        filename = book.filename,
                        format = book.format,
                        bytes = book.bytes,
                        deviceName = remote.deviceName,
                        offer = book.toOffer().copy(addedAt = maxOf(prevAdded, book.addedAt)),
                    )
                }
                for (pack in book.audioPacks) {
                    val expectedPath = DropboxSyncClient.cloudAudioPackPath(bookId, pack.hash).lowercase()
                    if (cloudAudioPaths.isEmpty() || expectedPath in cloudAudioPaths) {
                        mergedAudioPacks.getOrPut(bookId) { linkedMapOf() }[pack.hash] = pack
                    }
                }
            }
        }

        // Also surface orphan cloud book files under /books/<sha256>.<ext> not listed in any remote state.
        for ((bookId, remotePath) in cloudBookPaths) {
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
            )
        }

        // Clean up cloud book binaries & audio folders in Dropbox for globally deleted books.
        val cloudToDelete = cloudBookPaths.entries
            .filter { (bookId, _) ->
                val liveAdded = maxLiveAddedAt[bookId] ?: 0L
                mergedTombstones.synced.isBookDeleted(bookId, liveAdded)
            }
            .map { it.key to it.value }
        for ((bookId, remotePath) in cloudToDelete) {
            runCatching { DropboxSyncClient.deletePath(access, remotePath) }
                .onSuccess {
                    cloudBookPaths.remove(bookId)
                    cloudFiles.remove(bookId)
                }
            val audioFolder = "$DropboxAudioFolder/$bookId"
            val audioPrefix = "${audioFolder.lowercase()}/"
            if (cloudAudioPaths.any { it.startsWith(audioPrefix) }) {
                runCatching { DropboxSyncClient.deletePath(access, audioFolder) }
                    .onSuccess {
                        cloudAudioPaths.removeAll { it.startsWith(audioPrefix) }
                        mergedAudioPacks.remove(bookId)
                    }
            }
        }

        // 1. Auto-download missing cloud books BEFORE merging reading state & audio so they arrive in one pass.
        var localBooks = withContext(Dispatchers.Main) { library.books.associateBy { it.id } }
        if (prefs.bookFiles) {
            for ((bookId, entry) in discoveredBooks) {
                if (bookId in localBooks) continue
                if (mergedTombstones.isAutoDownloadSuppressed(bookId, entry.offer.addedAt)) continue
                val remotePath = cloudBookPaths[bookId] ?: DropboxSyncClient.cloudBookPath(bookId, entry.format)
                val tmpFile = File(appContext.cacheDir, "dropbox_sync_${bookId}_${System.nanoTime()}.tmp")
                try {
                    val maxBytes = entry.format.maxMiB.toLong() * 1024 * 1024
                    val size = DropboxSyncClient.downloadToFile(access, remotePath, tmpFile, maxBytes)
                    val digest = sha256File(tmpFile)
                    if (digest != bookId) {
                        throw IOException("Downloaded book failed SHA-256 verification.")
                    }
                    val offer = entry.offer.copy(bytes = size)
                    tmpFile.inputStream().use { ins ->
                        library.receive(offer, IncomingBook(ins, size), entry.offer.options)
                    }
                    booksDownloaded++
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (expired: DropboxAuthExpiredException) {
                    throw expired
                } catch (_: Exception) {
                    // Best-effort per-book download so one missing/corrupt cloud file never aborts sync.
                } finally {
                    tmpFile.delete()
                }
            }
            if (booksDownloaded > 0) {
                localBooks = withContext(Dispatchers.Main) { library.books.associateBy { it.id } }
            }
        }

        // 2. Merge places, shelf metadata, saved items, sessions, and settings from all remote devices.
        for (remote in remotes) {
            for ((bookId, book) in remote.books) {
                if (bookId !in localBooks) continue
                if (mergedTombstones.synced.isBookDeleted(bookId, book.addedAt)) continue

                val resetTs = mergedTombstones.synced.bookResets[bookId] ?: 0L
                if (prefs.places && book.place != null && (resetTs == 0L || book.place.updatedAt > resetTs)) {
                    val localPlace = withContext(Dispatchers.Main) { library.places[bookId]?.portable }
                    when (comparePlaces(localPlace, book.place)) {
                        LanPlaceChange.Apply -> {
                            val expected = withContext(Dispatchers.Main) { library.places[bookId] }
                            if (runCatching { library.receivePlace(book.toOffer(), expected) }.getOrDefault(false)) {
                                placesUpdated++
                                conflictsByBook.remove(bookId)
                            }
                        }
                        LanPlaceChange.Same -> {
                            withContext(Dispatchers.Main) {
                                library.acknowledgeRevision(bookId, book.place.revision)
                            }
                            conflictsByBook.remove(bookId)
                        }
                        LanPlaceChange.Conflict -> {
                            if (localPlace != null) {
                                conflictsByBook[bookId] = DropboxPositionConflict(
                                    deviceName = remote.deviceName,
                                    bookId = bookId,
                                    bookTitle = localBooks.getValue(bookId).title,
                                    phoneChapter = localPlace.position.spine.toInt() + 1,
                                    cloudChapter = book.place.position.spine.toInt() + 1,
                                    cloudExcerpt = book.place.passage?.excerpt.orEmpty(),
                                    cloudOffer = book.toOffer(),
                                )
                            } else {
                                val expected = withContext(Dispatchers.Main) { library.places[bookId] }
                                if (runCatching { library.receivePlace(book.toOffer(), expected) }.getOrDefault(false)) {
                                    placesUpdated++
                                }
                            }
                        }
                        LanPlaceChange.Older -> Unit
                    }
                }

                if (prefs.shelf && book.options != null) {
                    runCatching { library.applyOptions(bookId, book.options) }
                }

                if (prefs.shelf && book.shelf != null) {
                    runCatching { library.applyShelf(bookId, book.shelf) }
                }

                if (prefs.savedItems && book.savedItems.isNotEmpty()) {
                    if (runCatching { library.mergeSavedItems(bookId, book.savedItems) }.getOrDefault(false)) {
                        savedMerged++
                    }
                }
            }

            if (prefs.sessions && remote.sessions.isNotEmpty()) {
                sessionsMerged += runCatching { library.mergeSyncSessions(remote.sessions) }.getOrDefault(0)
            }

            val desired = prefs.settingsChoice()
            val ts = remote.settings.updatedAt
            val fallbackTs = remote.updatedAt * 1000L
            val choice = LanSettingsChoice(
                direction = desired.direction && remote.settings.direction != null &&
                    library.shouldApplyScalarSetting("direction", ts["direction"] ?: 0L, fallbackTs),
                typography = desired.typography && remote.settings.typography != null &&
                    library.shouldApplyScalarSetting("typography", ts["typography"] ?: 0L, fallbackTs),
                theme = desired.theme && remote.settings.theme != null &&
                    library.shouldApplyScalarSetting("theme", ts["theme"] ?: 0L, fallbackTs),
                dictOrder = desired.dictOrder && remote.settings.dictionaries != null &&
                    library.shouldApplyScalarSetting("dict_order", ts["dict_order"] ?: 0L, fallbackTs),
                dictEnabled = desired.dictEnabled && remote.settings.dictionaries != null &&
                    library.shouldApplyScalarSetting("dict_enabled", ts["dict_enabled"] ?: 0L, fallbackTs),
                vocabulary = desired.vocabulary && remote.settings.vocabulary != null,
                tracker = desired.tracker && remote.settings.tracker != null &&
                    library.shouldApplyScalarSetting("tracker", ts["tracker"] ?: 0L, fallbackTs),
                customColumns = desired.customColumns && remote.settings.customColumns != null,
                skipHapax = desired.skipHapax && remote.settings.skipHapax != null &&
                    library.shouldApplyScalarSetting("skip_hapax", ts["skip_hapax"] ?: 0L, fallbackTs),
                lastingtales = desired.lastingtales && remote.settings.lastingtales != null,
            )
            if (choice.any) {
                val applied = runCatching { library.applyPortableSettings(remote.settings, choice, fallbackTs) }
                    .getOrDefault(LanSettingsChoice())
                if (applied.any) settingsApplied = true
            }
        }

        // 3. Auto-download missing audio packs for local books.
        if (prefs.audio) {
            for ((bookId, packMap) in mergedAudioPacks) {
                if (bookId !in localBooks) continue
                val localAudio = library.collectBookAudioFiles(bookId)
                for (pack in packMap.values) {
                    if (pack.files.isNotEmpty() && pack.files.all { it in localAudio }) continue
                    val packPath = DropboxSyncClient.cloudAudioPackPath(bookId, pack.hash)
                    if (cloudAudioPaths.isNotEmpty() && packPath.lowercase() !in cloudAudioPaths) continue
                    val tmpZip = File(appContext.cacheDir, "dropbox_audio_${bookId}_${pack.hash}_${System.nanoTime()}.zip")
                    try {
                        DropboxSyncClient.downloadToFile(access, packPath, tmpZip, DropboxMaxAudioPackBytes)
                        audioDownloaded += library.extractAudioPackZip(bookId, pack.hash, tmpZip)
                    } catch (cancelled: CancellationException) {
                        throw cancelled
                    } catch (expired: DropboxAuthExpiredException) {
                        throw expired
                    } catch (_: Exception) {
                        // Best-effort per-pack download.
                    } finally {
                        tmpZip.delete()
                    }
                }
            }
        }

        // 4. Auto-upload missing local books and incremental audio packs.
        val (freshBooks, freshPlaces) = withContext(Dispatchers.Main) {
            library.books to library.places
        }
        val cappedBooks = freshBooks.take(MaxLanBooks)
        if (prefs.bookFiles) {
            for (book in cappedBooks) {
                if (book.id in cloudFiles) continue
                try {
                    val fileSize = book.document.length()
                    val maxBytes = book.format.maxMiB.toLong() * 1024 * 1024
                    if (fileSize !in 1L..maxBytes) continue
                    if (sha256File(book.document) != book.id) continue
                    DropboxSyncClient.uploadFile(
                        access,
                        DropboxSyncClient.cloudBookPath(book.id, book.format),
                        book.document,
                    )
                    cloudFiles.add(book.id)
                    newlyUploadedBookIds.add(book.id)
                    booksUploaded++
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (expired: DropboxAuthExpiredException) {
                    throw expired
                } catch (_: Exception) {
                    // Best-effort per-book upload.
                }
            }
        }
        if (prefs.audio) {
            val nowMs = System.currentTimeMillis()
            val openBookId = activeReaderBookId
            for (book in cappedBooks) {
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
                            if (packPath.lowercase() !in cloudAudioPaths) {
                                DropboxSyncClient.uploadFile(access, packPath, zipFile)
                                cloudAudioPaths.add(packPath.lowercase())
                            }
                            compacted[pack.hash] = pack
                        } catch (cancelled: CancellationException) {
                            throw cancelled
                        } catch (expired: DropboxAuthExpiredException) {
                            throw expired
                        } catch (_: Exception) {
                            allOk = false
                        } finally {
                            zipFile.delete()
                        }
                    }
                    if (allOk && compacted.isNotEmpty()) {
                        existingPacks.clear()
                        existingPacks.putAll(compacted)
                        audioUploaded += missing.size
                    }
                } else {
                    for ((pack, zipFile) in packs) {
                        try {
                            if (existingPacks.size >= DropboxMaxAudioPacksPerBook) continue
                            val packPath = DropboxSyncClient.cloudAudioPackPath(book.id, pack.hash)
                            if (packPath.lowercase() !in cloudAudioPaths) {
                                DropboxSyncClient.uploadFile(access, packPath, zipFile)
                                cloudAudioPaths.add(packPath.lowercase())
                                audioUploaded += pack.files.size
                            }
                            existingPacks[pack.hash] = pack
                        } catch (cancelled: CancellationException) {
                            throw cancelled
                        } catch (expired: DropboxAuthExpiredException) {
                            throw expired
                        } catch (_: Exception) {
                            // Best-effort per-pack upload.
                        } finally {
                            zipFile.delete()
                        }
                    }
                }
            }
        }

        // 5. Export refreshed local state (after applying non-conflicting remote updates) and upload our own device file.
        val latestTombstones = library.tombstonesStore.load()
        val exportedBooks = linkedMapOf<String, CloudBookState>()
        val exportedPlaceRevisions = linkedMapOf<String, String>()
        for (book in cappedBooks) {
            val size = runCatching { Files.size(book.document.toPath()) }.getOrNull()
            val place = freshPlaces[book.id]?.portable?.takeIf { prefs.places }?.let { saved ->
                exportedPlaceRevisions[book.id] = saved.revision
                runCatching {
                    book.open().use { reader ->
                        val excerpt = reader.sourceExcerpt(saved.position)
                        if (excerpt != null) {
                            saved.copy(
                                passage = LanPassage(
                                    reader.info().textEncoding,
                                    book.chapterTitle(saved.position.spine.toInt()).take(250),
                                    excerpt,
                                ),
                            )
                        } else saved
                    }
                }.getOrDefault(saved)
            }
            val shelf = if (prefs.shelf) {
                LanShelfMeta(
                    title = book.title.take(250),
                    series = book.series.take(250),
                    seriesIndexTenths = book.seriesIndexTenths,
                    read = book.read,
                    script = library.scriptMark(book.id),
                )
            } else null
            val savedItems = if (prefs.savedItems) library.exportSavedItems(book) else emptyList()
            val audioPacks = if (prefs.audio) {
                mergedAudioPacks[book.id]?.values?.toList().orEmpty().take(DropboxMaxAudioPacksPerBook)
            } else emptyList()
            val filename = book.filename.filterNot { it.isISOControl() || it in "/\\:" }.take(60).ifBlank { "Book" }
            exportedBooks[book.id] = CloudBookState(
                id = book.id,
                title = book.title.take(250),
                filename = filename,
                format = book.format,
                bytes = size,
                hasCloudFile = book.id in cloudFiles,
                place = place,
                options = book.options,
                shelf = shelf,
                savedItems = savedItems,
                audioPacks = audioPacks,
                addedAt = latestTombstones.addedAt(book.id),
            )
        }
        val exportedSettings = library.exportPortableSettings(prefs.settingsChoice(), appDark)
        val exportedSessions = if (prefs.sessions) library.exportSyncSessions() else emptyList()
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
        DropboxSyncClient.uploadBytes(
            access,
            ownPath,
            localState.json().toString().toByteArray(Charsets.UTF_8),
        )
        if (exportedPlaceRevisions.isNotEmpty()) {
            withContext(Dispatchers.Main) {
                for ((bookId, rev) in exportedPlaceRevisions) {
                    library.acknowledgeRevision(bookId, rev)
                }
            }
        }

        val parts = buildList {
            if (booksDownloaded > 0) add("$booksDownloaded book(s) downloaded")
            if (booksUploaded > 0) add("$booksUploaded book(s) uploaded")
            if (booksDeleted > 0) add("-$booksDeleted deleted")
            if (audioDownloaded > 0) add("$audioDownloaded audio file(s) downloaded")
            if (audioUploaded > 0) add("$audioUploaded audio file(s) uploaded")
            if (placesUpdated > 0) add("$placesUpdated position(s)")
            if (sessionsMerged > 0) add("$sessionsMerged session(s)")
            if (savedMerged > 0) add("$savedMerged book(s) notes")
            if (settingsApplied) add("settings")
        }
        val summary = when {
            parts.isNotEmpty() -> "Synced ${parts.joinToString(" · ")}"
            remotes.isEmpty() -> "Uploaded snapshot (no other devices yet)"
            else -> "Up to date (${remotes.size} other device(s))"
        }
        return SyncOutcome(
            summary = summary,
            conflicts = conflictsByBook.values.toList(),
            remoteBooks = discoveredBooks.values.toList(),
            cloudFiles = cloudFiles,
            uploadedBookIds = newlyUploadedBookIds,
        )
    }

    private data class SyncOutcome(
        val summary: String,
        val conflicts: List<DropboxPositionConflict>,
        val remoteBooks: List<RemoteCloudBook>,
        val cloudFiles: Set<String>,
        val uploadedBookIds: Set<String>,
    )

    companion object {
        private const val AutoAudioBatchMinFiles = 20
        private const val AutoAudioQuietMs = 5 * 60 * 1000L
        private const val AudioPackCompactThreshold = 48
    }
}
