package io.github.caocaochan.hanstat

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Controller for LastingTales on Android (both standard & ereader flavors).
 * Manages OAuth 2.1 PKCE sign-in, token storage, open journeys, per-book linking,
 * automatic/manual progress posting, journey finishing, edition counts, and suggestions.
 */
internal class LastingTalesModel(
    private val library: OfflineLibraryModel,
    context: Context,
    private val scope: CoroutineScope,
) {
    private val appContext = context.applicationContext
    internal val tokenStore = AndroidKeystoreLtTokenStore(appContext)
    internal val dataStore = LastingTalesDataStore(appContext)
    private val tokenManager = LastingTalesTokenManager(
        endpoint = LiveLtTokenEndpoint(),
        store = tokenStore,
    )
    private val client = LastingTalesApiClient(tokenManager)

    var sessionProbed by mutableStateOf(false)
        private set
    var connected by mutableStateOf(false)
        private set
    var signingIn by mutableStateOf(false)
        private set
    var busyJourneys by mutableStateOf(false)
        private set
    var statusMessage by mutableStateOf<String?>(null)
        private set
    var errorMessage by mutableStateOf<String?>(null)
        private set
    var snapshot by mutableStateOf(LtStoreSnapshot())
        private set
    var openSettingsTick by mutableIntStateOf(0)
        private set

    private var startupJourneysFetched = false
    private var consecutive500s = 0
    private var backoffUntilElapsedMs = 0L

    val links: Map<String, LanLastingTalesLinkSync> get() = snapshot.sync.links
    val journeys: List<LtJourney> get() = snapshot.cache.journeys
    val postMode: LtPostMode get() = snapshot.postMode
    val fetchJourneysOnStart: Boolean get() = snapshot.fetchJourneysOnStart
    val isRateLimitedNow: Boolean get() = snapshot.isRateLimitedNow

    init {
        scope.launch {
            val (snap, hasToken) = withContext(Dispatchers.IO) {
                dataStore.loadSnapshot() to tokenManager.probeStoredSession()
            }
            snapshot = snap
            connected = hasToken
            sessionProbed = true
            maybeFetchOnStart()
        }
    }

    fun onAppForeground() {
        scope.launch {
            val (snap, hasToken) = withContext(Dispatchers.IO) {
                dataStore.loadSnapshot() to tokenManager.probeStoredSession()
            }
            snapshot = snap
            connected = hasToken
            sessionProbed = true
            maybeFetchOnStart()
        }
    }

    private fun maybeFetchOnStart() {
        if (connected &&
            snapshot.fetchJourneysOnStart &&
            !startupJourneysFetched &&
            !busyJourneys &&
            !snapshot.isRateLimitedNow
        ) {
            startupJourneysFetched = true
            refreshJourneys()
        }
    }

    /** Reload from disk after LAN or Dropbox sync merges incoming LastingTales state. */
    fun reloadFromSync() {
        scope.launch {
            val snap = withContext(Dispatchers.IO) { dataStore.loadSnapshot() }
            snapshot = snap
        }
    }

    fun linkFor(bookId: String): LanLastingTalesLinkSync? = snapshot.sync.links[bookId]

    fun bookHasActiveJourney(bookId: String): Boolean = linkFor(bookId)?.journeyId != null

    fun bookSummary(bookId: String): String? {
        val link = linkFor(bookId) ?: return null
        return when {
            link.journeyId != null -> when {
                link.lastPostedProgress != null && link.cachedTotal != null ->
                    "Ch. ${link.lastPostedProgress}/${link.cachedTotal}"
                link.lastPostedProgress != null -> "Ch. ${link.lastPostedProgress}"
                link.cachedTotal != null -> "0/${link.cachedTotal}"
                else -> "Linked"
            }
            link.pendingSuggestionId != null -> "Pending"
            link.mediaId.isNotEmpty() -> "Closed"
            else -> null
        }
    }

    // -------------------------------------------------------------------------
    // OAuth 2.1 PKCE Sign-In & Session
    // -------------------------------------------------------------------------

    fun beginSignIn(activityContext: Context) {
        if (signingIn) return
        val pkce = LtPkcePair.generate()
        tokenStore.savePendingOAuth(pkce.codeVerifier, pkce.state)
        val url = pkce.authorizeUrl()
        errorMessage = null
        statusMessage = "Continue sign-in in your browser…"
        signingIn = true
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        runCatching {
            activityContext.startActivity(intent)
        }.onFailure { failure ->
            tokenStore.clearPendingOAuth()
            signingIn = false
            statusMessage = null
            errorMessage = "Could not open browser for LastingTales sign-in: ${failure.message ?: "No browser available"}"
        }
    }

    fun cancelSignIn() {
        tokenStore.clearPendingOAuth()
        signingIn = false
        statusMessage = "Sign-in cancelled."
    }

    fun handleAuthCallback(uri: Uri) {
        if (uri.scheme != "yedu" || uri.host != "lastingtales") return
        openSettingsTick++
        val pending = tokenStore.consumePendingOAuth()
        if (pending == null) {
            signingIn = false
            statusMessage = null
            errorMessage = "Sign-in expired or no active sign-in request. Try again."
            return
        }
        val outcome = parseLtCallbackParams(
            code = uri.getQueryParameter("code"),
            state = uri.getQueryParameter("state"),
            error = uri.getQueryParameter("error"),
            errorDescription = uri.getQueryParameter("error_description"),
            expectedState = pending.state,
        )
        when (outcome) {
            LtCallbackOutcome.Denied -> {
                signingIn = false
                statusMessage = null
                errorMessage = "LastingTales wasn't connected."
            }
            LtCallbackOutcome.StateMismatch -> {
                signingIn = false
                statusMessage = null
                errorMessage = "Sign-in verification failed (state mismatch). Try again."
            }
            is LtCallbackOutcome.Error -> {
                signingIn = false
                statusMessage = null
                errorMessage = outcome.message
            }
            is LtCallbackOutcome.Code -> {
                signingIn = true
                errorMessage = null
                statusMessage = "Completing LastingTales sign-in…"
                scope.launch {
                    val res = withContext(Dispatchers.IO) {
                        tokenManager.completeSignIn(outcome.code, pending.codeVerifier)
                    }
                    signingIn = false
                    res.fold(
                        onSuccess = {
                            connected = true
                            errorMessage = null
                            statusMessage = "Connected to LastingTales."
                            if (!snapshot.isRateLimitedNow) refreshJourneys()
                        },
                        onFailure = { ex ->
                            statusMessage = null
                            errorMessage = ex.message ?: "Could not complete LastingTales sign-in."
                        },
                    )
                }
            }
        }
    }

    fun disconnect() {
        tokenStore.clearPendingOAuth()
        signingIn = false
        scope.launch {
            val res = withContext(Dispatchers.IO) { tokenManager.disconnect() }
            connected = false
            res.fold(
                onSuccess = {
                    errorMessage = null
                    statusMessage = "Disconnected from LastingTales."
                },
                onFailure = { ex ->
                    errorMessage = ex.message ?: "Could not clear stored LastingTales token."
                },
            )
        }
    }

    // -------------------------------------------------------------------------
    // Settings (synced across devices via LAN / Dropbox)
    // -------------------------------------------------------------------------

    fun setPostMode(mode: LtPostMode) {
        if (snapshot.postMode == mode) return
        val now = System.currentTimeMillis()
        val updatedSync = snapshot.sync.copy(
            postMode = mode.wire,
            fetchJourneysOnStart = snapshot.sync.fetchJourneysOnStart ?: false,
            settingsUpdatedAt = now,
        )
        persistSyncChange(updatedSync)
    }

    fun setFetchJourneysOnStart(enabled: Boolean) {
        if (snapshot.fetchJourneysOnStart == enabled) return
        val now = System.currentTimeMillis()
        val updatedSync = snapshot.sync.copy(
            postMode = snapshot.sync.postMode ?: LtPostMode.Manual.wire,
            fetchJourneysOnStart = enabled,
            settingsUpdatedAt = now,
        )
        persistSyncChange(updatedSync)
    }

    // -------------------------------------------------------------------------
    // Journeys, Search, Progress, Finish, Edit Counts, Suggest
    // -------------------------------------------------------------------------

    fun refreshJourneys() {
        if (!connected || busyJourneys || snapshot.isRateLimitedNow) return
        busyJourneys = true
        errorMessage = null
        scope.launch {
            val res = withContext(Dispatchers.IO) { client.listJourneys() }
            busyJourneys = false
            when (res) {
                is LtResult.Ok -> {
                    noteSuccess()
                    val list = res.value
                    val updatedLinks = LinkedHashMap(snapshot.sync.links)
                    var linksChanged = false
                    for ((bid, link) in updatedLinks.entries.toList()) {
                        val matched = if (link.journeyId != null) {
                            list.firstOrNull { it.journeyId == link.journeyId }
                        } else if (link.mediaId.isNotEmpty()) {
                            list.firstOrNull { it.mediaId == link.mediaId }
                        } else null
                        if (matched != null) {
                            updatedLinks[bid] = link.applyingJourney(matched)
                            linksChanged = true
                        }
                    }
                    val nextCache = snapshot.cache.copy(journeys = list)
                    val nextSync = if (linksChanged) snapshot.sync.copy(links = updatedLinks) else snapshot.sync
                    snapshot = LtStoreSnapshot(nextSync, nextCache)
                    withContext(Dispatchers.IO) {
                        dataStore.saveCache(nextCache)
                        if (linksChanged) dataStore.saveSync(nextSync)
                    }
                    if (linksChanged) notifySyncedChange()
                    errorMessage = null
                }
                is LtResult.Err -> {
                    handleApiError(res.error)
                    errorMessage = res.error.userMessage()
                }
            }
        }
    }

    suspend fun searchCatalogue(title: String, author: String, page: Int): LtResult<LtSearchResponse> {
        if (snapshot.isRateLimitedNow) {
            return LtResult.Err(
                LtApiError.Remote(429, LtApiErrorCode.MonthlyLimitReached, "You've used this month's 1000 app requests."),
            )
        }
        val res = withContext(Dispatchers.IO) { client.search(title, author, page) }
        when (res) {
            is LtResult.Ok -> noteSuccess()
            is LtResult.Err -> handleApiError(res.error)
        }
        return res
    }

    fun attachExistingJourney(bookId: String, journey: LtJourney, chapterOffset: Int) {
        val link = ltLinkFromJourney(journey, chapterOffset)
        val links = LinkedHashMap(snapshot.sync.links).apply { put(bookId, link) }
        val removed = LinkedHashMap(snapshot.sync.removed).apply { remove(bookId) }
        persistSyncChange(snapshot.sync.copy(links = links, removed = removed))
    }

    suspend fun startJourney(
        bookId: String?,
        mediaId: String,
        chapterOffset: Int,
        fallbackTitle: String,
        fallbackMediaType: LtMediaType = LtMediaType.WebNovel,
    ): LtResult<Pair<LtJourney?, String>> {
        if (snapshot.isRateLimitedNow) {
            return LtResult.Err(
                LtApiError.Remote(429, LtApiErrorCode.MonthlyLimitReached, "You've used this month's 1000 app requests."),
            )
        }
        val res = withContext(Dispatchers.IO) { client.startJourney(mediaId) }
        return when (res) {
            is LtResult.Ok -> {
                noteSuccess()
                val journey = res.value
                var nextSync = snapshot.sync
                if (bookId != null) {
                    val base = nextSync.links[bookId] ?: ltLinkFromJourney(journey, chapterOffset)
                    val links = LinkedHashMap(nextSync.links).apply { put(bookId, base.applyingJourney(journey)) }
                    val removed = LinkedHashMap(nextSync.removed).apply { remove(bookId) }
                    nextSync = nextSync.copy(links = links, removed = removed)
                }
                val nextJourneys = if (snapshot.cache.journeys.any { it.journeyId == journey.journeyId }) {
                    snapshot.cache.journeys
                } else {
                    listOf(journey) + snapshot.cache.journeys
                }
                val nextCache = snapshot.cache.copy(journeys = nextJourneys)
                snapshot = LtStoreSnapshot(nextSync, nextCache)
                withContext(Dispatchers.IO) {
                    dataStore.saveCache(nextCache)
                    if (bookId != null) dataStore.saveSync(nextSync)
                }
                if (bookId != null) notifySyncedChange()
                LtResult.Ok(journey to "Journey started on LastingTales.")
            }
            is LtResult.Err -> {
                val err = res.error
                if (err is LtApiError.Remote && err.code is LtApiErrorCode.JourneyAlreadyOpen) {
                    val existingId = err.code.journeyId
                    val existingJ = snapshot.cache.journeys.firstOrNull {
                        it.journeyId == existingId || it.mediaId == mediaId
                    }
                    if (bookId != null) {
                        val link = if (existingJ != null) {
                            ltLinkFromJourney(existingJ, chapterOffset)
                        } else {
                            LanLastingTalesLinkSync(
                                mediaId = mediaId,
                                journeyId = existingId.takeIf { it.isNotEmpty() },
                                title = fallbackTitle,
                                mediaType = fallbackMediaType.apiValue,
                                chapterOffset = chapterOffset,
                                updatedAt = System.currentTimeMillis(),
                            )
                        }
                        val links = LinkedHashMap(snapshot.sync.links).apply { put(bookId, link) }
                        val removed = LinkedHashMap(snapshot.sync.removed).apply { remove(bookId) }
                        persistSyncChange(snapshot.sync.copy(links = links, removed = removed))
                    }
                    if (!busyJourneys && !snapshot.isRateLimitedNow) refreshJourneys()
                    LtResult.Ok(existingJ to "Connected to your existing open journey on LastingTales.")
                } else {
                    handleApiError(err)
                    LtResult.Err(err)
                }
            }
        }
    }

    suspend fun postProgress(
        bookId: String,
        journeyId: String,
        progress: Int,
        comment: String?,
        automatic: Boolean = false,
    ): LtResult<String> {
        if (snapshot.isRateLimitedNow) {
            return LtResult.Err(
                LtApiError.Remote(429, LtApiErrorCode.MonthlyLimitReached, "You've used this month's 1000 app requests."),
            )
        }
        if (automatic && SystemClock.elapsedRealtime() < backoffUntilElapsedMs) {
            return LtResult.Err(
                LtApiError.Remote(500, LtApiErrorCode.ServerError, "LastingTales had a server error; waiting before retrying."),
            )
        }
        val res = withContext(Dispatchers.IO) { client.postProgress(journeyId, progress, comment) }
        return when (res) {
            is LtResult.Ok -> {
                noteSuccess()
                val links = LinkedHashMap(snapshot.sync.links)
                links[bookId]?.let { existing ->
                    links[bookId] = existing.copy(
                        lastPostedProgress = progress,
                        updatedAt = System.currentTimeMillis(),
                    )
                }
                val journeys = snapshot.cache.journeys.map { j ->
                    if (j.journeyId == journeyId) j.copy(progress = progress) else j
                }
                val nextSync = snapshot.sync.copy(links = links)
                val nextCache = snapshot.cache.copy(journeys = journeys)
                snapshot = LtStoreSnapshot(nextSync, nextCache)
                withContext(Dispatchers.IO) {
                    dataStore.saveSync(nextSync)
                    dataStore.saveCache(nextCache)
                }
                notifySyncedChange()
                val msg = "Posted chapter $progress to LastingTales."
                statusMessage = msg
                LtResult.Ok(msg)
            }
            is LtResult.Err -> {
                val err = res.error
                if (err is LtApiError.Remote && err.code is LtApiErrorCode.JourneyNotOpen) {
                    // Finished and dropped journeys are managed on LastingTales only:
                    // unlink it here and show LastingTales' own message as it is.
                    clearJourneyIdLocal(journeyId)
                    if (!automatic) errorMessage = err.userMessage()
                    LtResult.Err(err)
                } else {
                    handleApiError(err)
                    if (!automatic) errorMessage = err.userMessage()
                    LtResult.Err(err)
                }
            }
        }
    }

    suspend fun finishJourney(
        bookId: String?,
        journeyId: String,
        titleFallback: String,
        request: LtFinishJourneyRequest,
    ): LtResult<String> {
        if (snapshot.isRateLimitedNow) {
            return LtResult.Err(
                LtApiError.Remote(429, LtApiErrorCode.MonthlyLimitReached, "You've used this month's 1000 app requests."),
            )
        }
        val res = withContext(Dispatchers.IO) { client.finishJourney(journeyId, request) }
        return when (res) {
            is LtResult.Ok -> {
                noteSuccess()
                val title = bookId?.let { snapshot.sync.links[it]?.title }
                    ?: snapshot.cache.journeys.firstOrNull { it.journeyId == journeyId }?.title
                    ?: titleFallback.ifBlank { "Journey" }
                val links = LinkedHashMap(snapshot.sync.links)
                var linksChanged = false
                for ((bid, link) in links.entries.toList()) {
                    if (link.journeyId == journeyId) {
                        links[bid] = link.copy(
                            journeyId = null,
                            lastPostedProgress = request.progress ?: link.lastPostedProgress,
                            updatedAt = System.currentTimeMillis(),
                        )
                        linksChanged = true
                    }
                }
                val nextJourneys = snapshot.cache.journeys.filterNot { it.journeyId == journeyId }
                val nextSync = if (linksChanged) snapshot.sync.copy(links = links) else snapshot.sync
                val nextCache = snapshot.cache.copy(journeys = nextJourneys)
                snapshot = LtStoreSnapshot(nextSync, nextCache)
                withContext(Dispatchers.IO) {
                    dataStore.saveCache(nextCache)
                    if (linksChanged) dataStore.saveSync(nextSync)
                }
                if (linksChanged) notifySyncedChange()
                val msg = "Marked \"$title\" as finished on LastingTales."
                statusMessage = msg
                errorMessage = null
                LtResult.Ok(msg)
            }
            is LtResult.Err -> {
                val err = res.error
                if (err is LtApiError.Remote && err.code is LtApiErrorCode.JourneyNotOpen) {
                    clearJourneyIdLocal(journeyId)
                    refreshJourneys()
                } else {
                    handleApiError(err)
                }
                errorMessage = err.userMessage()
                LtResult.Err(err)
            }
        }
    }

    suspend fun patchJourney(
        bookId: String?,
        journeyId: String,
        patch: LtPatchJourneyRequest,
    ): LtResult<LtJourney> {
        if (snapshot.isRateLimitedNow) {
            return LtResult.Err(
                LtApiError.Remote(429, LtApiErrorCode.MonthlyLimitReached, "You've used this month's 1000 app requests."),
            )
        }
        val res = withContext(Dispatchers.IO) { client.patchJourney(journeyId, patch) }
        return when (res) {
            is LtResult.Ok -> {
                noteSuccess()
                val updated = res.value
                val links = LinkedHashMap(snapshot.sync.links)
                var linksChanged = false
                if (bookId != null && links.containsKey(bookId)) {
                    links[bookId] = links.getValue(bookId).applyingJourney(updated)
                    linksChanged = true
                }
                val journeys = snapshot.cache.journeys.map { j ->
                    if (j.journeyId == journeyId) updated else j
                }
                val nextSync = if (linksChanged) snapshot.sync.copy(links = links) else snapshot.sync
                val nextCache = snapshot.cache.copy(journeys = journeys)
                snapshot = LtStoreSnapshot(nextSync, nextCache)
                withContext(Dispatchers.IO) {
                    dataStore.saveCache(nextCache)
                    if (linksChanged) dataStore.saveSync(nextSync)
                }
                if (linksChanged) notifySyncedChange()
                LtResult.Ok(updated)
            }
            is LtResult.Err -> {
                val err = res.error
                if (err is LtApiError.Remote && err.code is LtApiErrorCode.JourneyNotOpen) {
                    clearJourneyIdLocal(journeyId)
                } else {
                    handleApiError(err)
                }
                LtResult.Err(err)
            }
        }
    }

    suspend fun suggestTitle(bookId: String?, request: LtSuggestionRequest): LtResult<LtSuggestionResponse> {
        if (snapshot.isRateLimitedNow) {
            return LtResult.Err(
                LtApiError.Remote(429, LtApiErrorCode.MonthlyLimitReached, "You've used this month's 1000 app requests."),
            )
        }
        val res = withContext(Dispatchers.IO) { client.suggestTitle(request) }
        return when (res) {
            is LtResult.Ok -> {
                noteSuccess()
                val resp = res.value
                if (bookId != null) {
                    val existing = snapshot.sync.links[bookId] ?: LanLastingTalesLinkSync(
                        mediaId = "",
                        title = request.name.trim(),
                        mediaType = request.mediaType.apiValue,
                    )
                    val updated = existing.copy(
                        pendingSuggestionId = resp.id,
                        title = existing.title.ifEmpty { request.name.trim() },
                        updatedAt = System.currentTimeMillis(),
                    )
                    val links = LinkedHashMap(snapshot.sync.links).apply { put(bookId, updated) }
                    val removed = LinkedHashMap(snapshot.sync.removed).apply { remove(bookId) }
                    persistSyncChange(snapshot.sync.copy(links = links, removed = removed))
                }
                LtResult.Ok(resp)
            }
            is LtResult.Err -> {
                handleApiError(res.error)
                LtResult.Err(res.error)
            }
        }
    }

    // -------------------------------------------------------------------------
    // Local link mutations: calibrate, unlink, rekey
    // -------------------------------------------------------------------------

    fun calibrateChapter(bookId: String, spine: Int, chapter: Int) {
        val link = snapshot.sync.links[bookId] ?: return
        val links = LinkedHashMap(snapshot.sync.links).apply { put(bookId, link.calibrated(spine, chapter)) }
        persistSyncChange(snapshot.sync.copy(links = links))
    }

    fun resetChapterOffset(bookId: String, defaultOffset: Int) {
        val link = snapshot.sync.links[bookId] ?: return
        val links = LinkedHashMap(snapshot.sync.links).apply {
            put(bookId, link.copy(chapterOffset = defaultOffset, updatedAt = System.currentTimeMillis()))
        }
        persistSyncChange(snapshot.sync.copy(links = links))
    }

    fun unlinkBook(bookId: String) {
        if (!snapshot.sync.links.containsKey(bookId)) return
        val links = LinkedHashMap(snapshot.sync.links).apply { remove(bookId) }
        val removed = LinkedHashMap(snapshot.sync.removed).apply { put(bookId, System.currentTimeMillis()) }
        persistSyncChange(snapshot.sync.copy(links = links, removed = removed))
    }

    fun rekeyBook(oldBookId: String, newBookId: String) {
        if (oldBookId == newBookId) return
        val link = snapshot.sync.links[oldBookId] ?: return
        val links = LinkedHashMap(snapshot.sync.links).apply {
            remove(oldBookId)
            put(newBookId, link.copy(updatedAt = System.currentTimeMillis()))
        }
        val removed = LinkedHashMap(snapshot.sync.removed).apply { remove(newBookId) }
        persistSyncChange(snapshot.sync.copy(links = links, removed = removed))
    }

    // -------------------------------------------------------------------------
    // Automatic reader progress posting hooks
    // -------------------------------------------------------------------------

    fun onReaderChapterChanged(bookId: String, spine: Int) {
        if (snapshot.postMode == LtPostMode.OnChapterFinish) {
            tryAutoPost(bookId, spine)
        }
    }

    fun onReaderClosed(bookId: String, spine: Int) {
        if (snapshot.postMode == LtPostMode.OnBookClose) {
            tryAutoPost(bookId, spine)
        }
    }

    private fun tryAutoPost(bookId: String, spine: Int) {
        if (!connected || snapshot.isRateLimitedNow) return
        val link = snapshot.sync.links[bookId] ?: return
        val journeyId = link.journeyId ?: return
        val chapter = link.chapterForSpine(spine)
        if (link.lastPostedProgress == chapter) return
        scope.launch {
            try {
                postProgress(bookId, journeyId, chapter, comment = null, automatic = true)
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                // Silent failure for background auto-posts; manual UI shows errors.
            }
        }
    }

    // -------------------------------------------------------------------------
    // Book metadata, cover preparation, and search thumbnails
    // -------------------------------------------------------------------------

    suspend fun prepareBook(book: ImportedBook): Pair<LtBookMetadata, Result<LtPreparedCover>?> =
        withContext(Dispatchers.IO) {
            val totalChars = library.shelfSummaries[book.id]?.totalCharacters?.toLong()
            val meta = readLtBookMetadata(book, totalChars)
            val cover = extractLtBookCoverBytes(book)?.let { prepareLtCover(it) }
            meta to cover
        }

    suspend fun prepareCoverUri(uri: Uri): Result<LtPreparedCover> = withContext(Dispatchers.IO) {
        runCatching {
            val bytes = appContext.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                ?: throw IllegalStateException("Could not open selected image.")
            prepareLtCover(bytes).getOrThrow()
        }
    }

    suspend fun fetchCoverThumb(url: String): ImageBitmap? = withContext(Dispatchers.IO) {
        fetchLtCoverThumbnail(url)
    }

    // -------------------------------------------------------------------------
    // Internal helpers
    // -------------------------------------------------------------------------

    private fun noteSuccess() {
        consecutive500s = 0
        backoffUntilElapsedMs = 0L
    }

    private fun handleApiError(err: LtApiError) {
        when {
            err.isSessionEnded -> {
                connected = false
                statusMessage = null
                errorMessage = err.userMessage()
            }
            err is LtApiError.Remote && err.code is LtApiErrorCode.MonthlyLimitReached -> {
                val nextCache = snapshot.cache.copy(rateLimitedUtcYm = currentUtcYearMonth())
                snapshot = snapshot.copy(cache = nextCache)
                scope.launch(Dispatchers.IO) { dataStore.saveCache(nextCache) }
            }
            err is LtApiError.Remote && err.code is LtApiErrorCode.ServerError -> {
                consecutive500s = (consecutive500s + 1).coerceAtMost(6)
                val secs = (5L shl consecutive500s).coerceAtMost(300L)
                backoffUntilElapsedMs = SystemClock.elapsedRealtime() + secs * 1000L
            }
        }
    }

    private fun clearJourneyIdLocal(journeyId: String) {
        val links = LinkedHashMap(snapshot.sync.links)
        var linksChanged = false
        for ((bid, link) in links.entries.toList()) {
            if (link.journeyId == journeyId) {
                links[bid] = link.copy(journeyId = null, updatedAt = System.currentTimeMillis())
                linksChanged = true
            }
        }
        val journeys = snapshot.cache.journeys.filterNot { it.journeyId == journeyId }
        val nextSync = if (linksChanged) snapshot.sync.copy(links = links) else snapshot.sync
        val nextCache = snapshot.cache.copy(journeys = journeys)
        snapshot = LtStoreSnapshot(nextSync, nextCache)
        scope.launch(Dispatchers.IO) {
            dataStore.saveCache(nextCache)
            if (linksChanged) dataStore.saveSync(nextSync)
        }
        if (linksChanged) notifySyncedChange()
    }

    private fun persistSyncChange(nextSync: LanLastingTalesSync) {
        snapshot = snapshot.copy(sync = nextSync)
        scope.launch(Dispatchers.IO) {
            dataStore.saveSync(nextSync)
        }
        notifySyncedChange()
    }

    private fun notifySyncedChange() {
        library.touchSyncSettingTs("lastingtales")
        library.dropbox.notifyLocalChange()
    }
}
