package io.github.caocaochan.hanstat

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.caocaochan.hanstat.readerbridge.syncHasKind
import io.github.caocaochan.hanstat.readerbridge.syncFileClear
import io.github.caocaochan.hanstat.readerbridge.syncFileHave
import io.github.caocaochan.hanstat.readerbridge.syncFileStamp
import io.github.caocaochan.hanstat.readerbridge.syncFilesFit
import io.github.caocaochan.hanstat.readerbridge.syncFilesPrune
import io.github.caocaochan.hanstat.readerbridge.syncNewPairPrefs
import java.io.EOFException
import java.io.File
import java.io.IOException
import java.net.SocketException
import java.net.SocketTimeoutException
import java.nio.file.Files
import javax.net.ssl.SSLException
import javax.net.ssl.SSLHandshakeException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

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
        val localBookBytes: Map<String, Long> = emptyMap(),
        val host: String = "",
        val grant: LanPairingGrant? = null,
        val tombstones: LanSyncTombstones = LanSyncTombstones(),
        val assets: List<LanAssetOffer> = emptyList(),
        /** The ones that would be sent in either direction. */
        val dictionaries: List<LanAssetOffer> = emptyList(),
        /** It takes pictures of covers. */
        val covers: Boolean = false,
        /** The choices to start with. */
        val prefs: LanPeerSyncPrefs = LanPeerSyncPrefs(),
        val wire: Int = 0,
        val app: String = "",
        /** What the computer left out. */
        val notes: List<String> = emptyList(),
    ) : LanState
    /** How far it is: [SyncJobs]. */
    data object Transferring : LanState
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
    private val syncFiles = SyncFiles(appContext)

    var state by mutableStateOf<LanState>(LanState.Scan)
        private set
    var pairedDesktops by mutableStateOf<List<PairedDesktop>>(emptyList())
        private set
    var discoveredDesktops by mutableStateOf<Map<String, DiscoveredDesktop>>(emptyMap())
        private set
    var pairingDesktops by mutableStateOf<List<PairingDesktop>>(emptyList())
        private set
    /** The computers with a sync that is waiting or running. */
    val syncingDesktopIds: Set<String> get() = SyncJobs.jobs.mapTo(hashSetOf()) { it.key }

    /** Why "Sync now" did nothing. The results of syncs are in [SyncResults]. */
    var peerErrors by mutableStateOf<Map<String, String>>(emptyMap())
        private set
    var pendingConflicts by mutableStateOf<List<LanPositionConflict>>(emptyList())
        private set
    val leftPlaces: List<LeftPlace> get() = library.leftPlaces
    var notice by mutableStateOf<String?>(null)
        private set

    private var connection: LanClient? = null
    private var operation: Job? = null
    private var pairingChoice: CompletableDeferred<PairingChoice>? = null
    private var pairingSavedId: String? = null
    private var pairingSavedName: String? = null
    private var nsd: NsdDiscovery? = null
    private var foregrounded = false
    private var lastAppDark = false
    private var debounceJob: Job? = null
    private var periodicJob: Job? = null
    private val lastAutoAttemptMs = HashMap<String, Long>()

    init {
        scope.launch {
            val loaded = withContext(Dispatchers.IO) {
                SyncResults.load(appContext)
                peerStore.list()
            }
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
        SyncJobs.onAppBackground(appContext)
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
            pair(code)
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
                        "No computer found on this Wi-Fi yet. Open Sync on the computer, or tap \"Enter address\" to type its address.",
                    )
                    return
                }
                chosen.host to chosen.port
            }
        }

        val (host, port) = endpoint
        startPairing(LanClient.forManualCode(host, port), host) {
            it.connectWithCode(canonicalCode, peerStore.deviceId(), peerStore.deviceName(), wantPersistent = true)
        }
    }

    fun pair(code: LanCode) = startPairing(LanClient(code), code.host) {
        it.connect(peerStore.deviceId(), peerStore.deviceName(), wantPersistent = true)
    }

    /** Connect, let the user choose, and do the first sync. */
    private fun startPairing(session: LanClient, host: String, connect: suspend (LanClient) -> LanManifest) {
        connection = session
        state = LanState.Connecting
        val choice = CompletableDeferred<PairingChoice>()
        pairingChoice = choice
        operation = scope.launch {
            SyncJobs.run(appContext, PairingKey, "the computer", ::reset) {
                try {
                    val review = withContext(Dispatchers.IO) { reviewOf(connect(session), host) }
                    progress(PairingKey, SyncProgress(SyncStep.Choosing))
                    state = review
                    firstSync(session, review, choice.await())
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failure: Exception) {
                    fail(session, failure)
                } finally {
                    if (connection === session) closeSession()
                }
            }
        }
    }

    private suspend fun reviewOf(manifest: LanManifest, host: String): LanState.Review {
        val booksSnapshot = withContext(Dispatchers.Main) { library.books }
        val engine = library.dictStore.openEngine()
        val dictionaries = LanPeerSyncPrefs(dictBundles = true, reviewMedia = true)
        val ours = syncFiles.offers(engine, dictionaries, pack = manifest.wire == 0)
            .map(SyncFiles.Local::offer).filter { it.kind == "dict_bundle" }
        val theirs = manifest.assets.filter { it.kind == "dict_bundle" }
        val marks = library.tombstonesStore.load()
        val wanted = syncFiles.wanted(ours, theirs, marks, manifest.tombstones).toSet()
        val sent = syncFiles.wanted(theirs, ours, LocalSyncTombstones(), LanSyncTombstones()).toSet()
        val known = manifest.persistent?.desktopId?.let { id -> peerStore.list().firstOrNull { it.desktopId == id } }
        return LanState.Review(
            offers = manifest.offers,
            settings = manifest.settings,
            sessions = manifest.sessions,
            localSessionsCount = library.exportSyncSessions(MaxSyncSessions).size,
            localSavedCounts = booksSnapshot.associate { it.id to library.exportSavedItems(it).size },
            localAudioFiles = booksSnapshot.associate { book ->
                book.id to library.collectBookAudioFiles(book.id).mapValues { it.value.length() }
            },
            localBookBytes = booksSnapshot.associate { it.id to it.document.length() },
            host = host,
            grant = manifest.persistent,
            tombstones = manifest.tombstones,
            assets = manifest.assets,
            covers = manifest.covers,
            dictionaries = theirs.filter { it.key in wanted } + ours.filter { it.key in sent },
            prefs = known?.prefs ?: LanPeerSyncPrefs.fromJson(JSONObject(syncNewPairPrefs())),
            wire = manifest.wire,
            app = manifest.app,
            notes = manifest.notes,
        )
    }

    private class PairingChoice(
        val download: List<LanChoice>,
        val upload: List<LanChoice>,
        val downloadSettings: LanSettingsChoice,
        val uploadSettings: LanSettingsChoice,
        val downloadSessions: Boolean,
        val uploadSessions: Boolean,
        val appDark: Boolean,
        val rememberDesktop: Boolean,
        val prefs: LanPeerSyncPrefs,
    )

    fun send(
        download: List<LanChoice>,
        upload: List<LanChoice>,
        downloadSettings: LanSettingsChoice,
        uploadSettings: LanSettingsChoice,
        downloadSessions: Boolean,
        uploadSessions: Boolean,
        appDark: Boolean,
        rememberDesktop: Boolean,
        prefs: LanPeerSyncPrefs,
    ) {
        if (state !is LanState.Review) return
        lastAppDark = appDark
        state = LanState.Transferring
        pairingChoice?.complete(
            PairingChoice(
                download, upload, downloadSettings, uploadSettings, downloadSessions, uploadSessions,
                appDark, rememberDesktop, prefs,
            ),
        )
    }

    private suspend fun firstSync(session: LanClient, review: LanState.Review, choice: PairingChoice) {
        val prefs = choice.prefs
        val grant = review.grant.takeIf { choice.rememberDesktop }
        val prefsAt = System.currentTimeMillis()
        progress(PairingKey, SyncProgress(SyncStep.Preparing))
        val offered = review.offers.associateBy { it.id }
        // Apply incoming tombstones BEFORE snapshotting local books/places so deleted books
        // and reset places are not uploaded right back during QR pairing!
        val outcome = withContext(Dispatchers.IO) {
            library.applyRemoteTombstones(review.tombstones, prefs)
            val (local, places) = withContext(Dispatchers.Main) {
                val bMap = library.books.associateBy { it.id }
                val pMap = bMap.keys.mapNotNull { id -> library.currentPlace(id)?.let { id to it } }.toMap()
                bMap to pMap
            }
            val also = prefs.settingsChoice().let {
                it.copy(
                    // These are chosen on the screen.
                    direction = false, typography = false, theme = false, dictOrder = false, dictEnabled = false,
                    vocabulary = false, tracker = false, customColumns = false, skipHapax = false,
                    lastingtales = false, studiedLanguages = false,
                    dictManifest = it.dictManifest || prefs.dictBundles,
                    appAppearance = it.appAppearance && !BuildConfig.EREADER_BUILD,
                )
            }
            val (phone, desktop) = executeExchange(
                session = session,
                key = PairingKey,
                offered = offered,
                remoteSettings = review.settings,
                remoteSessions = review.sessions,
                local = local,
                places = places,
                download = choice.download,
                upload = choice.upload.filter { it.id in local },
                // The desktop leaves out what it has no data for and refuses a request for it.
                downloadSettings = choice.downloadSettings.or(also).and(review.settings.offered()),
                uploadSettings = choice.uploadSettings.or(also),
                downloadSessions = choice.downloadSessions,
                uploadSessions = choice.uploadSessions,
                appDark = choice.appDark,
                remoteAssets = review.assets,
                remoteCovers = review.covers,
                remoteTombstones = review.tombstones,
                prefs = prefs,
                sourceDevice = grant?.desktopName ?: "Computer",
                pairing = grant?.let { prefs to prefsAt },
                // From here on both know each other, even if this first sync breaks off.
                onConfirmed = {
                    if (grant != null) {
                        val updated = peerStore.upsert(
                            PairedDesktop(
                                desktopId = grant.desktopId,
                                desktopName = grant.desktopName,
                                certPin = grant.certPin,
                                secret = grant.secret,
                                lastHost = review.host,
                                lastPort = grant.persistentPort,
                                autoSync = true,
                                prefs = prefs,
                                prefsAt = if (session.isNew) prefsAt else 0L,
                                wire = session.wire,
                                app = review.app,
                            ),
                        )
                        pairingSavedId = grant.desktopId
                        pairingSavedName = grant.desktopName
                        withContext(Dispatchers.Main) { pairedDesktops = updated }
                    }
                },
            )
            AutoSyncOutcome.Success(phone, desktop, local, places, emptyList())
        }
        acknowledge(outcome)
        if (grant != null) {
            pairedDesktops = withContext(Dispatchers.IO) {
                SyncResults.good(
                    appContext, grant.desktopId, summarizeReceipts(outcome.phone, outcome.desktop),
                    review.notes + outcome.phone.errors + outcome.desktop.errors,
                )
                peerStore.update(grant.desktopId) { it.copy(lastSyncMs = System.currentTimeMillis()) }
            }
        }
        closeSession()
        state = LanState.Finished(
            phone = outcome.phone,
            desktop = outcome.desktop,
            pairedPersistently = grant != null,
            desktopName = grant?.desktopName,
        )
    }

    private suspend fun acknowledge(result: AutoSyncOutcome.Success) {
        val acks = linkedMapOf<String, String>()
        for (id in result.desktop.places) {
            val rev = result.places[id]?.revision ?: continue
            acks[id] = rev
        }
        if (acks.isNotEmpty()) {
            library.acknowledgeRevisions(acks)
        }
    }

    private fun progress(key: String, progress: SyncProgress) = SyncJobs.report(appContext, key, progress)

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
                peerStore.update(desktopId) { it.withPrefs(transform(it.prefs)) }
            }
            pairedDesktops = updated
        }
    }

    /** The user has seen where the choices of the two devices differed. */
    fun dismissDiffered(desktopId: String) {
        scope.launch {
            pairedDesktops = withContext(Dispatchers.IO) { peerStore.update(desktopId) { it.copy(differed = null) } }
        }
    }

    /** Where it was found on this Wi-Fi, else its last address, which was checked when pairing. */
    private fun addressOf(desktop: PairedDesktop): Pair<String, Int>? =
        discoveredDesktops[desktop.desktopId]?.takeIf { isPrivateIpv4(it.host) }?.let { it.host to it.port }
            ?: desktop.lastHost.takeIf { it.isNotBlank() }?.let { it to desktop.lastPort }

    fun forgetDesktop(desktop: PairedDesktop) {
        val address = addressOf(desktop)
        SyncJobs.cancel(desktop.desktopId)
        scope.launch {
            val updated = withContext(Dispatchers.IO) {
                SyncResults.forget(appContext, desktop.desktopId)
                peerStore.remove(desktop.desktopId)
            }
            pairedDesktops = updated
            peerErrors = peerErrors - desktop.desktopId
            pendingConflicts = pendingConflicts.filterNot { it.desktopId == desktop.desktopId }
            if (address != null) {
                val (host, port) = address
                withContext(Dispatchers.IO) {
                    quietly {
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

    fun reports(bookId: String, revision: String?): Boolean =
        pendingConflicts.any { it.bookId == bookId && it.desktopOffer.place?.revision == revision }

    /** The user has chosen a position for this book, here or for Dropbox. */
    fun settled(bookId: String, revision: String?) {
        pendingConflicts = pendingConflicts.filterNot {
            it.bookId == bookId && (revision == null || it.desktopOffer.place?.revision == revision)
        }
    }

    fun resolveConflict(bookId: String, useDesktop: Boolean) {
        val conflict = pendingConflicts.firstOrNull { it.bookId == bookId } ?: return
        scope.launch {
            val error = library.settlePlace(conflict.desktopOffer, useDesktop)
            if (error != null) {
                notice = "“${conflict.bookTitle}” was not changed: $error"
                return@launch
            }
            val peer = pairedDesktops.firstOrNull { it.desktopId == conflict.desktopId }
            notice = if (useDesktop) "“${conflict.bookTitle}” is now at the position from ${peer?.desktopName ?: "the computer"}."
            else "Kept this phone’s position in “${conflict.bookTitle}”."
            if (peer != null) syncPaired(peer, manual = false, appDark = lastAppDark)
        }
    }

    fun goBackToLeftPlace(bookId: String) {
        val left = leftPlaces.firstOrNull { it.bookId == bookId } ?: return
        scope.launch {
            val error = library.goBackToLeftPlace(bookId)
            if (error != null) {
                notice = "“${left.title}” was not changed: $error"
                return@launch
            }
            notice = "“${left.title}” is back at chapter ${left.place.position.spine.toInt() + 1}."
        }
    }

    fun dismissLeftPlace(bookId: String) {
        library.dismissLeftPlace(bookId)
    }

    private fun triggerAutoSyncAll(force: Boolean) {
        if (state != LanState.Scan) return
        for (peer in pairedDesktops) {
            if (peer.autoSync) maybeAutoSync(peer, force = force)
        }
    }

    private fun maybeAutoSync(peer: PairedDesktop, force: Boolean) {
        if (state != LanState.Scan) return
        if (SyncJobs.of(peer.desktopId) != null) return
        // One that needs the user is not tried every minute.
        if (!force && SyncResults.all[peer.desktopId]?.let { !it.ok && it.needsUser } == true) return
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
        if (SyncJobs.of(desktop.desktopId) != null) return
        val address = addressOf(desktop)
        if (address == null) {
            if (manual) {
                peerErrors = peerErrors + (desktop.desktopId to "${desktop.desktopName} was not found on this Wi-Fi yet.")
            }
            return
        }
        val (host, port) = address
        peerErrors = peerErrors - desktop.desktopId
        val client = LanClient(host, port, desktop.certPin.hexToByteArray(), pinLabel = "saved pairing")
        var stopped = false
        val job = scope.launch(start = CoroutineStart.LAZY) {
            try {
                val result = withContext(Dispatchers.IO) {
                    client.use {
                        // The choices may have changed while this sync waited for its turn.
                        val now = peerStore.list().firstOrNull { it.desktopId == desktop.desktopId } ?: desktop
                        val manifest = client.connectPersistent(
                            peerId = peerStore.deviceId(),
                            desktopId = desktop.desktopId,
                            secret = desktop.secret,
                            action = "sync",
                            autoSync = true,
                            forget = false,
                            connectTimeoutMs = if (manual) 6_000 else 3_500,
                            prefs = now.prefs,
                            prefsAt = now.prefsAt,
                        )
                        if (manifest.revoked) {
                            return@use AutoSyncOutcome.Revoked
                        }
                        progress(desktop.desktopId, SyncProgress(SyncStep.Preparing))
                        val prefs = shareChoices(now, manifest)
                        val tombOutcome = library.applyRemoteTombstones(manifest.tombstones, prefs)
                        val mergedTombstones = tombOutcome.tombstones
                        val (local, places) = withContext(Dispatchers.Main) {
                            val pendingDeletes = library.pendingDeleteBookIds()
                            val bMap = library.books.filterNot { it.id in pendingDeletes }.associateBy { it.id }
                            val pMap = bMap.keys.mapNotNull { id -> library.currentPlace(id)?.let { id to it } }.toMap()
                            bMap to pMap
                        }
                        val offered = manifest.offers.associateBy { it.id }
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
                            val dlAnalysis = prefs.bookAnalysis && (file || hasBook) && offer.analysisMetaJson != null &&
                                io.github.caocaochan.hanstat.readerbridge.syncAnalysisMetaBeats(
                                    offer.analysisMetaJson.toString(),
                                    library.readSyncedAnalysisMeta(offer.id)?.toString(),
                                )
                            val choice = LanChoice(
                                id = offer.id,
                                file = file,
                                place = takePlace,
                                options = options,
                                shelf = shelf,
                                savedItems = savedItems,
                                audioFiles = dlAudio,
                                analysis = dlAnalysis,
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
                            // Both ways when each side changed something: the newer of each field wins.
                            val sendShelf = prefs.shelf && (dl?.shelf != true || library.shelfMeta(book).isNewerThan(
                                remoteOffer?.shelf, manifest.covers, id in mergedTombstones.synced.unmarkedRead,
                            ))
                            val localOptsTs = library.getBookMetaTs("options", id)
                            val sendOptions = prefs.shelf && (book.options != ImportOptions() || localOptsTs > 0L) && (dl?.options != true ||
                                localOptsTs > (remoteOffer?.optionsUpdatedAt ?: 0L))
                            val hasSaved = prefs.savedItems && library.exportSavedItems(book).isNotEmpty()
                            val ulAudio = if (prefs.audio) {
                                val remoteAudio = remoteOffer?.audioFiles?.associate { it.path to it.bytes }.orEmpty()
                                localAudioByBook[id].orEmpty()
                                    .filter { (rel, f) -> remoteAudio[rel] != f.length() }
                                    .keys
                                    .toList()
                            } else emptyList()
                            val localAnalysisMeta = if (prefs.bookAnalysis) library.readSyncedAnalysisMeta(id) else null
                            val ulAnalysis = localAnalysisMeta != null && dl?.analysis != true &&
                                io.github.caocaochan.hanstat.readerbridge.syncAnalysisMetaBeats(
                                    localAnalysisMeta.toString(),
                                    remoteOffer?.analysisMetaJson?.toString(),
                                )
                            val choice = LanChoice(
                                id = id,
                                file = file,
                                place = sendPlace,
                                options = sendOptions,
                                shelf = sendShelf,
                                savedItems = hasSaved,
                                audioFiles = ulAudio,
                                analysis = ulAnalysis,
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
                            readerPresets = desired.readerPresets && manifest.settings.readerPresetsJson != null,
                            catalogues = desired.catalogues && manifest.settings.cataloguesJson != null,
                            ankiSettings = takeRemoteScalar("anki_config", desired.ankiSettings, manifest.settings.ankiConfigJson != null),
                            ankiKnown = desired.ankiKnown && manifest.settings.ankiKnownJson != null,
                            popupSettings = takeRemoteScalar("popup_settings", desired.popupSettings, manifest.settings.popupSettingsJson != null),
                            readerPrefs = takeRemoteScalar("reader_prefs", desired.readerPrefs, manifest.settings.readerPrefsJson != null),
                            readingSpeeds = takeRemoteScalar("reading_speeds", desired.readingSpeeds, manifest.settings.readingSpeedsJson != null),
                            savedWords = desired.savedWords && manifest.settings.savedWordsJson != null,
                            comics = desired.comics && manifest.settings.comicsJson != null,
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
                            readerPresets = desired.readerPresets,
                            catalogues = desired.catalogues,
                            ankiSettings = sendLocalScalar("anki_config", desired.ankiSettings, downloadSettings.ankiSettings),
                            ankiKnown = desired.ankiKnown,
                            popupSettings = sendLocalScalar("popup_settings", desired.popupSettings, downloadSettings.popupSettings),
                            readerPrefs = sendLocalScalar("reader_prefs", desired.readerPrefs, downloadSettings.readerPrefs),
                            readingSpeeds = sendLocalScalar("reading_speeds", desired.readingSpeeds, downloadSettings.readingSpeeds),
                            savedWords = desired.savedWords,
                            comics = desired.comics,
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
                            key = desktop.desktopId,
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
                            remoteCovers = manifest.covers,
                            remoteTombstones = manifest.tombstones,
                            prefs = prefs,
                            sourceDevice = desktop.desktopName,
                        )
                        AutoSyncOutcome.Success(phoneReceipt, desktopReceipt, local, places, newConflicts, manifest.notes)
                    }
                }
                when (result) {
                    AutoSyncOutcome.Revoked -> {
                        val updated = withContext(Dispatchers.IO) {
                            SyncResults.forget(appContext, desktop.desktopId)
                            peerStore.remove(desktop.desktopId)
                        }
                        pairedDesktops = updated
                        peerErrors = peerErrors - desktop.desktopId
                        pendingConflicts = pendingConflicts.filterNot { it.desktopId == desktop.desktopId }
                        notice = "${desktop.desktopName} removed this device. Pair again with a QR code if needed."
                    }
                    is AutoSyncOutcome.Success -> {
                        acknowledge(result)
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
                        withContext(Dispatchers.IO) {
                            SyncResults.good(
                                appContext, desktop.desktopId, summarizeReceipts(result.phone, result.desktop),
                                result.notes + result.phone.errors + result.desktop.errors,
                            )
                        }
                    }
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                if (stopped) return@launch
                val name = desktop.desktopName
                if (failure is LanUnreachable) {
                    // An automatic sync finds a computer that is off all the time.
                    if (manual) peerErrors = peerErrors + (desktop.desktopId to
                        "$name did not answer. Check that 夜读 is open there and both are on the same Wi-Fi. " +
                            "If they are, open Sync there: a firewall may be blocking 夜读.")
                    return@launch
                }
                val text = when (failure) {
                    is LanRejected -> failure.text(name)
                    is SocketTimeoutException -> "$name stopped answering."
                    is SSLException -> "Could not verify $name. Pair it again if 夜读 was reset there."
                    is EOFException, is SocketException -> "The connection to $name was lost."
                    else -> bookError(failure)
                }
                withContext(Dispatchers.IO) {
                    SyncResults.failed(
                        appContext, desktop.desktopId, text,
                        needsUser = (failure as? LanRejected)?.needsUser ?: (failure is SSLHandshakeException),
                    )
                }
            }
        }
        scope.launch {
            SyncJobs.run(appContext, desktop.desktopId, desktop.desktopName, cancel = {
                stopped = true
                job.cancel()
                // A read that waits for the computer only ends with the connection.
                quietly { client.close() }
            }) { job.join() }
            if (!job.isCompleted) job.cancel()
        }
    }

    /** Take over the choices the two devices have agreed on. An older computer has its own. */
    private suspend fun shareChoices(before: PairedDesktop, manifest: LanManifest): LanPeerSyncPrefs {
        val next = peerStore.update(before.desktopId) {
            val seen = it.copy(wire = manifest.wire, app = manifest.app)
            // Not over a change that was made here since the sync began.
            if (manifest.prefs == null || manifest.prefsAt <= it.prefsAt) seen
            else seen.copy(
                prefs = manifest.prefs,
                prefsAt = manifest.prefsAt,
                differed = if (before.prefsAt == 0L) manifest.differed else null,
            )
        }
        withContext(Dispatchers.Main) { pairedDesktops = next }
        return manifest.prefs ?: before.prefs
    }

    private suspend fun executeExchange(
        session: LanClient,
        key: String,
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
        remoteAssets: List<LanAssetOffer>,
        remoteCovers: Boolean,
        remoteTombstones: LanSyncTombstones,
        prefs: LanPeerSyncPrefs,
        sourceDevice: String? = null,
        pairing: Pair<LanPeerSyncPrefs, Long>? = null,
        onConfirmed: suspend () -> Unit = {},
    ): Pair<LanReceipt, LanReceipt> {
        val errors = mutableListOf<String>()
        val localTombstones = library.tombstonesStore.load()
        val root = syncFiles.partial
        syncFilesPrune(root.path)
        val uploadAudioFiles = hashMapOf<String, Map<String, File>>()
        // An older computer refuses a longer list as a whole.
        val picked = if (session.isNew || upload.size <= MaxLanBooks) upload else {
            errors.add(
                "${upload.size - MaxLanBooks} books were left out: 夜读 on the computer takes $MaxLanBooks at most. Update it to sync all.",
            )
            upload.sortedByDescending { places[it.id]?.openedAt ?: 0L }.take(MaxLanBooks)
        }
        val exportPassages = library.resolvePassagesForExport(
            picked.mapNotNull { choice ->
                if (!choice.place) return@mapNotNull null
                val book = local[choice.id] ?: return@mapNotNull null
                val place = places[choice.id] ?: return@mapNotNull null
                book to place
            },
        )
        val submissions = picked.mapNotNull { choice ->
            currentCoroutineContext().ensureActive()
            val book = local[choice.id] ?: return@mapNotNull null
            try {
                submission(book, choice, places[choice.id], exportPassages[choice.id], localTombstones, uploadAudioFiles, errors)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                // One damaged book doesn't stop the sync.
                errors.add("${book.title}: ${bookError(failure)}")
                null
            }
        }
        val offeredSettings = library.exportPortableSettings(uploadSettings, appDark, errors)
        val outgoingSessions = if (uploadSessions) {
            library.exportSyncSessions(if (session.isNew) MaxSyncSessions else MaxLanSessions)
        } else emptyList()
        val engine = library.dictStore.openEngine()
        val localAssetsMap = syncFiles.offers(engine, prefs, pack = !session.isNew).associateBy { it.offer.key }
        val shelves = download.mapNotNull { if (it.file || it.id in local) offered[it.id]?.shelf else null }
        val remoteAssetsByKey = syncFiles.withoutUselessCovers(
            remoteAssets.filter { syncHasKind(prefs.json().toString(), it.kind) }, shelves, remoteSettings.comicsJson?.toString(),
        ).associateBy { it.key }
        val ourOffers = localAssetsMap.values.map { it.offer }.filter { remoteCovers || it.kind != "cover" }
        val theirOffers = remoteAssetsByKey.values.toList()
        val wantedAssets = syncFiles.wanted(ourOffers, theirOffers, localTombstones, remoteTombstones)
        val uploadKeys = syncFiles.wanted(theirOffers, ourOffers, LocalSyncTombstones(), LanSyncTombstones()).toSet()
        val uploadAssets = ourOffers.filter { it.key in uploadKeys }

        // Leave out what this phone has no room for, before it is sent.
        var need = 0L
        fun fits(bytes: Long, title: String): Boolean {
            if (bytes == 0L || syncFilesFit(root.path, (need + bytes).toULong())) {
                need += bytes
                return true
            }
            errors.add("$title: not enough free space on this phone.")
            return false
        }
        val fitting = download.map { choice ->
            val offer = offered.getValue(choice.id)
            if (!choice.file || fits(offer.bytes ?: 0L, offer.title)) {
                need += offer.audioFiles.filter { it.path in choice.audioFiles }.sumOf { it.bytes }
                choice
            } else {
                LanChoice(choice.id, savedItems = choice.savedItems)
            }
        }.filter { it.selected }
        val downloadAssets = wantedAssets.sortedBy { remoteAssetsByKey.getValue(it).bytes }
            .filter { remoteAssetsByKey.getValue(it).let { o -> fits(o.bytes, o.label) } }

        val stamps = downloadAssets.associateWith { syncFileStamp(remoteAssetsByKey.getValue(it).json().toString()) }
        val have = HashMap<String, Long>()
        if (session.isNew) {
            fun known(name: String, stamp: String) {
                val bytes = syncFileHave(root.path, name, stamp).toLong()
                if (bytes > 0L) have[name] = bytes
            }
            for (choice in fitting) {
                if (choice.file) known(bookKey(choice.id), choice.id)
                for (a in offered.getValue(choice.id).audioFiles) {
                    if (a.path in choice.audioFiles && a.bytes > ResumeFrom) known(audioKey(choice.id, a.path), a.bytes.toString())
                }
            }
            for ((name, stamp) in stamps) known(name, stamp)
        }
        val proposal = LanProposal(
            fitting,
            submissions,
            downloadSettings,
            offeredSettings,
            downloadSessions && remoteSessions.isNotEmpty(),
            outgoingSessions,
            localTombstones.synced,
            downloadAssets,
            uploadAssets,
            prefs.progressMask(),
            have,
            pairing?.first,
            pairing?.second ?: 0L,
            prefs.reviewMask(library.review.enabled),
            // Without it the computer sends everything, which also works.
            if (prefs.progressMask() == 0) null else runCatching { library.history.held() }.getOrNull(),
        )
        progress(key, SyncProgress(SyncStep.Preparing, "Waiting for the computer"))
        val plan = session.confirm(proposal, errors)
        onConfirmed()
        if (plan.progress != 0) {
            errors += session.exchangeProgress(plan.progress, library.history, plan.progressHeld) { progress(key, it) }
        }
        var reviewItems = 0
        var reviewMedia = 0
        if (plan.review != 0) {
            progress(key, SyncProgress(SyncStep.Preparing, "Syncing review cards"))
            val review = session.exchangeReview(plan.review, appContext.filesDir)
            reviewItems = review.items.toInt()
            reviewMedia = review.media.toInt()
            errors += review.problems
            withContext(Dispatchers.Main) { library.review.onSynced() }
        }

        var done = 0L
        var total = plan.download.sumOf { choice ->
            val offer = offered.getValue(choice.id)
            (if (choice.file) offer.bytes ?: 0L else 0L) +
                (if (choice.analysis) offer.analysisMetaJson?.optLong("bytes", 0L) ?: 0L else 0L) +
                offer.audioFiles.filter { it.path in choice.audioFiles }.sumOf { it.bytes }
        } + plan.downloadAssets.sumOf { remoteAssetsByKey[it]?.bytes ?: 0L }

        /** One file from the computer, put into its place by [place]. */
        suspend fun receive(name: String, stamp: String, title: String, bytes: Long, place: suspend (File) -> Unit): Boolean {
            currentCoroutineContext().ensureActive()
            val start = done
            var got = done
            done += bytes
            progress(key, SyncProgress(SyncStep.Receiving, title, start, total))
            // Anything but a SyncFileException is about the connection, and ends the sync.
            val file = try {
                session.receive(root, name, stamp, bytes) {
                    got += it
                    progress(key, SyncProgress(SyncStep.Receiving, title, got, total))
                }
            } catch (failure: SyncFileException) {
                errors.add("$title: ${failure.message}")
                return false
            }
            return try {
                place(file)
                syncFileClear(root.path, name)
                true
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                errors.add("$title: ${bookError(failure)}")
                false
            } finally {
                if (!session.isNew) file.delete()
            }
        }

        val stored = mutableListOf<String>()
        val relocated = mutableListOf<String>()
        val pendingPlaceRequests = mutableListOf<OfflineLibraryModel.PlaceReceiveRequest>()
        val updated = mutableListOf<String>()
        val shelfUpdated = mutableListOf<String>()
        val savedUpdated = mutableListOf<String>()
        var audioStored = 0
        var analysesStored = 0
        for (choice in plan.download) {
            val offer = offered.getValue(choice.id)
            val options = offer.options.takeIf { choice.options }
            /** Do [step] for this book; an error is reported and the rest goes on. */
            suspend fun attempt(step: suspend () -> Unit) {
                try {
                    step()
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failure: Exception) {
                    errors.add("${offer.title}: ${bookError(failure)}")
                }
            }
            if (choice.file) {
                val bytes = requireNotNull(offer.bytes)
                val arrived = receive(bookKey(offer.id), offer.id, offer.title, bytes) { file ->
                    file.inputStream().buffered().use { input ->
                        library.receive(
                            offer, IncomingBook(input, bytes), options,
                            analyzeNow = !plan.downloadSettings.vocabulary,
                        )
                    }
                }
                if (arrived) stored.add(offer.id)
            }
            val audioBytes = offer.audioFiles.associate { it.path to it.bytes }
            for (rel in choice.audioFiles) {
                val bytes = audioBytes.getValue(rel)
                val arrived = receive(audioKey(offer.id, rel), bytes.toString(), offer.title, bytes) { file ->
                    file.inputStream().use { library.receiveAudioFile(offer.id, rel, it, bytes) }
                }
                if (arrived) audioStored++
            }
            if (choice.analysis && offer.analysisMetaJson != null) {
                val meta = offer.analysisMetaJson
                val bytes = meta.optLong("bytes", 0L)
                val hash = meta.optString("hash", "")
                if (bytes > 0L && hash.isNotEmpty()) {
                    val arrived = receive(analysisKey(offer.id), hash, offer.title, bytes) { file ->
                        library.importSyncedAnalysisBytes(offer.id, file.readBytes())
                    }
                    if (arrived) analysesStored++
                }
            }
            var expected = places[offer.id]
            var bookMissing = false
            if (options != null) attempt {
                when (library.applyOptionsResult(offer.id, options, offer.optionsUpdatedAt)) {
                    OfflineLibraryModel.ApplyOptionsResult.Applied -> {
                        updated.add(offer.id)
                        expected = withContext(Dispatchers.Main) { library.places[offer.id] }
                    }
                    OfflineLibraryModel.ApplyOptionsResult.KeptLocal -> {
                        // Local options are newer: not an error, and do not skip applying the place.
                        updated.add(offer.id)
                    }
                    OfflineLibraryModel.ApplyOptionsResult.MissingBook -> {
                        bookMissing = true
                        errors.add("${offer.title}: Reading options require the matching book.")
                    }
                }
            }
            if (choice.shelf && offer.shelf != null) attempt {
                if (library.applyShelf(offer.id, offer.shelf)) shelfUpdated.add(offer.id)
                else errors.add("${offer.title}: Shelf metadata requires the matching book.")
            }
            if (choice.savedItems && !offer.savedItems.isNullOrEmpty()) attempt {
                if (library.mergeSavedItems(offer.id, offer.savedItems)) savedUpdated.add(offer.id)
            }
            if (choice.place && !bookMissing) {
                pendingPlaceRequests += OfflineLibraryModel.PlaceReceiveRequest(offer, expected, sourceDevice)
            }
        }
        if (pendingPlaceRequests.isNotEmpty()) {
            try {
                val applied = library.receivePlaces(pendingPlaceRequests)
                for (req in pendingPlaceRequests) {
                    if (req.offer.id in applied) relocated.add(req.offer.id)
                    else errors.add("${req.offer.title}: The phone could not apply the offered reading position.")
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                errors.add(bookError(failure))
            }
        }
        var assetsStored = 0
        var newDictionaries = false
        try {
            for (assetKey in plan.downloadAssets) {
                val offer = remoteAssetsByKey.getValue(assetKey)
                receive(assetKey, stamps.getValue(assetKey), offer.label, offer.bytes) { file ->
                    if (syncFiles.place(engine, offer, file)) {
                        assetsStored++
                        syncFiles.noteReceived(listOf(offer))
                        newDictionaries = newDictionaries || offer.kind == "dict_bundle"
                    }
                }
            }
        } finally {
            // Also the ones that arrived before the connection broke off.
            library.makeCovers()
            if (newDictionaries) withContext(NonCancellable) { runCatching { library.reloadDictionariesFromDisk() } }
        }
        progress(key, SyncProgress(SyncStep.Saving))
        val appliedSettings = if (plan.downloadSettings.any) {
            try {
                library.applyPortableSettings(
                    remoteSettings,
                    plan.downloadSettings,
                    syncLayoutAcrossFormFactors = prefs.syncLayoutAcrossFormFactors,
                    problems = errors,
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
        fun receipt(errors: List<String>) = LanReceipt(
            stored, relocated, errors, updated, shelfUpdated,
            appliedSettings, savedUpdated, appliedSessions, audioStored, assetsStored,
            reviewItems, reviewMedia, analysesStored,
        )
        session.downloaded(receipt(errors.take(MaxLanBooks)))

        val submitted = submissions.associateBy { it.id }
        val uploadBytes = uploadAssets.associate { it.key to it.bytes }
        done = 0L
        total = plan.upload.sumOf { choice ->
            val offer = submitted.getValue(choice.id)
            (if (choice.file) offer.bytes ?: 0L else 0L) +
                (if (choice.analysis) offer.analysisMetaJson?.optLong("bytes", 0L) ?: 0L else 0L) +
                offer.audioFiles.filter { it.path in choice.audioFiles }.sumOf { it.bytes }
        } + plan.uploadAssets.sumOf { uploadBytes[it] ?: 0L }
        suspend fun send(name: String, title: String, file: File, bytes: Long) {
            currentCoroutineContext().ensureActive()
            var sent = done
            done += bytes
            progress(key, SyncProgress(SyncStep.Sending, title, sent, total))
            try {
                session.send(name, file, bytes, plan.have[name] ?: 0L) {
                    sent += it
                    progress(key, SyncProgress(SyncStep.Sending, title, sent, total))
                }
            } catch (_: SyncFileException) {
                // The computer reports it too.
            }
        }
        for (choice in plan.upload) {
            val offer = submitted.getValue(choice.id)
            if (choice.file) {
                send(bookKey(offer.id), offer.title, local.getValue(offer.id).document, requireNotNull(offer.bytes))
            }
            val files = uploadAudioFiles[offer.id].orEmpty()
            val audioBytes = offer.audioFiles.associate { it.path to it.bytes }
            for (rel in choice.audioFiles) {
                send(audioKey(offer.id, rel), offer.title, files.getValue(rel), audioBytes.getValue(rel))
            }
            if (choice.analysis && offer.analysisMetaJson != null) {
                val f = library.syncedAnalysisFile(offer.id)
                val sz = offer.analysisMetaJson.optLong("bytes", 0L)
                if (f.isFile && sz > 0L) {
                    send(analysisKey(offer.id), offer.title, f, sz)
                }
            }
        }
        for (assetKey in plan.uploadAssets) {
            val asset = localAssetsMap.getValue(assetKey)
            send(assetKey, asset.offer.label, asset.file, asset.offer.bytes)
        }
        progress(key, SyncProgress(SyncStep.Saving))
        return receipt(errors) to session.finish(plan, outgoingSessions.size)
    }

    /** What to offer of one book. What can't be read of it is left out and reported. */
    private suspend fun submission(
        book: ImportedBook,
        choice: LanChoice,
        saved: ImportedPlace?,
        cachedPassage: LanPassage?,
        marks: LocalSyncTombstones,
        audio: MutableMap<String, Map<String, File>>,
        errors: MutableList<String>,
    ): LanOffer? {
        val bytes = if (choice.file) Files.size(book.document.toPath()).takeIf { size ->
            (size in 1..book.format.maxMiB.toLong() * 1024 * 1024).also {
                if (!it) errors.add("${book.title}: larger than the ${book.format.maxMiB} MB a book may have.")
            }
        } else null
        val place = saved?.portable?.takeIf { choice.place }?.let { portable ->
            val passage = portable.passage ?: cachedPassage
            if (passage != null) portable.copy(passage = passage) else portable
        }
        val shelf = if (choice.shelf) {
            library.shelfMeta(book)
        } else null
        val savedItems = if (choice.savedItems) {
            library.exportSavedItems(book).takeIf { it.isNotEmpty() }
        } else null
        val audioOffers = if (choice.audioFiles.isNotEmpty()) {
            val diskMap = library.collectBookAudioFiles(book.id)
            audio[book.id] = diskMap
            choice.audioFiles.mapNotNull { rel ->
                val f = diskMap[rel] ?: return@mapNotNull null
                val len = f.length()
                if (len in 1L..MaxLanAudioFileBytes) LanAudioFileOffer(rel, len) else null
            }
        } else emptyList()
        val analysisMeta = if (choice.analysis) library.readSyncedAnalysisMeta(book.id) else null
        val filename = book.filename.filterNot { it.isISOControl() || it in "/\\:" }.take(60).ifBlank { "Book" }
        if (bytes == null && place == null && shelf == null && savedItems == null && !choice.options && audioOffers.isEmpty() && analysisMeta == null) {
            return null
        }
        return LanOffer(
            book.id, book.title.take(250), filename, book.format, bytes, place,
            book.options.takeIf { choice.options }, shelf, savedItems, audioOffers,
            addedAt = marks.addedAt(book.id),
            optionsUpdatedAt = library.getBookMetaTs("options", book.id),
            analysisMetaJson = analysisMeta,
        )
    }

    private fun bookKey(id: String) = "book/$id"
    private fun audioKey(id: String, rel: String) = "audio/$id/$rel"
    private fun analysisKey(id: String) = "analysis/$id"

    fun reset() {
        closeSession()
        operation?.cancel()
        operation = null
        state = LanState.Scan
    }

    /** Stop the running sync with a computer. What has arrived stays. */
    fun cancelSync(desktopId: String) = SyncJobs.cancel(desktopId)

    private fun fail(session: LanClient, error: Exception) {
        if (connection !== session) return
        val savedId = pairingSavedId
        val savedName = pairingSavedName ?: "the computer"
        closeSession()
        val known = (error as? LanRejected)?.text(savedName)
        val message = known ?: when (error) {
            is LanUnreachable, is SocketTimeoutException ->
                "The computer did not answer. Check that both are on the same Wi-Fi, and use a new code. " +
                    "If it still doesn’t, look at Sync on the computer: a firewall may be blocking 夜读."
            is SSLException -> error.message?.takeIf { it.isNotBlank() }
                ?: "Could not verify the computer. Use a new code and try again."
            is EOFException, is SocketException -> "The connection to the computer was lost. Use a new code to try again."
            else -> bookError(error)
        }
        if (savedId != null) {
            scope.launch(Dispatchers.IO) {
                SyncResults.failed(
                    appContext,
                    savedId,
                    message,
                    needsUser = (error as? LanRejected)?.needsUser ?: (error is SSLHandshakeException),
                )
            }
        }
        state = LanState.Failed(message)
    }

    private fun closeSession() {
        quietly { connection?.close() }
        connection = null
        pairingChoice = null
        pairingSavedId = null
        pairingSavedName = null
    }

    private sealed interface AutoSyncOutcome {
        data object Revoked : AutoSyncOutcome
        data class Success(
            val phone: LanReceipt,
            val desktop: LanReceipt,
            val local: Map<String, ImportedBook>,
            val places: Map<String, ImportedPlace>,
            val conflicts: List<LanPositionConflict>,
            val notes: List<String> = emptyList(),
        ) : AutoSyncOutcome
    }

    private companion object {
        const val PairingKey = ""

        /** Smaller files start again. */
        const val ResumeFrom = 8L * 1024 * 1024
    }
}

internal fun summarizeReceipts(phone: LanReceipt, desktop: LanReceipt): String =
    io.github.caocaochan.hanstat.readerbridge.syncSummary(phone.json().toString(), desktop.json().toString())
