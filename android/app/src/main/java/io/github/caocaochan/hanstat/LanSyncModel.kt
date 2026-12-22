package io.github.caocaochan.hanstat

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.EOFException
import java.io.IOException
import java.io.OutputStream
import java.net.SocketTimeoutException
import java.nio.file.Files
import javax.net.ssl.SSLException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal data class LanPositionConflict(
    val desktopId: String,
    val desktopName: String,
    val bookId: String,
    val bookTitle: String,
    val phoneChapter: Int,
    val desktopChapter: Int,
    val desktopExcerpt: String,
    val desktopOffer: LanOffer,
)

internal sealed interface LanState {
    data object Scan : LanState
    data object Connecting : LanState
    data class Review(
        val offers: List<LanOffer>,
        val settings: LanPortableSettings,
        val sessions: List<LanSyncSession>,
        val localSessionsCount: Int,
        val localSavedCounts: Map<String, Int>,
        val localAudioFiles: Map<String, Map<String, Long>> = emptyMap(),
        val host: String = "",
        val grant: LanPairingGrant? = null,
        val tombstones: LanSyncTombstones = LanSyncTombstones(),
        val assets: List<LanAssetOffer> = emptyList(),
    ) : LanState
    data class Transferring(val message: String) : LanState
    data class Finished(
        val phone: LanReceipt,
        val desktop: LanReceipt,
        val pairedPersistently: Boolean = false,
        val desktopName: String? = null,
    ) : LanState
    data class Failed(val message: String) : LanState
}

