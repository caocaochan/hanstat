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
    var warningMessage by mutableStateOf<String?>(null)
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
            warningMessage = null
            errorMessage = null
            statusMessage = "Signed out of Dropbox. Local books stay untouched."
        }
    }

    fun resolveConflict(bookId: String, useCloud: Boolean, deviceName: String? = null) {
        val conflict = pendingConflicts.firstOrNull {
            it.bookId == bookId && (deviceName == null || it.deviceName == deviceName)
        } ?: return
        pendingConflicts = pendingConflicts.filterNot {
            it.bookId == bookId && (deviceName == null || it.deviceName == deviceName)
        }
        scope.launch {
            if (useCloud) {
                val expected = library.currentPlace(bookId)
                val ok = withContext(Dispatchers.IO) {
                    runCatching { library.receivePlace(conflict.cloudOffer, expected) }.getOrDefault(false)
                }
                if (ok) {
                    statusMessage = "Applied cloud position for ${conflict.bookTitle}."
                    syncNow(manual = false, appDark = lastAppDark)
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
                warningMessage = outcome.warnings.takeIf { it.isNotEmpty() }?.joinToString("\n")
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
        val ownExtraPath = DropboxSyncClient.deviceExtraStatePath(deviceId)

        val devicePaths = DropboxSyncClient.listFolderPaths(access, DropboxDevicesFolder)
        val extraPathsByLower = devicePaths
            .filter { it.endsWith("_extra.json", ignoreCase = true) }
            .associateBy { it.lowercase() }
        val ownHadExtra = ownExtraPath.lowercase() in extraPathsByLower
        val remotes = mutableListOf<DeviceCloudState>()
        val warnings = mutableListOf<String>()
        var ownPreviousState: DeviceCloudState? = null
        for (path in devicePaths) {
            if (!path.endsWith(".json", ignoreCase = true) || path.endsWith("_extra.json", ignoreCase = true)) continue
            var parsed = try {
                val bytes = DropboxSyncClient.downloadBytes(access, path, DropboxMaxStateBytes)
                DeviceCloudState.fromJson(JSONObject(String(bytes, Charsets.UTF_8)))
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (expired: DropboxAuthExpiredException) {
                throw expired
            } catch (e: Exception) {
                val label = path.substringAfterLast('/')
                warnings.add("Skipped $label: ${e.message ?: "invalid sync snapshot"}")
                continue
            }
            val extraDisp = extraPathsByLower[DropboxSyncClient.deviceExtraStatePath(parsed.deviceId).lowercase()]
            if (extraDisp != null) {
                runCatching {
                    val extraBytes = DropboxSyncClient.downloadBytes(access, extraDisp, DropboxMaxStateBytes)
                    val extraObj = JSONObject(String(extraBytes, Charsets.UTF_8))
                    val curSet = parsed.settings
                    val extraSw = if (curSet.savedWordsJson == null) extraObj.optJSONObject("saved_words") else null
                    val extraVocab = if (curSet.vocabulary == null) {
                        extraObj.optJSONObject("vocabulary")?.let { v ->
                            JSONObject().put("vocabulary", v).readPortableSettings().vocabulary
                        }
                    } else null
                    if (extraSw != null || extraVocab != null) {
                        parsed = parsed.copy(
                            settings = curSet.copy(
                                savedWordsJson = curSet.savedWordsJson ?: extraSw,
                                vocabulary = curSet.vocabulary ?: extraVocab,
                            ),
                        )
                    }
                }
            }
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

        val prefs = currentConfig.prefs
        if (prefs.progressMask() != 0) library.history.syncCloud(access, prefs.progressMask())
        val audioPaths = if (prefs.audio) {
            DropboxSyncClient.listFolderPaths(access, DropboxAudioFolder, recursive = true)
        } else {
            emptyList()
        }
        val cloudAudioPaths = audioPaths.mapTo(hashSetOf()) { it.lowercase() }
        var booksDownloaded = 0
        var booksUploaded = 0
        var audioDownloaded = 0
        var audioUploaded = 0
        var placesUpdated = 0
        var sessionsMerged = 0
        var savedMerged = 0
        var settingsApplied = false
        val conflictsByBook = linkedMapOf<Pair<String, String>, DropboxPositionConflict>()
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
        val pendingDeletes = withContext(Dispatchers.Main) { library.pendingDeleteBookIds() }
        if (prefs.bookFiles) {
            for ((bookId, entry) in discoveredBooks) {
                if (bookId in localBooks || bookId in pendingDeletes) continue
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
                    val localPlace = withContext(Dispatchers.Main) { library.currentPlace(bookId)?.portable }
                    when (comparePlaces(localPlace, book.place)) {
                        LanPlaceChange.Apply -> {
                            val expected = withContext(Dispatchers.Main) { library.currentPlace(bookId) }
                            if (runCatching { library.receivePlace(book.toOffer(), expected) }.getOrDefault(false)) {
                                placesUpdated++
                                conflictsByBook.remove(bookId to remote.deviceId)
                            }
                        }
                        LanPlaceChange.Same -> {
                            withContext(Dispatchers.Main) {
                                library.acknowledgeRevision(bookId, book.place.revision)
                            }
                            conflictsByBook.remove(bookId to remote.deviceId)
                        }
                        LanPlaceChange.Conflict -> {
                            if (localPlace != null) {
                                conflictsByBook[bookId to remote.deviceId] = DropboxPositionConflict(
                                    deviceName = remote.deviceName,
                                    bookId = bookId,
                                    bookTitle = localBooks.getValue(bookId).title,
                                    phoneChapter = localPlace.position.spine.toInt() + 1,
                                    cloudChapter = book.place.position.spine.toInt() + 1,
                                    cloudExcerpt = book.place.passage?.excerpt.orEmpty(),
                                    cloudOffer = book.toOffer(),
                                )
                            } else {
                                val expected = withContext(Dispatchers.Main) { library.currentPlace(bookId) }
                                if (runCatching { library.receivePlace(book.toOffer(), expected) }.getOrDefault(false)) {
                                    placesUpdated++
                                }
                            }
                        }
                        LanPlaceChange.Older -> Unit
                    }
                }

                if (prefs.shelf && book.options != null) {
                    runCatching { library.applyOptions(bookId, book.options, book.optionsUpdatedAt) }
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
                catalogues = desired.catalogues && remote.settings.cataloguesJson != null,
                ankiSettings = desired.ankiSettings && remote.settings.ankiConfigJson != null,
                popupSettings = desired.popupSettings && remote.settings.popupSettingsJson != null,
                readerPrefs = desired.readerPrefs && remote.settings.readerPrefsJson != null,
                readingSpeeds = desired.readingSpeeds && remote.settings.readingSpeedsJson != null,
                savedWords = desired.savedWords && remote.settings.savedWordsJson != null,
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
                val applied = runCatching {
                    library.applyPortableSettings(
                        remote.settings,
                        choice,
                        syncLayoutAcrossFormFactors = prefs.syncLayoutAcrossFormFactors,
                    )
                }.getOrDefault(LanSettingsChoice())
                if (applied.any) settingsApplied = true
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
            for ((bookId, packMap) in mergedAudioPacks) {
                if (bookId !in localBooks) continue
                val localAudio = library.collectBookAudioFiles(bookId)
                val remoteMtimeMs = bookRemoteUpdatedMs[bookId] ?: 0L
                for (pack in packMap.values) {
                    val needPack = pack.files.isEmpty() || pack.files.any { rel ->
                        rel !in localAudio && !mergedTombstones.synced.isAudioDeleted(bookId, rel, remoteMtimeMs)
                    }
                    if (!needPack) continue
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
        val (freshBooks, freshPlaces, freshPendingDeletes) = withContext(Dispatchers.Main) {
            val bList = library.books
            val pMap = bList.mapNotNull { b -> library.currentPlace(b.id)?.let { b.id to it } }.toMap()
            Triple(bList, pMap, library.pendingDeleteBookIds())
        }
        val cappedBooks = freshBooks.filterNot { it.id in freshPendingDeletes }.take(MaxLanBooks)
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
                            runCatching { DropboxSyncClient.deletePath(access, oldPath) }
                                .onSuccess { cloudAudioPaths.remove(oldPath.lowercase()) }
                        }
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

        // 4b. Opt-IN Dropbox binary asset sync (Decision D4: fonts, VN backgrounds, goal sound).
        val latestTombstones = library.tombstonesStore.load()
        var assetsSynced = 0
        if (prefs.customFonts) {
            assetsSynced += syncDropboxAssetFolder(
                access = access,
                kind = "font",
                remoteFolder = DropboxAssetsFontsFolder,
                localDir = File(appContext.filesDir, "fonts"),
                allowedExts = setOf("ttf", "otf", "woff2", "ttc"),
                maxFileBytes = DropboxMaxFontBytes,
                tombstones = latestTombstones.synced,
            )
        }
        if (prefs.vnBackgrounds) {
            assetsSynced += syncDropboxAssetFolder(
                access = access,
                kind = "vn_bg",
                remoteFolder = DropboxAssetsVnBgFolder,
                localDir = File(appContext.filesDir, "vn-backgrounds"),
                allowedExts = setOf("jpg", "jpeg", "png", "webp"),
                maxFileBytes = DropboxMaxVnBgBytes,
                tombstones = latestTombstones.synced,
            )
        }
        if (prefs.mascotSound) {
            assetsSynced += syncDropboxGoalSound(access)
        }
        if (prefs.dictBundles) {
            val (dlDicts, ulDicts) = syncDropboxDictBundles(access, latestTombstones.synced)
            if (dlDicts > 0) {
                runCatching { library.reloadDictionariesFromDisk() }
            }
            assetsSynced += dlDicts + ulDicts
        }

        // 5. Export refreshed local state (after applying non-conflicting remote updates) and upload our own device file.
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
                val serTs = library.getBookMetaTs("series", book.id)
                LanShelfMeta(
                    title = book.title.take(250),
                    series = book.series.take(250),
                    seriesIndexTenths = book.seriesIndexTenths,
                    read = book.read,
                    script = library.scriptMark(book.id),
                    titleAt = library.getBookMetaTs("title", book.id),
                    seriesAt = serTs,
                    seriesCleared = book.series.isBlank() && serTs > 0L,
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
                optionsUpdatedAt = library.getBookMetaTs("options", book.id),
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
        // Sanitize & validate before uploading so caps/invariants never corrupt our cloud snapshot.
        var stateToUpload = localState
        var uploadPayload = DropboxSyncClient.sanitizeAndValidateDeviceState(stateToUpload.json().toString())
        var uploadBytes = uploadPayload.toByteArray(Charsets.UTF_8)
        val extraObj = JSONObject()
        if (uploadBytes.size > DropboxStateSidecarThresholdBytes) {
            stateToUpload.settings.savedWordsJson?.let { sw ->
                extraObj.put("saved_words", sw)
                stateToUpload = stateToUpload.copy(settings = stateToUpload.settings.copy(savedWordsJson = null))
                uploadPayload = DropboxSyncClient.sanitizeAndValidateDeviceState(stateToUpload.json().toString())
                uploadBytes = uploadPayload.toByteArray(Charsets.UTF_8)
            }
            val vocabForSidecar = stateToUpload.settings.vocabulary
            if (uploadBytes.size > DropboxStateSidecarThresholdBytes && vocabForSidecar != null) {
                extraObj.put("vocabulary", vocabForSidecar.json())
                stateToUpload = stateToUpload.copy(settings = stateToUpload.settings.copy(vocabulary = null))
                uploadPayload = DropboxSyncClient.sanitizeAndValidateDeviceState(stateToUpload.json().toString())
                uploadBytes = uploadPayload.toByteArray(Charsets.UTF_8)
            }
        }
        if (extraObj.length() > 0) {
            extraObj.put("version", DropboxStateVersion)
            extraObj.put("device_id", deviceId)
            extraObj.put("updated_at", stateToUpload.updatedAt)
            val extraBytes = extraObj.toString().toByteArray(Charsets.UTF_8)
            if (extraBytes.size.toLong() <= DropboxMaxStateBytes) {
                DropboxSyncClient.uploadBytes(access, ownExtraPath, extraBytes)
            }
        } else if (ownHadExtra) {
            runCatching { DropboxSyncClient.deletePath(access, ownExtraPath) }
        }
        DropboxSyncClient.uploadBytes(
            access,
            ownPath,
            uploadBytes,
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
            if (assetsSynced > 0) add("$assetsSynced asset(s)")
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
            warnings = warnings,
        )
    }

    private fun isSafeAssetFilename(name: String): Boolean =
        name.isNotEmpty() && name.length <= 180 && !name.startsWith('.') &&
            '/' !in name && '\\' !in name && ".." !in name && name.none { it.isISOControl() }

    private fun syncDropboxAssetFolder(
        access: String,
        kind: String,
        remoteFolder: String,
        localDir: File,
        allowedExts: Set<String>,
        maxFileBytes: Long,
        maxFiles: Int = 64,
        tombstones: LanSyncTombstones = LanSyncTombstones(),
    ): Int {
        var count = 0
        localDir.mkdirs()
        val remoteEntries = runCatching {
            DropboxSyncClient.listFolderEntriesWithSize(access, remoteFolder, recursive = false)
        }.getOrDefault(emptyList())
        val remoteByLower = linkedMapOf<String, Pair<String, Long>>()
        for ((pDisp, sz) in remoteEntries) {
            val fname = pDisp.substringAfterLast('/')
            if (tombstones.isAssetDeleted(kind, fname)) {
                runCatching { DropboxSyncClient.deletePath(access, pDisp) }
                continue
            }
            val ext = fname.substringAfterLast('.', "").lowercase()
            if (isSafeAssetFilename(fname) && ext in allowedExts && sz in 1L..maxFileBytes) {
                remoteByLower[fname.lowercase()] = pDisp to sz
            }
        }
        val localByLower = linkedMapOf<String, Pair<File, Long>>()
        localDir.listFiles()?.forEach { f ->
            if (!f.isFile) return@forEach
            val fname = f.name
            if (tombstones.isAssetDeleted(kind, fname)) return@forEach
            val ext = fname.substringAfterLast('.', "").lowercase()
            val sz = f.length()
            if (isSafeAssetFilename(fname) && ext in allowedExts && sz in 1L..maxFileBytes) {
                localByLower[fname.lowercase()] = f to sz
            }
        }
        for ((key, pair) in remoteByLower.entries.take(maxFiles)) {
            val (remotePath, remoteSz) = pair
            if (localByLower[key]?.second == remoteSz) continue
            val fname = remotePath.substringAfterLast('/')
            val dest = File(localDir, fname)
            val tmp = File(localDir, ".tmp-$fname")
            val ok = runCatching {
                DropboxSyncClient.downloadToFile(access, remotePath, tmp, maxFileBytes)
                tmp.renameTo(dest)
            }.getOrDefault(false)
            if (ok) count++ else tmp.delete()
        }
        for ((key, pair) in localByLower.entries.take(maxFiles)) {
            val (localFile, localSz) = pair
            if (remoteByLower[key]?.second == localSz) continue
            val remotePath = "$remoteFolder/${localFile.name}"
            if (runCatching { DropboxSyncClient.uploadFile(access, remotePath, localFile) }.isSuccess) {
                count++
            }
        }
        return count
    }

    private fun syncDropboxGoalSound(access: String): Int {
        val clipStore = GoalClipStore(appContext)
        val localFile = clipStore.file
        val remotePath = "$DropboxAssetsGoalSoundFolder/goal-sound.opus"
        val remoteEntries = runCatching {
            DropboxSyncClient.listFolderEntriesWithSize(access, DropboxAssetsGoalSoundFolder, recursive = false)
        }.getOrDefault(emptyList())
        val remote = remoteEntries.firstOrNull { it.first.endsWith("/goal-sound.opus", ignoreCase = true) }
        val localSz = if (localFile.isFile) localFile.length() else null
        return when {
            localSz != null && remote == null && localSz in 1L..DropboxMaxGoalSoundBytes -> {
                if (runCatching { DropboxSyncClient.uploadFile(access, remotePath, localFile) }.isSuccess) 1 else 0
            }
            localSz == null && remote != null && remote.second in 1L..DropboxMaxGoalSoundBytes -> {
                val tmp = File(localFile.parentFile, ".tmp-goal-sound.opus")
                val ok = runCatching {
                    DropboxSyncClient.downloadToFile(access, remote.first, tmp, DropboxMaxGoalSoundBytes)
                    if (localFile.exists()) localFile.delete()
                    tmp.renameTo(localFile)
                }.getOrDefault(false)
                if (ok) 1 else { tmp.delete(); 0 }
            }
            localSz != null && remote != null && localSz != remote.second -> {
                // Replace when local and remote sizes differ: prefer newer remote if mascot_sound
                // was updated remotely, otherwise upload local replacement.
                val tmp = File(localFile.parentFile, ".tmp-goal-sound.opus")
                if (remote.second in 1L..DropboxMaxGoalSoundBytes && localFile.lastModified() == 0L) {
                    val ok = runCatching {
                        DropboxSyncClient.downloadToFile(access, remote.first, tmp, DropboxMaxGoalSoundBytes)
                        if (localFile.exists()) localFile.delete()
                        tmp.renameTo(localFile)
                    }.getOrDefault(false)
                    if (ok) 1 else { tmp.delete(); 0 }
                } else if (localSz in 1L..DropboxMaxGoalSoundBytes) {
                    if (runCatching { DropboxSyncClient.uploadFile(access, remotePath, localFile) }.isSuccess) 1 else 0
                } else {
                    0
                }
            }
            else -> 0
        }
    }

    private fun migrateLegacyDropboxDictFolder(access: String) {
        val prefs = appContext.getSharedPreferences("dropbox_sync_migrations", android.content.Context.MODE_PRIVATE)
        if (prefs.getBoolean("migrated_dicts_folder_v1", false)) return
        val legacyEntries = runCatching {
            DropboxSyncClient.listFolderEntriesWithSize(access, DropboxLegacyAndroidDictsFolder, recursive = false)
        }.getOrDefault(emptyList())
        if (legacyEntries.isEmpty()) {
            prefs.edit().putBoolean("migrated_dicts_folder_v1", true).apply()
            return
        }
        var allHandled = true
        for ((fromPath, _) in legacyEntries) {
            val fname = fromPath.substringAfterLast('/')
            if (!DictBundleSyncHelper.isSafeFileName(fname)) continue
            val toPath = "$DropboxAssetsDictsFolder/$fname"
            val moved = runCatching { DropboxSyncClient.movePath(access, fromPath, toPath) }.getOrNull()
            if (moved == false) {
                // Destination already exists in `/assets/dicts`; remove the legacy duplicate.
                runCatching { DropboxSyncClient.deletePath(access, fromPath) }
            } else if (moved == null) {
                allHandled = false
            }
        }
        if (allHandled) {
            runCatching { DropboxSyncClient.deletePath(access, DropboxLegacyAndroidDictsFolder) }
            prefs.edit().putBoolean("migrated_dicts_folder_v1", true).apply()
        }
    }

    private fun syncDropboxDictBundles(
        access: String,
        tombstones: LanSyncTombstones = LanSyncTombstones(),
    ): Pair<Int, Int> {
        migrateLegacyDropboxDictFolder(access)
        var downloaded = 0
        var uploaded = 0
        val dictRoot = File(appContext.filesDir, "dictionaries")
        val localBundles = DictBundleSyncHelper.collectLocalBundles(dictRoot)
            .filterKeys { !tombstones.isAssetDeleted("dict", it) }
        val remoteEntries = runCatching {
            DropboxSyncClient.listFolderEntriesWithSize(access, DropboxAssetsDictsFolder, recursive = false)
        }.getOrDefault(emptyList())
        val remoteBySlug = linkedMapOf<String, Pair<String, Long>>()
        for ((path, sz) in remoteEntries) {
            val fname = path.substringAfterLast('/')
            if (tombstones.isAssetDeleted("dict", fname)) {
                runCatching { DropboxSyncClient.deletePath(access, path) }
                continue
            }
            if (DictBundleSyncHelper.isSafeFileName(fname) && fname.endsWith(".zip", ignoreCase = true) &&
                sz in 1L..DropboxMaxDictBundleBytes
            ) {
                remoteBySlug[fname.lowercase()] = path to sz
            }
        }
        val stageDir = File(appContext.cacheDir, "dropbox-dict-stage").apply { mkdirs() }
        for ((slug, pair) in remoteBySlug.entries.take(24)) {
            if (slug in localBundles) continue
            val tmpZip = File(stageDir, "dl_$slug")
            val installed = runCatching {
                DropboxSyncClient.downloadToFile(access, pair.first, tmpZip, DropboxMaxDictBundleBytes)
                DictBundleSyncHelper.installBundleZip(dictRoot, tmpZip, DropboxMaxDictBundleBytes)
            }.getOrDefault(false)
            tmpZip.delete()
            if (installed) downloaded++
        }
        for ((slug, dir) in localBundles.entries.take(24)) {
            if (slug in remoteBySlug) continue
            val tmpZip = File(stageDir, "ul_$slug")
            val zipLen = DictBundleSyncHelper.packBundleZip(dir, tmpZip, DropboxMaxDictBundleBytes)
            if (zipLen != null) {
                val remotePath = "$DropboxAssetsDictsFolder/$slug"
                if (runCatching { DropboxSyncClient.uploadFile(access, remotePath, tmpZip) }.isSuccess) {
                    uploaded++
                }
            }
            tmpZip.delete()
        }
        return downloaded to uploaded
    }

    private data class SyncOutcome(
        val summary: String,
        val conflicts: List<DropboxPositionConflict>,
        val remoteBooks: List<RemoteCloudBook>,
        val cloudFiles: Set<String>,
        val uploadedBookIds: Set<String>,
        val warnings: List<String> = emptyList(),
    )

    companion object {
        private const val AutoAudioBatchMinFiles = 20
        private const val AutoAudioQuietMs = 5 * 60 * 1000L
        private const val AudioPackCompactThreshold = 48
    }
}