internal class LanSyncModel(
    private val library: OfflineLibraryModel,
    context: Context,
    private val scope: CoroutineScope,
) {
    private val appContext = context.applicationContext
    internal val peerStore = LanPeerStore(appContext)

    var state by mutableStateOf<LanState>(LanState.Scan)
        private set
    var pairedDesktops by mutableStateOf<List<PairedDesktop>>(emptyList())
        private set
    var discoveredDesktops by mutableStateOf<Map<String, DiscoveredDesktop>>(emptyMap())
        private set
    var pairingDesktops by mutableStateOf<List<PairingDesktop>>(emptyList())
        private set
    var syncingDesktopIds by mutableStateOf<Set<String>>(emptySet())
        private set
    var peerStatus by mutableStateOf<Map<String, String>>(emptyMap())
        private set
    var peerErrors by mutableStateOf<Map<String, String>>(emptyMap())
        private set
    var pendingConflicts by mutableStateOf<List<LanPositionConflict>>(emptyList())
        private set
    var notice by mutableStateOf<String?>(null)
        private set

    private var connection: LanClient? = null
    private var operation: Job? = null
    private var nsd: NsdDiscovery? = null
    private var foregrounded = false
    private var lastAppDark = false
    private var debounceJob: Job? = null
    private var periodicJob: Job? = null
    private val lastAutoAttemptMs = HashMap<String, Long>()

    init {
        scope.launch {
            val loaded = withContext(Dispatchers.IO) { peerStore.list() }
            pairedDesktops = loaded
        }
    }

    /** Foreground-only: start mDNS browsing and periodic auto-sync catch-up. */
    fun onAppForeground(appDark: Boolean) {
        lastAppDark = appDark
        if (foregrounded) return
        foregrounded = true
        if (nsd == null) {
            nsd = NsdDiscovery(
                context = appContext,
                onUpdate = { found ->
                    val previous = discoveredDesktops
                    discoveredDesktops = found
                    for ((id, info) in found) {
                        if (id !in previous) {
                            val peer = pairedDesktops.firstOrNull { it.desktopId == id }
                            if (peer != null && peer.autoSync) {
                                maybeAutoSync(peer, force = true)
                            }
                        }
                    }
                },
                onPairingUpdate = { found ->
                    pairingDesktops = found
                },
            )
        }
        nsd?.start()
        scope.launch {
            val loaded = withContext(Dispatchers.IO) { peerStore.list() }
            pairedDesktops = loaded
            if (loaded.any { it.autoSync }) {
                delay(600L)
                if (foregrounded) triggerAutoSyncAll(force = true)
            }
        }
        periodicJob?.cancel()
        periodicJob = scope.launch {
            while (isActive && foregrounded) {
                delay(60_000L)
                if (foregrounded) triggerAutoSyncAll(force = false)
            }
        }
    }

    /** Stop mDNS, multicast lock, and timers cleanly whenever the app leaves the foreground. */
    fun onAppBackground() {
        foregrounded = false
        debounceJob?.cancel()
        debounceJob = null
        periodicJob?.cancel()
        periodicJob = null
        nsd?.stop()
    }

    /** Debounced foreground auto-sync trigger after local position/session/vocab edits. */
    fun notifyLocalChange() {
        if (!foregrounded || pairedDesktops.none { it.autoSync }) return
        debounceJob?.cancel()
        debounceJob = scope.launch {
            delay(5_000L)
            if (foregrounded) triggerAutoSyncAll(force = true)
        }
    }

    fun dismissNotice() {
        notice = null
    }

    fun pair(
        raw: String,
        manualHost: String? = null,
        selectedDesktop: PairingDesktop? = null,
    ) {
        if (state != LanState.Scan) return
        val trimmed = raw.trim()
        if (trimmed.startsWith("yedu://", ignoreCase = true)) {
            val code = try {
                LanCode.parse(trimmed)
            } catch (failure: Exception) {
                state = LanState.Failed(bookError(failure))
                return
            }
            val session = LanClient(code)
            connection = session
            state = LanState.Connecting
            operation = scope.launch {
                try {
                    val (manifest, localSessionsCount, localSavedCounts, localAudioSizes) = withContext(Dispatchers.IO) {
                        val m = session.connect(
                            deviceId = peerStore.deviceId(),
                            deviceName = peerStore.deviceName(),
                            wantPersistent = true,
                        )
                        val sessionsCount = library.exportSyncSessions().size
                        val booksSnapshot = withContext(Dispatchers.Main) { library.books }
                        val savedCounts = booksSnapshot.associate { book ->
                            book.id to library.exportSavedItems(book).size
                        }
                        val audioSizes = booksSnapshot.associate { book ->
                            book.id to library.collectBookAudioFiles(book.id).mapValues { it.value.length() }
                        }
                        Quad(m, sessionsCount, savedCounts, audioSizes)
                    }
                    state = LanState.Review(
                        offers = manifest.offers,
                        settings = manifest.settings,
                        sessions = manifest.sessions,
                        localSessionsCount = localSessionsCount,
                        localSavedCounts = localSavedCounts,
                        localAudioFiles = localAudioSizes,
                        host = code.host,
                        grant = manifest.persistent,
                        tombstones = manifest.tombstones,
                        assets = manifest.assets,
                    )
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failure: Exception) {
                    fail(session, failure)
                }
            }
            return
        }

        val canonicalCode = when (val parsed = LanPairingWords.parse(trimmed)) {
            is LanPairingWords.ParseResult.Valid -> parsed.canonical
            is LanPairingWords.ParseResult.Invalid -> {
                state = LanState.Failed(parsed.message)
                return
            }
        }

        val endpoint: Pair<String, Int> = run {
            val explicit = manualHost?.trim().orEmpty()
            if (explicit.isNotEmpty()) {
                val parts = explicit.split(':')
                if (parts.size > 2) {
                    state = LanState.Failed("Enter a local IPv4 address like 192.168.1.42.")
                    return
                }
                val ip = parts[0].trim()
                val port = if (parts.size == 2) {
                    parts[1].trim().toIntOrNull()?.takeIf { it in 1..65535 }
                } else {
                    LanDefaultPairingPort
                }
                if (!isPrivateIpv4(ip) || port == null) {
                    state = LanState.Failed("Enter a local IPv4 address like 192.168.1.42.")
                    return
                }
                ip to port
            } else {
                val chosen = selectedDesktop ?: pairingDesktops.firstOrNull()
                if (chosen == null) {
                    state = LanState.Failed(
                        "No desktop found on Wi-Fi yet. Open Sync → Android LAN on desktop, or tap \"Enter IP\" to type its address.",
                    )
                    return
                }
                chosen.host to chosen.port
            }
        }

        val (host, port) = endpoint
        val session = LanClient.forManualCode(host, port)
        connection = session
        state = LanState.Connecting
        operation = scope.launch {
            try {
                val (manifest, localSessionsCount, localSavedCounts, localAudioSizes) = withContext(Dispatchers.IO) {
                    val m = session.connectWithCode(
                        canonicalCode = canonicalCode,
                        deviceId = peerStore.deviceId(),
                        deviceName = peerStore.deviceName(),
                        wantPersistent = true,
                    )
                    val sessionsCount = library.exportSyncSessions().size
                    val booksSnapshot = withContext(Dispatchers.Main) { library.books }
                    val savedCounts = booksSnapshot.associate { book ->
                        book.id to library.exportSavedItems(book).size
                    }
                    val audioSizes = booksSnapshot.associate { book ->
                        book.id to library.collectBookAudioFiles(book.id).mapValues { it.value.length() }
                    }
                    Quad(m, sessionsCount, savedCounts, audioSizes)
                }
                state = LanState.Review(
                    offers = manifest.offers,
                    settings = manifest.settings,
                    sessions = manifest.sessions,
                    localSessionsCount = localSessionsCount,
                    localSavedCounts = localSavedCounts,
                    localAudioFiles = localAudioSizes,
                    host = host,
                    grant = manifest.persistent,
                    tombstones = manifest.tombstones,
                    assets = manifest.assets,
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
        rememberDesktop: Boolean = true,
        savedPrefs: LanPeerSyncPrefs? = null,
    ) {
        val review = state as? LanState.Review ?: return
        val session = connection ?: return
        lastAppDark = appDark
        val offered = review.offers.associateBy { it.id }
        state = LanState.Transferring("Waiting for desktop confirmation…")
        operation = scope.launch {
            try {
                // Apply incoming tombstones BEFORE snapshotting local books/places so deleted books
                // and reset places are not uploaded right back during QR pairing!
                val (local, places, exchangeResult) = withContext(Dispatchers.IO) {
                    library.applyRemoteTombstones(review.tombstones)
                    val (freshLocal, freshPlaces) = withContext(Dispatchers.Main) {
                        val bMap = library.books.associateBy { it.id }
                        val pMap = bMap.keys.mapNotNull { id -> library.currentPlace(id)?.let { id to it } }.toMap()
                        bMap to pMap
                    }
                    val effectivePrefs = savedPrefs ?: LanPeerSyncPrefs()
                    val fullDownloadSettings = downloadSettings.copy(
                        readingPlan = downloadSettings.readingPlan || effectivePrefs.readingPlan,
                        analysisOverrides = downloadSettings.analysisOverrides || effectivePrefs.analysisOverrides,
                        hiddenRecent = downloadSettings.hiddenRecent || effectivePrefs.hiddenRecent,
                        goalHistory = downloadSettings.goalHistory || effectivePrefs.goalHistory,
                        customThemes = downloadSettings.customThemes || effectivePrefs.customThemes,
                        catalogues = downloadSettings.catalogues || effectivePrefs.catalogues,
                        ankiSettings = downloadSettings.ankiSettings || effectivePrefs.ankiSettings,
                        popupSettings = downloadSettings.popupSettings || effectivePrefs.popupSettings,
                        readerPrefs = downloadSettings.readerPrefs || effectivePrefs.readerPrefs,
                        readingSpeeds = downloadSettings.readingSpeeds || effectivePrefs.readingSpeeds,
                        savedWords = downloadSettings.savedWords || effectivePrefs.savedWords,
                        mascotSound = downloadSettings.mascotSound || effectivePrefs.mascotSound,
                        columnLayout = downloadSettings.columnLayout || effectivePrefs.columnLayout,
                        shortcuts = downloadSettings.shortcuts || effectivePrefs.shortcuts,
                        dictManifest = downloadSettings.dictManifest || effectivePrefs.dictBundles,
                        ttsPrefs = downloadSettings.ttsPrefs || effectivePrefs.ttsPrefs,
                        bookStyleRatings = downloadSettings.bookStyleRatings || effectivePrefs.bookStyleRatings,
                        userDictOverrides = downloadSettings.userDictOverrides || effectivePrefs.userDictOverrides,
                        appAppearance = downloadSettings.appAppearance || (effectivePrefs.appAppearance && !BuildConfig.EREADER_BUILD),
                    ).and(review.settings.offered()) // The desktop leaves out what it has no data for and refuses a request for it.
                    val fullUploadSettings = uploadSettings.copy(
                        readingPlan = uploadSettings.readingPlan || effectivePrefs.readingPlan,
                        analysisOverrides = uploadSettings.analysisOverrides || effectivePrefs.analysisOverrides,
                        hiddenRecent = uploadSettings.hiddenRecent || effectivePrefs.hiddenRecent,
                        goalHistory = uploadSettings.goalHistory || effectivePrefs.goalHistory,
                        customThemes = uploadSettings.customThemes || effectivePrefs.customThemes,
                        catalogues = uploadSettings.catalogues || effectivePrefs.catalogues,
                        ankiSettings = uploadSettings.ankiSettings || effectivePrefs.ankiSettings,
                        popupSettings = uploadSettings.popupSettings || effectivePrefs.popupSettings,
                        readerPrefs = uploadSettings.readerPrefs || effectivePrefs.readerPrefs,
                        readingSpeeds = uploadSettings.readingSpeeds || effectivePrefs.readingSpeeds,
                        savedWords = uploadSettings.savedWords || effectivePrefs.savedWords,
                        mascotSound = uploadSettings.mascotSound || effectivePrefs.mascotSound,
                        columnLayout = uploadSettings.columnLayout || effectivePrefs.columnLayout,
                        shortcuts = uploadSettings.shortcuts || effectivePrefs.shortcuts,
                        dictManifest = uploadSettings.dictManifest || effectivePrefs.dictBundles,
                        ttsPrefs = uploadSettings.ttsPrefs || effectivePrefs.ttsPrefs,
                        bookStyleRatings = uploadSettings.bookStyleRatings || effectivePrefs.bookStyleRatings,
                        userDictOverrides = uploadSettings.userDictOverrides || effectivePrefs.userDictOverrides,
                        appAppearance = uploadSettings.appAppearance || (effectivePrefs.appAppearance && !BuildConfig.EREADER_BUILD),
                    )
                    val res = executeExchange(
                        session = session,
                        offered = offered,
                        remoteSettings = review.settings,
                        remoteSessions = review.sessions,
                        local = freshLocal,
                        places = freshPlaces,
                        download = download,
                        upload = upload.filter { it.id in freshLocal },
                        downloadSettings = fullDownloadSettings,
                        uploadSettings = fullUploadSettings,
                        downloadSessions = downloadSessions,
                        uploadSessions = uploadSessions,
                        appDark = appDark,
                        remoteAssets = review.assets,
                        prefs = effectivePrefs,
                        onProgress = { msg -> report(session, msg) },
                    )
                    Triple(freshLocal, freshPlaces, res)
                }
                val (phone, desktop) = exchangeResult
                for (id in desktop.places) {
                    val book = local[id] ?: continue
                    val place = places[id]?.portable
                    library.acknowledge(LanOffer(id, book.title, book.filename, book.format, null, place))
                }
                var savedName: String? = null
                val grant = review.grant
                if (rememberDesktop && grant != null) {
                    val hasMissingFiles = review.offers.any { it.bytes != null && it.id !in local } ||
                        local.keys.any { id -> offered[id]?.bytes == null }
                    val hasAnyAudio = review.offers.any { it.audioFiles.isNotEmpty() } ||
                        review.localAudioFiles.values.any { it.isNotEmpty() }
                    val hasAnySaved = review.offers.any { !it.savedItems.isNullOrEmpty() } ||
                        review.localSavedCounts.values.any { it > 0 }
                    val hasAnySessions = review.sessions.isNotEmpty() || review.localSessionsCount > 0
                    val prefs = savedPrefs ?: LanPeerSyncPrefs(
                        bookFiles = !hasMissingFiles || download.any { it.file } || upload.any { it.file },
                        audio = !hasAnyAudio || download.any { it.audioFiles.isNotEmpty() } || upload.any { it.audioFiles.isNotEmpty() },
                        places = download.any { it.place } || upload.any { it.place } ||
                            (review.offers.none { it.place != null } && places.isEmpty()),
                        shelf = download.any { it.shelf || it.options } || upload.any { it.shelf || it.options } ||
                            (review.offers.isEmpty() && local.isEmpty()),
                        savedItems = !hasAnySaved || download.any { it.savedItems } || upload.any { it.savedItems },
                        sessions = if (hasAnySessions) (downloadSessions || uploadSessions) else true,
                        vocabulary = downloadSettings.vocabulary || uploadSettings.vocabulary || review.settings.vocabulary == null,
                        direction = downloadSettings.direction || review.settings.direction == null,
                        typography = downloadSettings.typography || review.settings.typography == null,
                        theme = !BuildConfig.EREADER_BUILD && (downloadSettings.theme || review.settings.theme == null),
                        dictOrder = downloadSettings.dictOrder || review.settings.dictionaries == null,
                        dictEnabled = downloadSettings.dictEnabled || review.settings.dictionaries == null,
                        tracker = downloadSettings.tracker || review.settings.tracker == null,
                        customColumns = downloadSettings.customColumns || uploadSettings.customColumns || review.settings.customColumns == null,
                        skipHapax = downloadSettings.skipHapax || review.settings.skipHapax == null,
                        lastingtales = downloadSettings.lastingtales || uploadSettings.lastingtales || review.settings.lastingtales == null,
                        studiedLanguages = downloadSettings.studiedLanguages || uploadSettings.studiedLanguages || review.settings.studiedLanguages == null,
                    )
                    val peer = PairedDesktop(
                        desktopId = grant.desktopId,
                        desktopName = grant.desktopName,
                        certPin = grant.certPin,
                        secret = grant.secret,
                        lastHost = review.host,
                        lastPort = grant.persistentPort,
                        lastSyncMs = System.currentTimeMillis(),
                        autoSync = true,
                        prefs = prefs,
                    )
                    val updated = withContext(Dispatchers.IO) { peerStore.upsert(peer) }
                    pairedDesktops = updated
                    peerStatus = peerStatus + (grant.desktopId to summarizeReceipts(phone, desktop))
                    peerErrors = peerErrors - grant.desktopId
                    savedName = grant.desktopName
                }
                closeSession()
                state = LanState.Finished(
                    phone = phone,
                    desktop = desktop,
                    pairedPersistently = savedName != null,
                    desktopName = savedName,
                )
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                fail(session, failure)
            }
        }
    }

    fun syncNow(desktop: PairedDesktop, appDark: Boolean = lastAppDark) {
        lastAppDark = appDark
        syncPaired(desktop, manual = true, appDark = appDark)
    }

    fun setPeerAutoSync(desktopId: String, enabled: Boolean) {
        scope.launch {
            val updated = withContext(Dispatchers.IO) {
                peerStore.update(desktopId) { it.copy(autoSync = enabled) }
            }
            pairedDesktops = updated
        }
    }

    fun updatePeerPrefs(desktopId: String, transform: (LanPeerSyncPrefs) -> LanPeerSyncPrefs) {
        scope.launch {
            val updated = withContext(Dispatchers.IO) {
                peerStore.update(desktopId) { it.copy(prefs = transform(it.prefs)) }
            }
            pairedDesktops = updated
        }
    }

    fun forgetDesktop(desktop: PairedDesktop) {
        val discovered = discoveredDesktops[desktop.desktopId]
        val host = discovered?.host ?: desktop.lastHost
        val port = discovered?.port ?: desktop.lastPort
        scope.launch {
            val updated = withContext(Dispatchers.IO) { peerStore.remove(desktop.desktopId) }
            pairedDesktops = updated
            peerStatus = peerStatus - desktop.desktopId
            peerErrors = peerErrors - desktop.desktopId
            pendingConflicts = pendingConflicts.filterNot { it.desktopId == desktop.desktopId }
            if (host.isNotBlank() && isPrivateIpv4(host)) {
                withContext(Dispatchers.IO) {
                    runCatching {
                        LanClient(host, port, desktop.certPin.hexToByteArray(), pinLabel = "saved pairing").use { client ->
                            client.connectPersistent(
                                peerId = peerStore.deviceId(),
                                desktopId = desktop.desktopId,
                                secret = desktop.secret,
                                action = "forget",
                                autoSync = false,
                                forget = true,
                                connectTimeoutMs = 3_000,
                            )
                        }
                    }
                }
            }
        }
    }

    fun resolveConflict(bookId: String, useDesktop: Boolean) {
        val conflict = pendingConflicts.firstOrNull { it.bookId == bookId } ?: return
        pendingConflicts = pendingConflicts.filterNot { it.bookId == bookId }
        scope.launch {
            if (useDesktop) {
                val expected = library.places[bookId]
                val ok = withContext(Dispatchers.IO) {
                    runCatching { library.receivePlace(conflict.desktopOffer, expected) }.getOrDefault(false)
                }
                if (ok) {
                    notice = "Applied desktop position for ${conflict.bookTitle}."
                }
            } else {
                conflict.desktopOffer.place?.revision?.let { rev ->
                    library.adoptBaseRevision(bookId, rev)
                }
                notice = "Kept phone position for ${conflict.bookTitle}."
                pairedDesktops.firstOrNull { it.desktopId == conflict.desktopId }?.let { peer ->
                    syncPaired(peer, manual = false, appDark = lastAppDark)
                }
            }
        }
    }

    private fun triggerAutoSyncAll(force: Boolean) {
        if (state != LanState.Scan) return
        for (peer in pairedDesktops) {
            if (peer.autoSync) maybeAutoSync(peer, force = force)
        }
    }

    private fun maybeAutoSync(peer: PairedDesktop, force: Boolean) {
        if (state != LanState.Scan) return
        if (peer.desktopId in syncingDesktopIds) return
        val now = System.currentTimeMillis()
        val last = lastAutoAttemptMs[peer.desktopId] ?: 0L
        val minInterval = if (force) 4_000L else 45_000L
        if (now - last < minInterval) return
        val discovered = discoveredDesktops[peer.desktopId]
        val host = discovered?.host ?: peer.lastHost
        if (host.isBlank() || !isPrivateIpv4(host)) return
        lastAutoAttemptMs[peer.desktopId] = now
        syncPaired(peer, manual = false, appDark = lastAppDark)
    }

    private fun syncPaired(desktop: PairedDesktop, manual: Boolean, appDark: Boolean) {
        if (desktop.desktopId in syncingDesktopIds) return
        val discovered = discoveredDesktops[desktop.desktopId]
        val host = discovered?.host ?: desktop.lastHost
        val port = discovered?.port ?: desktop.lastPort
        if (host.isBlank() || !isPrivateIpv4(host)) {
            if (manual) {
                peerErrors = peerErrors + (desktop.desktopId to "Desktop not found on this Wi-Fi network yet.")
            }
            return
        }
        syncingDesktopIds = syncingDesktopIds + desktop.desktopId
        if (manual) {
            peerErrors = peerErrors - desktop.desktopId
            peerStatus = peerStatus + (desktop.desktopId to "Syncing…")
        }
        scope.launch {
            try {
                val result = withContext(Dispatchers.IO) {
                    LanClient(host, port, desktop.certPin.hexToByteArray(), pinLabel = "saved pairing").use { client ->
                        val manifest = client.connectPersistent(
                            peerId = peerStore.deviceId(),
                            desktopId = desktop.desktopId,
                            secret = desktop.secret,
                            action = "sync",
                            autoSync = true,
                            forget = false,
                            connectTimeoutMs = if (manual) 6_000 else 3_500,
                        )
                        if (manifest.revoked) {
                            return@use AutoSyncOutcome.Revoked
                        }
                        val tombOutcome = library.applyRemoteTombstones(manifest.tombstones)
                        val mergedTombstones = tombOutcome.tombstones
                        val (local, places) = withContext(Dispatchers.Main) {
                            val pendingDeletes = library.pendingDeleteBookIds()
                            val bMap = library.books.filterNot { it.id in pendingDeletes }.associateBy { it.id }
                            val pMap = bMap.keys.mapNotNull { id -> library.currentPlace(id)?.let { id to it } }.toMap()
                            bMap to pMap
                        }
                        val offered = manifest.offers.associateBy { it.id }
                        val prefs = desktop.prefs
                        val downloadChoices = mutableListOf<LanChoice>()
                        val uploadChoices = mutableListOf<LanChoice>()
                        val newConflicts = mutableListOf<LanPositionConflict>()

                        val localAudioByBook = local.keys.associateWith { id ->
                            library.collectBookAudioFiles(id)
                        }

                        for (offer in manifest.offers) {
                            val hasBook = offer.id in local
                            if (!hasBook && mergedTombstones.isAutoDownloadSuppressed(offer.id, offer.addedAt)) {
                                continue
                            }
                            if (mergedTombstones.synced.isBookDeleted(offer.id, offer.addedAt)) {
                                continue
                            }
                            val file = prefs.bookFiles && offer.bytes != null && !hasBook
                            val localPlace = places[offer.id]?.portable
                            var takePlace = false
                            val resetTs = mergedTombstones.synced.bookResets[offer.id] ?: 0L
                            if (prefs.places && (file || hasBook) && offer.place != null &&
                                (resetTs == 0L || offer.place.updatedAt > resetTs)
                            ) {
                                when (comparePlaces(localPlace, offer.place)) {
                                    LanPlaceChange.Apply -> takePlace = true
                                    LanPlaceChange.Conflict -> {
                                        if (localPlace != null) {
                                            newConflicts.add(
                                                LanPositionConflict(
                                                    desktopId = desktop.desktopId,
                                                    desktopName = desktop.desktopName,
                                                    bookId = offer.id,
                                                    bookTitle = offer.title,
                                                    phoneChapter = localPlace.position.spine.toInt() + 1,
                                                    desktopChapter = offer.place.position.spine.toInt() + 1,
                                                    desktopExcerpt = offer.place.passage?.excerpt.orEmpty(),
                                                    desktopOffer = offer,
                                                ),
                                            )
                                        } else {
                                            takePlace = true
                                        }
                                    }
                                    LanPlaceChange.Same, LanPlaceChange.Older -> Unit
                                }
                            }
                            val shelf = prefs.shelf && (file || hasBook) && offer.shelf != null
                            val options = prefs.shelf && (file || hasBook) && offer.options != null
                            val savedItems = prefs.savedItems && !offer.savedItems.isNullOrEmpty()
                            val dlAudio = if (prefs.audio && (file || hasBook) && offer.audioFiles.isNotEmpty()) {
                                val existing = localAudioByBook[offer.id].orEmpty()
                                offer.audioFiles
                                    .filter { af -> existing[af.path]?.length() != af.bytes }
                                    .map(LanAudioFileOffer::path)
                            } else emptyList()
                            val choice = LanChoice(
                                id = offer.id,
                                file = file,
                                place = takePlace,
                                options = options,
                                shelf = shelf,
                                savedItems = savedItems,
                                audioFiles = dlAudio,
                            )
                            if (choice.selected) downloadChoices.add(choice)
                        }

                        val downloadById = downloadChoices.associateBy { it.id }
                        val conflictIds = newConflicts.mapTo(hashSetOf()) { it.bookId }
                        for ((id, book) in local) {
                            val remoteOffer = offered[id]
                            val dl = downloadById[id]
                            val file = prefs.bookFiles && remoteOffer == null
                            val localPlace = places[id]?.portable
                            val sendPlace = prefs.places && localPlace != null &&
                                dl?.place != true && id !in conflictIds &&
                                (remoteOffer?.place == null || comparePlaces(localPlace, remoteOffer.place) == LanPlaceChange.Older)
                            val sendShelf = prefs.shelf && dl?.shelf != true
                            val sendOptions = prefs.shelf && dl?.options != true && book.options != ImportOptions()
                            val hasSaved = prefs.savedItems && library.exportSavedItems(book).isNotEmpty()
                            val ulAudio = if (prefs.audio) {
                                val remoteAudio = remoteOffer?.audioFiles?.associate { it.path to it.bytes }.orEmpty()
                                localAudioByBook[id].orEmpty()
                                    .filter { (rel, f) -> remoteAudio[rel] != f.length() }
                                    .keys
                                    .toList()
                            } else emptyList()
                            val choice = LanChoice(
                                id = id,
                                file = file,
                                place = sendPlace,
                                options = sendOptions,
                                shelf = sendShelf,
                                savedItems = hasSaved,
                                audioFiles = ulAudio,
                            )
                            if (choice.selected) uploadChoices.add(choice)
                        }

                        val desired = prefs.settingsChoice()
                        val rts = manifest.settings.updatedAt
                        val localTs = library.loadSyncSettingTimestamps()
                        fun takeRemoteScalar(key: String, allowed: Boolean, present: Boolean): Boolean =
                            allowed && present && library.shouldApplyScalarSetting(key, rts[key] ?: 0L)
                        fun sendLocalScalar(key: String, allowed: Boolean, downloaded: Boolean): Boolean =
                            allowed && !downloaded && (localTs[key] ?: 0L) > (rts[key] ?: 0L)

                        val downloadSettings = LanSettingsChoice(
                            direction = takeRemoteScalar("direction", desired.direction, manifest.settings.direction != null),
                            typography = takeRemoteScalar("typography", desired.typography, manifest.settings.typography != null),
                            theme = takeRemoteScalar("theme", desired.theme, manifest.settings.theme != null),
                            dictOrder = takeRemoteScalar("dict_order", desired.dictOrder, manifest.settings.dictionaries != null),
                            dictEnabled = takeRemoteScalar("dict_enabled", desired.dictEnabled, manifest.settings.dictionaries != null),
                            vocabulary = desired.vocabulary && manifest.settings.vocabulary != null,
                            tracker = takeRemoteScalar("tracker", desired.tracker, manifest.settings.tracker != null),
                            customColumns = desired.customColumns && manifest.settings.customColumns != null,
                            skipHapax = takeRemoteScalar("skip_hapax", desired.skipHapax, manifest.settings.skipHapax != null),
                            lastingtales = desired.lastingtales && manifest.settings.lastingtales != null,
                            studiedLanguages = takeRemoteScalar("studied_languages", desired.studiedLanguages, manifest.settings.studiedLanguages != null),
                            readingPlan = desired.readingPlan && manifest.settings.readingPlanJson != null,
                            analysisOverrides = desired.analysisOverrides && manifest.settings.analysisOverridesJson != null,
                            hiddenRecent = desired.hiddenRecent && manifest.settings.hiddenRecentJson != null,
                            goalHistory = desired.goalHistory && manifest.settings.goalHistoryJson != null,
                            customThemes = desired.customThemes && manifest.settings.customThemesJson != null,
                            catalogues = desired.catalogues && manifest.settings.cataloguesJson != null,
                            ankiSettings = takeRemoteScalar("anki_config", desired.ankiSettings, manifest.settings.ankiConfigJson != null),
                            popupSettings = takeRemoteScalar("popup_settings", desired.popupSettings, manifest.settings.popupSettingsJson != null),
                            readerPrefs = takeRemoteScalar("reader_prefs", desired.readerPrefs, manifest.settings.readerPrefsJson != null),
                            readingSpeeds = takeRemoteScalar("reading_speeds", desired.readingSpeeds, manifest.settings.readingSpeedsJson != null),
                            savedWords = desired.savedWords && manifest.settings.savedWordsJson != null,
                            mascotSound = takeRemoteScalar("mascot_sound", desired.mascotSound, manifest.settings.mascotSoundJson != null),
                            columnLayout = takeRemoteScalar("column_layout", desired.columnLayout, manifest.settings.columnLayoutJson != null),
                            shortcuts = takeRemoteScalar("shortcuts", desired.shortcuts, manifest.settings.shortcutsJson != null),
                            dictManifest = takeRemoteScalar("dict_manifest", desired.dictManifest, manifest.settings.dictManifestJson != null),
                            ttsPrefs = takeRemoteScalar("tts_prefs", desired.ttsPrefs, manifest.settings.ttsPrefsJson != null),
                            bookStyleRatings = desired.bookStyleRatings && manifest.settings.bookStyleRatingsJson != null,
                            userDictOverrides = desired.userDictOverrides && manifest.settings.userDictOverridesJson != null,
                            appAppearance = takeRemoteScalar("app_appearance", desired.appAppearance, manifest.settings.appAppearanceJson != null),
                        )
                        // Merge additive settings + newer scalar settings back up to desktop automatically.
                        val uploadSettings = LanSettingsChoice(
                            direction = sendLocalScalar("direction", desired.direction, downloadSettings.direction),
                            typography = sendLocalScalar("typography", desired.typography, downloadSettings.typography),
                            theme = sendLocalScalar("theme", desired.theme, downloadSettings.theme),
                            dictOrder = sendLocalScalar("dict_order", desired.dictOrder, downloadSettings.dictOrder),
                            dictEnabled = sendLocalScalar("dict_enabled", desired.dictEnabled, downloadSettings.dictEnabled),
                            vocabulary = desired.vocabulary,
                            tracker = sendLocalScalar("tracker", desired.tracker, downloadSettings.tracker),
                            customColumns = desired.customColumns,
                            skipHapax = sendLocalScalar("skip_hapax", desired.skipHapax, downloadSettings.skipHapax),
                            lastingtales = desired.lastingtales,
                            studiedLanguages = sendLocalScalar("studied_languages", desired.studiedLanguages, downloadSettings.studiedLanguages),
                            readingPlan = desired.readingPlan,
                            analysisOverrides = desired.analysisOverrides,
                            hiddenRecent = desired.hiddenRecent,
                            goalHistory = desired.goalHistory,
                            customThemes = desired.customThemes,
                            catalogues = desired.catalogues,
                            ankiSettings = sendLocalScalar("anki_config", desired.ankiSettings, downloadSettings.ankiSettings),
                            popupSettings = sendLocalScalar("popup_settings", desired.popupSettings, downloadSettings.popupSettings),
                            readerPrefs = sendLocalScalar("reader_prefs", desired.readerPrefs, downloadSettings.readerPrefs),
                            readingSpeeds = sendLocalScalar("reading_speeds", desired.readingSpeeds, downloadSettings.readingSpeeds),
                            savedWords = desired.savedWords,
                            mascotSound = sendLocalScalar("mascot_sound", desired.mascotSound, downloadSettings.mascotSound),
                            columnLayout = sendLocalScalar("column_layout", desired.columnLayout, downloadSettings.columnLayout),
                            shortcuts = sendLocalScalar("shortcuts", desired.shortcuts, downloadSettings.shortcuts),
                            dictManifest = sendLocalScalar("dict_manifest", desired.dictManifest, downloadSettings.dictManifest),
                            ttsPrefs = sendLocalScalar("tts_prefs", desired.ttsPrefs, downloadSettings.ttsPrefs),
                            bookStyleRatings = desired.bookStyleRatings,
                            userDictOverrides = desired.userDictOverrides,
                            appAppearance = sendLocalScalar("app_appearance", desired.appAppearance, downloadSettings.appAppearance),
                        )
                        val downloadSessions = prefs.sessions && manifest.sessions.isNotEmpty()
                        val uploadSessions = prefs.sessions

                        val (phoneReceipt, desktopReceipt) = executeExchange(
                            session = client,
                            offered = offered,
                            remoteSettings = manifest.settings,
                            remoteSessions = manifest.sessions,
                            local = local,
                            places = places,
                            download = downloadChoices,
                            upload = uploadChoices,
                            downloadSettings = downloadSettings,
                            uploadSettings = uploadSettings,
                            downloadSessions = downloadSessions,
                            uploadSessions = uploadSessions,
                            appDark = appDark,
                            remoteAssets = manifest.assets,
                            prefs = prefs,
                            onProgress = {},
                        )
                        AutoSyncOutcome.Success(phoneReceipt, desktopReceipt, local, places, newConflicts)
                    }
                }
                when (result) {
                    AutoSyncOutcome.Revoked -> {
                        val updated = withContext(Dispatchers.IO) { peerStore.remove(desktop.desktopId) }
                        pairedDesktops = updated
                        peerStatus = peerStatus - desktop.desktopId
                        peerErrors = peerErrors - desktop.desktopId
                        pendingConflicts = pendingConflicts.filterNot { it.desktopId == desktop.desktopId }
                        notice = "${desktop.desktopName} removed this device. Pair again with a QR code if needed."
                    }
                    is AutoSyncOutcome.Success -> {
                        for (id in result.desktop.places) {
                            val book = result.local[id] ?: continue
                            val place = result.places[id]?.portable
                            library.acknowledge(LanOffer(id, book.title, book.filename, book.format, null, place))
                        }
                        val updated = withContext(Dispatchers.IO) {
                            peerStore.update(desktop.desktopId) {
                                it.copy(
                                    lastHost = host,
                                    lastPort = port,
                                    lastSyncMs = System.currentTimeMillis(),
                                )
                            }
                        }
                        pairedDesktops = updated
                        val kept = pendingConflicts.filterNot { it.desktopId == desktop.desktopId }
                        pendingConflicts = kept + result.conflicts
                        val summary = summarizeReceipts(result.phone, result.desktop)
                        peerStatus = peerStatus + (desktop.desktopId to summary)
                        val allErrors = result.phone.errors + result.desktop.errors
                        if (allErrors.isNotEmpty()) {
                            peerErrors = peerErrors + (desktop.desktopId to allErrors.first())
                        } else {
                            peerErrors = peerErrors - desktop.desktopId
                        }
                    }
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                if (manual) {
                    val msg = when (failure) {
                        is SocketTimeoutException -> "${desktop.desktopName} did not respond on this Wi-Fi network."
                        is SSLException -> "Could not verify ${desktop.desktopName}'s certificate. Pair again if desktop data was reset."
                        is EOFException -> "${desktop.desktopName} closed the connection."
                        else -> bookError(failure)
                    }
                    peerErrors = peerErrors + (desktop.desktopId to msg)
                    peerStatus = peerStatus - desktop.desktopId
                }
            } finally {
                syncingDesktopIds = syncingDesktopIds - desktop.desktopId
            }
        }
    }

    private suspend fun executeExchange(
        session: LanClient,
        offered: Map<String, LanOffer>,
        remoteSettings: LanPortableSettings,
        remoteSessions: List<LanSyncSession>,
        local: Map<String, ImportedBook>,
        places: Map<String, ImportedPlace>,
        download: List<LanChoice>,
        upload: List<LanChoice>,
        downloadSettings: LanSettingsChoice,
        uploadSettings: LanSettingsChoice,
        downloadSessions: Boolean,
        uploadSessions: Boolean,
        appDark: Boolean,
        remoteAssets: List<LanAssetOffer> = emptyList(),
        prefs: LanPeerSyncPrefs = LanPeerSyncPrefs(),
        onProgress: suspend (String) -> Unit,
    ): Pair<LanReceipt, LanReceipt> {
        val localTombstones = library.tombstonesStore.load()
        val uploadAudioFiles = hashMapOf<String, Map<String, java.io.File>>()
        val submissions = upload.mapNotNull { choice ->
            val book = local[choice.id] ?: return@mapNotNull null
            val bytes = if (choice.file) Files.size(book.document.toPath()).also { size ->
                if (size !in 1..book.format.maxMiB.toLong() * 1024 * 1024) {
                    throw IOException("${book.title} exceeds the transfer limit.")
                }
            } else null
            val place = places[book.id]?.portable?.takeIf { choice.place }?.let { saved ->
                book.open().use { reader ->
                    val excerpt = reader.sourceExcerpt(saved.position)
                        ?: throw IOException("${book.title}: The saved reading position is outside this chapter.")
                    saved.copy(
                        passage = LanPassage(
                            reader.info().textEncoding,
                            book.chapterTitle(saved.position.spine.toInt()).take(250),
                            excerpt,
                        ),
                    )
                }
            }
            val shelf = if (choice.shelf) {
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
            val savedItems = if (choice.savedItems) {
                library.exportSavedItems(book).takeIf { it.isNotEmpty() }
            } else null
            val audioOffers = if (choice.audioFiles.isNotEmpty()) {
                val diskMap = library.collectBookAudioFiles(book.id)
                uploadAudioFiles[book.id] = diskMap
                choice.audioFiles.mapNotNull { rel ->
                    val f = diskMap[rel] ?: return@mapNotNull null
                    val len = f.length()
                    if (len in 1L..MaxLanAudioFileBytes) LanAudioFileOffer(rel, len) else null
                }
            } else emptyList()
            val filename = book.filename.filterNot { it.isISOControl() || it in "/\\:" }.take(60).ifBlank { "Book" }
            if (bytes == null && place == null && shelf == null && savedItems == null && !choice.options && audioOffers.isEmpty()) {
                return@mapNotNull null
            }
            LanOffer(
                book.id, book.title.take(250), filename, book.format, bytes, place,
                book.options.takeIf { choice.options }, shelf, savedItems, audioOffers,
                addedAt = localTombstones.addedAt(book.id),
                optionsUpdatedAt = library.getBookMetaTs("options", book.id),
            )
        }
        val offeredSettings = library.exportPortableSettings(uploadSettings, appDark)
        val outgoingSessions = if (uploadSessions) library.exportSyncSessions() else emptyList()
        val localAssetsMap = collectLocalLanAssets(prefs, localTombstones.synced)
        val remoteAssetsByKey = remoteAssets.associateBy { it.key }
        fun assetAllowed(kind: String): Boolean = when (kind) {
            "font" -> prefs.customFonts
            "vn_bg" -> prefs.vnBackgrounds
            "goal_sound" -> prefs.mascotSound
            "dict_bundle" -> prefs.dictBundles
            else -> false
        }
        fun assetDeleted(a: LanAssetOffer): Boolean {
            val tbKind = if (a.kind == "dict_bundle") "dict" else a.kind
            return localTombstones.synced.isAssetDeleted(tbKind, a.name)
        }
        val downloadAssets = remoteAssets
            .filter { a ->
                assetAllowed(a.kind) && !assetDeleted(a) && if (a.kind == "dict_bundle") {
                    a.key !in localAssetsMap
                } else {
                    localAssetsMap[a.key]?.first?.bytes != a.bytes
                }
            }
            .map { it.key }
        val uploadAssets = localAssetsMap.values
            .map { it.first }
            .filter { a ->
                assetAllowed(a.kind) && !assetDeleted(a) && if (a.kind == "dict_bundle") {
                    a.key !in remoteAssetsByKey
                } else {
                    remoteAssetsByKey[a.key]?.bytes != a.bytes
                }
            }
        val proposal = LanProposal(
            download,
            submissions,
            downloadSettings,
            offeredSettings,
            downloadSessions && remoteSessions.isNotEmpty(),
            outgoingSessions,
            localTombstones.synced,
            downloadAssets,
            uploadAssets,
            prefs.progressMask(),
        )
        val plan = session.confirm(proposal)
        if (plan.progress != 0) session.exchangeProgress(plan.progress, library.history)
        val stored = mutableListOf<String>()
        val relocated = mutableListOf<String>()
        val updated = mutableListOf<String>()
        val shelfUpdated = mutableListOf<String>()
        val savedUpdated = mutableListOf<String>()
        val errors = mutableListOf<String>()
        var audioStored = 0
        for (choice in plan.download) {
            val offer = offered.getValue(choice.id)
            val options = offer.options.takeIf { choice.options }
            if (choice.file) {
                onProgress("Receiving ${offer.title}…")
                val input = session.incoming(requireNotNull(offer.bytes))
                try {
                    library.receive(
                        offer,
                        input,
                        options,
                        analyzeNow = !plan.downloadSettings.vocabulary,
                    )
                    stored.add(offer.id)
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failure: Exception) {
                    errors.add("${offer.title}: ${bookError(failure)}")
                    input.copyTo(Discard, 64 * 1024)
                }
            }
            if (choice.audioFiles.isNotEmpty()) {
                onProgress("Receiving audio for ${offer.title}…")
                val offerAudioBytes = offer.audioFiles.associate { it.path to it.bytes }
                for (rel in choice.audioFiles) {
                    val expectedBytes = offerAudioBytes.getValue(rel)
                    val input = session.incoming(expectedBytes)
                    try {
                        if (library.receiveAudioFile(offer.id, rel, input, expectedBytes)) {
                            audioStored++
                        }
                    } catch (cancelled: CancellationException) {
                        throw cancelled
                    } catch (failure: Exception) {
                        errors.add("${offer.title} ($rel): ${bookError(failure)}")
                        input.copyTo(Discard, 64 * 1024)
                    }
                }
            }
            var expected = places[offer.id]
            if (options != null) {
                try {
                    if (library.applyOptions(offer.id, options, offer.optionsUpdatedAt)) {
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
        var assetsStored = 0
        var dictBundlesInstalled = 0
        for (assetKey in plan.downloadAssets) {
            val offer = remoteAssetsByKey[assetKey] ?: continue
            val input = session.incoming(offer.bytes)
            try {
                if (receiveLanAsset(offer, input)) {
                    assetsStored++
                    if (offer.kind == "dict_bundle") dictBundlesInstalled++
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                errors.add("${offer.name}: ${bookError(failure)}")
                input.copyTo(Discard, 64 * 1024)
            }
        }
        if (dictBundlesInstalled > 0) {
            runCatching { library.reloadDictionariesFromDisk() }
        }
        val appliedSettings = if (plan.downloadSettings.any) {
            try {
                library.applyPortableSettings(
                    remoteSettings,
                    plan.downloadSettings,
                    syncLayoutAcrossFormFactors = prefs.syncLayoutAcrossFormFactors,
                )
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                errors.add(bookError(failure))
                LanSettingsChoice()
            }
        } else LanSettingsChoice()
        if (stored.isNotEmpty() && plan.downloadSettings.vocabulary) {
            withContext(Dispatchers.Main) { library.triggerMissingProfileAnalysis() }
        }
        val appliedSessions = if (plan.downloadSessions && remoteSessions.isNotEmpty()) {
            try {
                library.mergeSyncSessions(remoteSessions)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                errors.add(bookError(failure))
                0
            }
        } else 0
        val receipt = LanReceipt(
            stored, relocated, errors.take(MaxLanBooks), updated, shelfUpdated,
            appliedSettings, savedUpdated, appliedSessions, audioStored, assetsStored,
        )
        session.downloaded(receipt)
        val submitted = submissions.associateBy { it.id }
        for (choice in plan.upload) {
            val sub = submitted.getValue(choice.id)
            if (choice.file) {
                onProgress("Sending ${sub.title}…")
                session.upload(sub, local.getValue(choice.id).document)
            }
            if (choice.audioFiles.isNotEmpty()) {
                onProgress("Sending audio for ${sub.title}…")
                val diskMap = uploadAudioFiles[choice.id].orEmpty()
                val offeredBytes = sub.audioFiles.associate { it.path to it.bytes }
                for (rel in choice.audioFiles) {
                    val f = diskMap.getValue(rel)
                    session.uploadAudio(f, offeredBytes.getValue(rel))
                }
            }
        }
        for (assetKey in plan.uploadAssets) {
            val pair = localAssetsMap[assetKey] ?: continue
            onProgress("Sending ${pair.first.name}…")
            session.uploadAudio(pair.second, pair.first.bytes)
        }
        onProgress("Waiting for desktop to save the transfer…")
        return receipt to session.finish(plan, outgoingSessions.size)
    }

    private fun collectLocalLanAssets(
        prefs: LanPeerSyncPrefs,
        tombstones: LanSyncTombstones = LanSyncTombstones(),
    ): Map<String, Pair<LanAssetOffer, java.io.File>> {
        val out = linkedMapOf<String, Pair<LanAssetOffer, java.io.File>>()
        fun scan(kind: String, dir: java.io.File, exts: Set<String>, maxBytes: Long) {
            dir.listFiles()?.forEach { f ->
                if (out.size >= MaxLanAssets || !f.isFile) return@forEach
                if (tombstones.isAssetDeleted(kind, f.name)) return@forEach
                val ext = f.name.substringAfterLast('.', "").lowercase()
                val offer = LanAssetOffer(kind, f.name, f.length())
                if (ext in exts && f.length() in 1L..maxBytes && isValidLanAssetOffer(offer)) {
                    out[offer.key] = offer to f
                }
            }
        }
        if (prefs.customFonts) {
            scan("font", java.io.File(appContext.filesDir, "fonts"), setOf("ttf", "otf", "woff2", "ttc"), DropboxMaxFontBytes)
        }
        if (prefs.vnBackgrounds) {
            scan("vn_bg", java.io.File(appContext.filesDir, "vn-backgrounds"), setOf("jpg", "jpeg", "png", "webp"), DropboxMaxVnBgBytes)
        }
        if (prefs.mascotSound && out.size < MaxLanAssets) {
            val gs = GoalClipStore(appContext).file
            if (gs.isFile && gs.length() in 1L..DropboxMaxGoalSoundBytes) {
                val offer = LanAssetOffer("goal_sound", "goal-sound.opus", gs.length())
                out[offer.key] = offer to gs
            }
        }
        if (prefs.dictBundles && out.size < MaxLanAssets) {
            val dictRoot = java.io.File(appContext.filesDir, "dictionaries")
            val stageDir = java.io.File(appContext.cacheDir, "lan-dict-stage").apply { mkdirs() }
            for ((slug, dir) in DictBundleSyncHelper.collectLocalBundles(dictRoot).entries.take(24)) {
                if (out.size >= MaxLanAssets) break
                if (tombstones.isAssetDeleted("dict", slug)) continue
                val stagedZip = java.io.File(stageDir, slug)
                val metaFile = java.io.File(dir, "meta.json")
                val cachedLen = if (stagedZip.isFile &&
                    stagedZip.length() in 1L..MaxLanAssetBytes &&
                    stagedZip.lastModified() >= metaFile.lastModified()
                ) {
                    stagedZip.length()
                } else {
                    DictBundleSyncHelper.packBundleZip(dir, stagedZip, MaxLanAssetBytes)
                }
                if (cachedLen != null && cachedLen in 1L..MaxLanAssetBytes) {
                    val offer = LanAssetOffer("dict_bundle", slug, cachedLen)
                    if (isValidLanAssetOffer(offer)) {
                        out[offer.key] = offer to stagedZip
                    }
                }
            }
        }
        return out
    }

    private fun receiveLanAsset(offer: LanAssetOffer, input: java.io.InputStream): Boolean {
        if (offer.kind == "dict_bundle") {
            val tmpZip = java.io.File(appContext.cacheDir, ".lan-dict-${offer.name}")
            return try {
                tmpZip.outputStream().buffered(64 * 1024).use { out -> input.copyTo(out, 64 * 1024) }
                if (tmpZip.length() != offer.bytes) {
                    false
                } else {
                    val dictRoot = java.io.File(appContext.filesDir, "dictionaries")
                    DictBundleSyncHelper.installBundleZip(dictRoot, tmpZip, MaxLanAssetBytes)
                }
            } finally {
                tmpZip.delete()
            }
        }
        val dest = when (offer.kind) {
            "font" -> java.io.File(java.io.File(appContext.filesDir, "fonts").apply { mkdirs() }, offer.name)
            "vn_bg" -> java.io.File(java.io.File(appContext.filesDir, "vn-backgrounds").apply { mkdirs() }, offer.name)
            "goal_sound" -> GoalClipStore(appContext).file
            else -> {
                input.copyTo(Discard, 64 * 1024)
                return false
            }
        }
        dest.parentFile?.mkdirs()
        val tmp = java.io.File(dest.parentFile, ".lan-tmp-${offer.name}")
        return try {
            tmp.outputStream().use { out -> input.copyTo(out, 64 * 1024) }
            if (tmp.length() != offer.bytes) {
                tmp.delete()
                false
            } else {
                if (!tmp.renameTo(dest)) {
                    tmp.copyTo(dest, overwrite = true)
                    tmp.delete()
                }
                true
            }
        } catch (e: Exception) {
            tmp.delete()
            throw e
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
            is SSLException -> error.message?.takeIf { it.isNotBlank() }
                ?: "Could not verify the desktop connection. Show a new code and try again."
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

    private sealed interface AutoSyncOutcome {
        data object Revoked : AutoSyncOutcome
        data class Success(
            val phone: LanReceipt,
            val desktop: LanReceipt,
            val local: Map<String, ImportedBook>,
            val places: Map<String, ImportedPlace>,
            val conflicts: List<LanPositionConflict>,
        ) : AutoSyncOutcome
    }
}

internal fun summarizeReceipts(phone: LanReceipt, desktop: LanReceipt): String {
    val parts = mutableListOf<String>()
    val files = phone.stored.size + desktop.stored.size
    val audio = phone.audioFiles + desktop.audioFiles
    val places = phone.places.size + desktop.places.size
    val sessions = phone.sessions + desktop.sessions
    val saved = phone.savedItems.size + desktop.savedItems.size
    val settings = phone.settings.count + desktop.settings.count
    if (files > 0) parts.add("$files ${if (files == 1) "book" else "books"}")
    if (audio > 0) parts.add("$audio ${if (audio == 1) "audio file" else "audio files"}")
    if (places > 0) parts.add("$places ${if (places == 1) "position" else "positions"}")
    if (sessions > 0) parts.add("$sessions ${if (sessions == 1) "session" else "sessions"}")
    if (saved > 0) parts.add("$saved ${if (saved == 1) "book's notes" else "books' notes"}")
    if (settings > 0) parts.add("$settings ${if (settings == 1) "setting" else "settings"}")
    return if (parts.isEmpty()) "Up to date" else "Synced " + parts.joinToString(" · ")
}

private object Discard : OutputStream() {
    override fun write(value: Int) = Unit
    override fun write(bytes: ByteArray, offset: Int, length: Int) = Unit
}
