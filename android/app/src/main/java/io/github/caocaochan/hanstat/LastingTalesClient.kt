package io.github.caocaochan.hanstat

import android.os.SystemClock
import android.util.Base64
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import org.json.JSONObject

internal const val LastingTalesSiteUrl = "https://lastingtales.vercel.app"
internal const val LastingTalesIntegrationUrl = "https://lastingtales.vercel.app/integration"
internal const val LastingTalesApiBase = "https://lastingtales.vercel.app/api/v1"
internal const val LastingTalesAuthorizeUrl = "https://jzcxypvivkjmlzkjswwl.supabase.co/auth/v1/oauth/authorize"
internal const val LastingTalesTokenUrl = "https://jzcxypvivkjmlzkjswwl.supabase.co/auth/v1/oauth/token"

internal const val LastingTalesClientId = "448adc7e-6f03-4c2e-a93d-09cb2522c3cf"
internal const val LastingTalesRedirectUri = "yedu://lastingtales/callback"

internal const val LtMaxProgress = 100_000
internal const val LtMaxCommentChars = 5_000
internal const val LtMaxReviewChars = 10_000
internal const val LtMaxFinishBodyBytes = 64 * 1024
internal const val LtMaxTitleChars = 300
internal const val LtMaxAuthorChars = 200
internal const val LtMaxCountValue = Int.MAX_VALUE
internal const val LtMaxCoverBytes = 256_000
internal const val LtMaxCoverSidePx = 4_000
internal const val LtMaxMultipartBytes = 300_000

/** Supported written language codes for `POST /api/v1/suggestions`. */
internal val LtSuggestionLanguages: List<Pair<String, String>> = listOf(
    "zh-Hans" to "Simplified Chinese (zh-Hans)",
    "zh-Hant" to "Traditional Chinese (zh-Hant)",
    "ko" to "Korean (ko)",
    "en" to "English (en)",
)

/** Supported region codes for `POST /api/v1/suggestions`. */
internal val LtSuggestionRegions: List<Pair<String, String>> = listOf(
    "" to "Not specified",
    "CN" to "China (CN)",
    "TW" to "Taiwan (TW)",
    "HK" to "Hong Kong (HK)",
    "KR" to "South Korea (KR)",
    "US" to "United States (US)",
    "GB" to "United Kingdom (GB)",
)

internal enum class LtMediaType(val apiValue: String, val label: String) {
    Book("book", "Book"),
    WebNovel("web_novel", "Web novel");

    companion object {
        fun fromApi(raw: String?): LtMediaType = when (raw?.trim()) {
            "book" -> Book
            else -> WebNovel
        }
    }
}

internal enum class LtJourneyStatus(val apiValue: String, val label: String) {
    InProgress("in_progress", "In progress"),
    Paused("paused", "Paused");

    companion object {
        fun fromApi(raw: String?): LtJourneyStatus = when (raw?.trim()) {
            "paused" -> Paused
            else -> InProgress
        }
    }
}

internal enum class LtPostMode(val wire: String, val label: String, val description: String) {
    Manual(
        wire = "manual",
        label = "Manual only",
        description = "Only posts when you tap Post Progress inside a book's LastingTales screen. Uses zero quota automatically.",
    ),
    OnBookClose(
        wire = "on_book_close",
        label = "On reader close",
        description = "Posts once when you close the reader if your chapter changed — combines a whole reading session into 1 request.",
    ),
    OnChapterFinish(
        wire = "on_chapter_finish",
        label = "On chapter change",
        description = "Posts each time you move to a new chapter in a linked book. Uses 1 of your 1,000 monthly requests per chapter.",
    );

    companion object {
        fun fromWire(raw: String?): LtPostMode = when (raw?.trim()) {
            "on_book_close" -> OnBookClose
            "on_chapter_finish" -> OnChapterFinish
            else -> Manual
        }
    }
}

internal data class LtSearchResult(
    val mediaId: String,
    val title: String,
    val mediaType: LtMediaType,
    val author: String?,
    val characterCount: Int?,
    val mainChapterCount: Int?,
    val extraChapterCount: Int?,
    val cover: String?,
)

internal data class LtSearchResponse(
    val results: List<LtSearchResult>,
    val page: Int,
    val totalResults: Int,
)

internal data class LtJourney(
    val journeyId: String,
    val mediaId: String,
    val title: String,
    val mediaType: LtMediaType,
    val status: LtJourneyStatus,
    val startedOn: String,
    val progress: Int?,
    val total: Int?,
    val characterCount: Int? = null,
    val mainChapterCount: Int? = null,
    val extraChapterCount: Int? = null,
) {
    fun toJson(): JSONObject = JSONObject()
        .put("journeyId", journeyId)
        .put("mediaId", mediaId)
        .put("title", title)
        .put("mediaType", mediaType.apiValue)
        .put("status", status.apiValue)
        .put("startedOn", startedOn)
        .apply {
            if (progress != null) put("progress", progress)
            if (total != null) put("total", total)
            if (characterCount != null) put("characterCount", characterCount)
            if (mainChapterCount != null) put("mainChapterCount", mainChapterCount)
            if (extraChapterCount != null) put("extraChapterCount", extraChapterCount)
        }

    companion object {
        fun fromJson(obj: JSONObject): LtJourney = LtJourney(
            journeyId = obj.getString("journeyId"),
            mediaId = obj.getString("mediaId"),
            title = obj.getString("title"),
            mediaType = LtMediaType.fromApi(obj.optString("mediaType")),
            status = LtJourneyStatus.fromApi(obj.optString("status")),
            startedOn = obj.optString("startedOn"),
            progress = obj.optNullableNonNegInt("progress"),
            total = obj.optNullableNonNegInt("total"),
            characterCount = obj.optNullableNonNegInt("characterCount"),
            mainChapterCount = obj.optNullableNonNegInt("mainChapterCount"),
            extraChapterCount = obj.optNullableNonNegInt("extraChapterCount"),
        )
    }
}

internal sealed class LtPatchField<out T> {
    data object Unchanged : LtPatchField<Nothing>()
    data object Clear : LtPatchField<Nothing>()
    data class Set<T>(val value: T) : LtPatchField<T>()
}

internal data class LtPatchJourneyRequest(
    val characterCount: LtPatchField<Int> = LtPatchField.Unchanged,
    val mainChapterCount: LtPatchField<Int> = LtPatchField.Unchanged,
    val extraChapterCount: LtPatchField<Int> = LtPatchField.Unchanged,
) {
    val isEmpty: Boolean
        get() = characterCount is LtPatchField.Unchanged &&
            mainChapterCount is LtPatchField.Unchanged &&
            extraChapterCount is LtPatchField.Unchanged
}

internal data class LtFinishJourneyRequest(
    val progress: Int? = null,
    val comment: String? = null,
    val ratingHalfStars: Int? = null,
    val review: String? = null,
)

internal data class LtPreparedCover(
    val bytes: ByteArray,
    val filename: String = "cover.jpg",
    val contentType: String = "image/jpeg",
    val width: Int,
    val height: Int,
) {
    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is LtPreparedCover) return false
        return filename == other.filename &&
            contentType == other.contentType &&
            width == other.width &&
            height == other.height &&
            bytes.contentEquals(other.bytes)
    }

    override fun hashCode(): Int {
        var r = bytes.contentHashCode()
        r = 31 * r + filename.hashCode()
        r = 31 * r + contentType.hashCode()
        r = 31 * r + width
        r = 31 * r + height
        return r
    }
}

internal data class LtSuggestionRequest(
    val mediaType: LtMediaType,
    val name: String,
    val language: String,
    val author: String? = null,
    val region: String? = null,
    val characterCount: Int? = null,
    val mainChapterCount: Int? = null,
    val extraChapterCount: Int? = null,
    val cover: LtPreparedCover? = null,
)

internal data class LtSuggestionResponse(
    val id: String,
    val status: String,
    val imageAdded: Boolean? = null,
    val imageError: String? = null,
)

internal data class LtProgressResponse(
    val eventId: String,
)

internal sealed class LtAuthFailure {
    data object NotConnected : LtAuthFailure()
    data object SessionEnded : LtAuthFailure()
    data class Transient(val message: String) : LtAuthFailure()

    fun userMessage(): String = when (this) {
        NotConnected -> "Connect your LastingTales account first."
        SessionEnded -> "Your LastingTales connection has ended. Connect again."
        is Transient -> message
    }
}

internal sealed class LtApiErrorCode {
    data object Unauthorized : LtApiErrorCode()
    data object JourneyNotFound : LtApiErrorCode()
    data object MediaNotFound : LtApiErrorCode()
    data object JourneyNotOpen : LtApiErrorCode()
    data class ProgressAboveTotal(val total: Int?) : LtApiErrorCode()
    data class CountBelowProgress(val progress: Int?) : LtApiErrorCode()
    data class JourneyAlreadyOpen(val journeyId: String) : LtApiErrorCode()
    data object PendingLimitReached : LtApiErrorCode()
    data object InvalidRequest : LtApiErrorCode()
    data object MonthlyLimitReached : LtApiErrorCode()
    data object ServerError : LtApiErrorCode()
    data class Unknown(val code: String) : LtApiErrorCode()
}

internal sealed class LtApiError {
    data class Auth(val failure: LtAuthFailure) : LtApiError()
    data class Remote(val status: Int, val code: LtApiErrorCode, val message: String) : LtApiError()
    data class Network(val message: String) : LtApiError()
    data class Validation(val message: String) : LtApiError()

    fun userMessage(): String = when (this) {
        is Auth -> failure.userMessage()
        is Remote -> message
        is Network -> message
        is Validation -> message
    }

    val isSessionEnded: Boolean
        get() = this is Auth && failure is LtAuthFailure.SessionEnded
}

internal sealed class LtResult<out T> {
    data class Ok<T>(val value: T) : LtResult<T>()
    data class Err(val error: LtApiError) : LtResult<Nothing>()
}

internal class LtPkcePair(
    val codeVerifier: String,
    val codeChallenge: String,
    val state: String,
) {
    override fun toString(): String =
        "LtPkcePair(codeVerifier=<redacted>, codeChallenge=<redacted>, state=<redacted>)"

    fun authorizeUrl(
        clientId: String = LastingTalesClientId,
        redirectUri: String = LastingTalesRedirectUri,
    ): String = buildString {
        append(LastingTalesAuthorizeUrl)
        append("?response_type=code")
        append("&client_id=").append(ltEncodeQueryComponent(clientId))
        append("&redirect_uri=").append(ltEncodeQueryComponent(redirectUri))
        append("&state=").append(ltEncodeQueryComponent(state))
        append("&code_challenge=").append(ltEncodeQueryComponent(codeChallenge))
        append("&code_challenge_method=S256")
    }

    companion object {
        fun generate(): LtPkcePair {
            val rng = SecureRandom()
            val verifierRaw = ByteArray(32).also { rng.nextBytes(it) }
            val stateRaw = ByteArray(24).also { rng.nextBytes(it) }
            val verifier = ltBase64UrlNoPad(verifierRaw)
            val challenge = challengeFor(verifier)
            val state = ltBase64UrlNoPad(stateRaw)
            return LtPkcePair(verifier, challenge, state)
        }

        fun challengeFor(verifier: String): String {
            val digest = MessageDigest.getInstance("SHA-256")
                .digest(verifier.toByteArray(Charsets.US_ASCII))
            return ltBase64UrlNoPad(digest)
        }
    }
}

internal fun ltBase64UrlNoPad(bytes: ByteArray): String =
    Base64.encodeToString(bytes, Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING)

/** RFC 3986 percent-encoding leaving only unreserved characters (`A-Z a-z 0-9 - . _ ~`). */
internal fun ltEncodeQueryComponent(value: String): String {
    val bytes = value.toByteArray(Charsets.UTF_8)
    val sb = StringBuilder(bytes.size)
    val hex = "0123456789ABCDEF"
    for (b in bytes) {
        val u = b.toInt() and 0xFF
        val unreserved = (u in 'A'.code..'Z'.code) ||
            (u in 'a'.code..'z'.code) ||
            (u in '0'.code..'9'.code) ||
            u == '-'.code || u == '.'.code || u == '_'.code || u == '~'.code
        if (unreserved) {
            sb.append(u.toChar())
        } else {
            sb.append('%').append(hex[u ushr 4]).append(hex[u and 0x0F])
        }
    }
    return sb.toString()
}

internal fun ltConstantTimeEquals(expected: String, actual: String): Boolean {
    val a = expected.toByteArray(Charsets.UTF_8)
    val b = actual.toByteArray(Charsets.UTF_8)
    return MessageDigest.isEqual(a, b)
}

internal sealed class LtCallbackOutcome {
    data class Code(val code: String) : LtCallbackOutcome()
    data object Denied : LtCallbackOutcome()
    data object StateMismatch : LtCallbackOutcome()
    data class Error(val message: String) : LtCallbackOutcome()
}

internal fun parseLtCallbackParams(
    code: String?,
    state: String?,
    error: String?,
    errorDescription: String?,
    expectedState: String,
): LtCallbackOutcome {
    if (state != null && !ltConstantTimeEquals(expectedState, state)) {
        return LtCallbackOutcome.StateMismatch
    }
    if (!error.isNullOrBlank()) {
        if (error == "access_denied") return LtCallbackOutcome.Denied
        val desc = errorDescription?.trim()?.takeIf { it.isNotEmpty() }
            ?: "Sign-in failed ($error)."
        return LtCallbackOutcome.Error(desc)
    }
    if (state == null || !ltConstantTimeEquals(expectedState, state)) {
        return LtCallbackOutcome.StateMismatch
    }
    val trimmedCode = code?.trim().orEmpty()
    if (trimmedCode.isEmpty()) {
        return LtCallbackOutcome.Error("Missing authorization code in callback.")
    }
    return LtCallbackOutcome.Code(trimmedCode)
}

internal class LtTokenResponse(
    val accessToken: String,
    val refreshToken: String,
    val expiresInSec: Long,
) {
    override fun toString(): String =
        "LtTokenResponse(accessToken=<redacted>, refreshToken=<redacted>, expiresInSec=$expiresInSec)"
}

internal sealed class LtTokenError {
    data object InvalidGrant : LtTokenError()
    data class Transient(val message: String) : LtTokenError()
}

internal sealed class LtTokenResult {
    data class Ok(val response: LtTokenResponse) : LtTokenResult()
    data class Err(val error: LtTokenError) : LtTokenResult()
}

internal interface LtTokenStore {
    fun loadRefreshToken(): String?
    fun saveRefreshToken(refreshToken: String)
    fun clearRefreshToken()
}

internal interface LtTokenEndpoint {
    fun exchangeCode(code: String, codeVerifier: String): LtTokenResult
    fun refresh(refreshToken: String): LtTokenResult
}

internal data class LtHttpRequest(
    val method: String,
    val url: String,
    val authHeader: String,
    val contentType: String?,
    val body: ByteArray,
)

internal data class LtHttpResponse(
    val status: Int,
    val body: String,
)

internal interface LtHttpTransport {
    fun send(request: LtHttpRequest): LtHttpResponse
}

internal class LiveLtTokenEndpoint(
    private val tokenUrl: String = LastingTalesTokenUrl,
    private val clientId: String = LastingTalesClientId,
    private val redirectUri: String = LastingTalesRedirectUri,
) : LtTokenEndpoint {
    override fun exchangeCode(code: String, codeVerifier: String): LtTokenResult {
        val body = buildString {
            append("grant_type=authorization_code")
            append("&code=").append(ltEncodeQueryComponent(code))
            append("&redirect_uri=").append(ltEncodeQueryComponent(redirectUri))
            append("&client_id=").append(ltEncodeQueryComponent(clientId))
            append("&code_verifier=").append(ltEncodeQueryComponent(codeVerifier))
        }
        return postForm(body)
    }

    override fun refresh(refreshToken: String): LtTokenResult {
        val body = buildString {
            append("grant_type=refresh_token")
            append("&refresh_token=").append(ltEncodeQueryComponent(refreshToken))
            append("&client_id=").append(ltEncodeQueryComponent(clientId))
        }
        return postForm(body)
    }

    private fun postForm(formBody: String): LtTokenResult {
        val bytes = formBody.toByteArray(Charsets.UTF_8)
        val conn = try {
            (URL(tokenUrl).openConnection() as HttpURLConnection).apply {
                requestMethod = "POST"
                connectTimeout = 15_000
                readTimeout = 30_000
                doInput = true
                doOutput = true
                setRequestProperty("Content-Type", "application/x-www-form-urlencoded")
                setRequestProperty("Accept", "application/json")
                setFixedLengthStreamingMode(bytes.size)
            }
        } catch (e: Exception) {
            return LtTokenResult.Err(LtTokenError.Transient("Could not reach LastingTales auth: ${e.message ?: "network error"}"))
        }
        return try {
            conn.outputStream.use { it.write(bytes) }
            val status = conn.responseCode
            val text = readBoundedUtf8(if (status in 200..299) conn.inputStream else conn.errorStream)
            if (status in 200..299) {
                val json = runCatching { JSONObject(text) }.getOrNull()
                    ?: return LtTokenResult.Err(LtTokenError.Transient("Unexpected response from LastingTales auth."))
                val access = json.optString("access_token").trim()
                val refresh = json.optString("refresh_token").trim()
                val expiresIn = json.optLong("expires_in", 3600L).coerceAtLeast(60L)
                if (access.isEmpty() || refresh.isEmpty()) {
                    return LtTokenResult.Err(LtTokenError.Transient("Incomplete token response from LastingTales auth."))
                }
                LtTokenResult.Ok(LtTokenResponse(access, refresh, expiresIn))
            } else {
                val errJson = runCatching { JSONObject(text) }.getOrNull()
                val errCode = errJson?.optString("error")?.trim().orEmpty()
                if (status == 400 || status == 401 || errCode == "invalid_grant") {
                    LtTokenResult.Err(LtTokenError.InvalidGrant)
                } else {
                    val detail = errJson?.optString("error_description")?.trim()?.takeIf { it.isNotEmpty() }
                        ?: errCode.takeIf { it.isNotEmpty() }
                        ?: "LastingTales auth returned HTTP $status."
                    LtTokenResult.Err(LtTokenError.Transient(detail))
                }
            }
        } catch (e: Exception) {
            LtTokenResult.Err(LtTokenError.Transient("Could not reach LastingTales auth: ${e.message ?: "network error"}"))
        } finally {
            conn.disconnect()
        }
    }
}

internal class LiveLtHttpTransport : LtHttpTransport {
    override fun send(request: LtHttpRequest): LtHttpResponse {
        val conn = (URL(request.url).openConnection() as HttpURLConnection).apply {
            requestMethod = request.method
            connectTimeout = 15_000
            readTimeout = 30_000
            doInput = true
            setRequestProperty("Authorization", request.authHeader)
            setRequestProperty("Accept", "application/json")
            if (request.contentType != null) {
                setRequestProperty("Content-Type", request.contentType)
            }
            if (request.method == "POST" || request.method == "PATCH") {
                doOutput = true
                setFixedLengthStreamingMode(request.body.size)
            }
        }
        try {
            if (request.method == "POST" || request.method == "PATCH") {
                conn.outputStream.use { out ->
                    if (request.body.isNotEmpty()) out.write(request.body)
                }
            }
            val status = conn.responseCode
            val stream = if (status in 200..299) conn.inputStream else conn.errorStream
            val body = readBoundedUtf8(stream)
            return LtHttpResponse(status, body)
        } finally {
            conn.disconnect()
        }
    }
}

private fun readBoundedUtf8(stream: java.io.InputStream?, maxBytes: Int = 2 * 1024 * 1024): String {
    if (stream == null) return ""
    stream.use { input ->
        val out = ByteArrayOutputStream()
        val buf = ByteArray(8192)
        var total = 0
        while (true) {
            val n = input.read(buf)
            if (n < 0) break
            total += n
            if (total > maxBytes) throw IOException("Response exceeded size limit.")
            out.write(buf, 0, n)
        }
        return String(out.toByteArray(), Charsets.UTF_8)
    }
}

/**
 * Manages in-memory access tokens and single-flight rotating refreshes.
 * Access tokens never leave memory; refresh tokens are persisted only via [LtTokenStore].
 */
internal class LastingTalesTokenManager(
    private val endpoint: LtTokenEndpoint,
    private val store: LtTokenStore,
    private val nowMs: () -> Long = { SystemClock.elapsedRealtime() },
) {
    private val lock = ReentrantLock()
    private val condition = lock.newCondition()
    private var accessToken: String? = null
    private var expiresAtMs: Long = 0L
    private var refreshing: Boolean = false
    private var generation: Long = 0L
    private var connected: Boolean = false

    fun probeStoredSession(): Boolean {
        val has = !store.loadRefreshToken().isNullOrBlank()
        lock.withLock {
            connected = has
        }
        return has
    }

    fun isConnected(): Boolean = lock.withLock { connected }

    /** Exchange an authorization code + PKCE verifier and persist the refresh token. */
    fun completeSignIn(code: String, codeVerifier: String): Result<Unit> {
        val tokens = when (val res = endpoint.exchangeCode(code, codeVerifier)) {
            is LtTokenResult.Ok -> res.response
            is LtTokenResult.Err -> return Result.failure(
                IOException(
                    when (res.error) {
                        LtTokenError.InvalidGrant -> "Sign-in code was rejected or expired. Try connecting again."
                        is LtTokenError.Transient -> res.error.message
                    },
                ),
            )
        }
        try {
            store.saveRefreshToken(tokens.refreshToken)
        } catch (e: Exception) {
            return Result.failure(IOException("Could not store LastingTales refresh token securely: ${e.message ?: "keystore error"}"))
        }
        lock.withLock {
            accessToken = tokens.accessToken
            expiresAtMs = nowMs() + tokens.expiresInSec * 1000L
            generation += 1L
            connected = true
            condition.signalAll()
        }
        return Result.success(Unit)
    }

    /** Clear stored and in-memory tokens. */
    fun disconnect(): Result<Unit> {
        val clearResult = runCatching { store.clearRefreshToken() }
        lock.withLock {
            accessToken = null
            expiresAtMs = 0L
            connected = false
            generation += 1L
            condition.signalAll()
        }
        return clearResult
    }

    internal data class ValidToken(val accessToken: String, val generation: Long)

    fun getValidToken(): Result<ValidToken> = ensureToken(minGeneration = null)

    fun refreshAfter401(failedGeneration: Long): Result<ValidToken> = ensureToken(minGeneration = failedGeneration)

    internal fun forceExpiryForTest() {
        lock.withLock {
            expiresAtMs = nowMs() - 10_000L
        }
    }

    private fun ensureToken(minGeneration: Long?): Result<ValidToken> {
        lock.withLock {
            while (true) {
                val now = nowMs()
                val genOk = minGeneration == null || generation > minGeneration
                val tok = accessToken
                if (genOk && tok != null && expiresAtMs > now + REFRESH_MARGIN_MS) {
                    return Result.success(ValidToken(tok, generation))
                }
                if (!connected) {
                    return Result.failure(LtAuthFailureException(LtAuthFailure.NotConnected))
                }
                if (refreshing) {
                    try {
                        condition.await()
                    } catch (_: InterruptedException) {
                        Thread.currentThread().interrupt()
                        return Result.failure(LtAuthFailureException(LtAuthFailure.Transient("Interrupted while refreshing session.")))
                    }
                    continue
                }
                refreshing = true
                break
            }
        }

        try {
            val stored = try {
                store.loadRefreshToken()?.trim().orEmpty()
            } catch (e: Exception) {
                return Result.failure(LtAuthFailureException(LtAuthFailure.Transient("Could not read LastingTales credentials: ${e.message ?: "keystore error"}")))
            }
            if (stored.isEmpty()) {
                lock.withLock {
                    accessToken = null
                    expiresAtMs = 0L
                    connected = false
                }
                return Result.failure(LtAuthFailureException(LtAuthFailure.NotConnected))
            }

            return when (val res = endpoint.refresh(stored)) {
                is LtTokenResult.Ok -> {
                    val tokens = res.response
                    // Save rotated refresh token immediately before releasing waiters.
                    try {
                        store.saveRefreshToken(tokens.refreshToken)
                    } catch (e: Exception) {
                        return Result.failure(LtAuthFailureException(LtAuthFailure.Transient("Could not save rotated LastingTales token: ${e.message ?: "keystore error"}")))
                    }
                    val gen = lock.withLock {
                        accessToken = tokens.accessToken
                        expiresAtMs = nowMs() + tokens.expiresInSec * 1000L
                        generation += 1L
                        connected = true
                        generation
                    }
                    Result.success(ValidToken(tokens.accessToken, gen))
                }
                is LtTokenResult.Err -> when (res.error) {
                    LtTokenError.InvalidGrant -> {
                        runCatching { store.clearRefreshToken() }
                        lock.withLock {
                            accessToken = null
                            expiresAtMs = 0L
                            connected = false
                            generation += 1L
                        }
                        Result.failure(LtAuthFailureException(LtAuthFailure.SessionEnded))
                    }
                    is LtTokenError.Transient -> {
                        Result.failure(LtAuthFailureException(LtAuthFailure.Transient(res.error.message)))
                    }
                }
            }
        } finally {
            lock.withLock {
                refreshing = false
                condition.signalAll()
            }
        }
    }

    companion object {
        private const val REFRESH_MARGIN_MS = 60_000L
    }
}

internal class LtAuthFailureException(val failure: LtAuthFailure) : IOException(failure.userMessage())

internal class LastingTalesApiClient(
    private val tokens: LastingTalesTokenManager,
    private val transport: LtHttpTransport = LiveLtHttpTransport(),
    private val baseUrl: String = LastingTalesApiBase,
) {
    private fun bearer(accessToken: String): String = "Bearer ${accessToken.trim()}"

    private fun executeOnce(
        method: String,
        path: String,
        contentType: String?,
        body: ByteArray,
        accessToken: String,
    ): LtResult<LtHttpResponse> {
        return try {
            val resp = transport.send(
                LtHttpRequest(
                    method = method,
                    url = "$baseUrl$path",
                    authHeader = bearer(accessToken),
                    contentType = contentType,
                    body = body,
                ),
            )
            LtResult.Ok(resp)
        } catch (e: Exception) {
            LtResult.Err(LtApiError.Network("Could not reach LastingTales: ${e.message ?: "network error"}"))
        }
    }

    private fun callWithAuth(
        method: String,
        path: String,
        contentType: String? = null,
        body: ByteArray = ByteArray(0),
    ): LtResult<LtHttpResponse> {
        val valid = tokens.getValidToken().getOrElse { ex ->
            val failure = (ex as? LtAuthFailureException)?.failure ?: LtAuthFailure.Transient(ex.message ?: "Auth error")
            return LtResult.Err(LtApiError.Auth(failure))
        }
        val first = when (val r = executeOnce(method, path, contentType, body, valid.accessToken)) {
            is LtResult.Ok -> r.value
            is LtResult.Err -> return r
        }
        if (first.status != 401) {
            return if (first.status in 200..299) {
                LtResult.Ok(first)
            } else {
                LtResult.Err(parseError(first.status, first.body))
            }
        }
        // On 401, refresh once and retry once.
        val refreshed = tokens.refreshAfter401(valid.generation).getOrElse { ex ->
            val failure = (ex as? LtAuthFailureException)?.failure ?: LtAuthFailure.Transient(ex.message ?: "Auth error")
            return LtResult.Err(LtApiError.Auth(failure))
        }
        val retry = when (val r = executeOnce(method, path, contentType, body, refreshed.accessToken)) {
            is LtResult.Ok -> r.value
            is LtResult.Err -> return r
        }
        return when {
            retry.status in 200..299 -> LtResult.Ok(retry)
            retry.status == 401 -> {
                tokens.disconnect()
                LtResult.Err(LtApiError.Auth(LtAuthFailure.SessionEnded))
            }
            else -> LtResult.Err(parseError(retry.status, retry.body))
        }
    }

    /** `GET /api/v1/search?title=&author=&page=` */
    fun search(title: String, author: String, page: Int): LtResult<LtSearchResponse> {
        val cleanTitle = collapseTerm(title, 100)
        val cleanAuthor = collapseTerm(author, 100)
        if (cleanTitle.isEmpty() && cleanAuthor.isEmpty()) {
            return LtResult.Err(LtApiError.Validation("Enter a search term."))
        }
        val qs = buildList {
            if (cleanTitle.isNotEmpty()) add("title=${ltEncodeQueryComponent(cleanTitle)}")
            if (cleanAuthor.isNotEmpty()) add("author=${ltEncodeQueryComponent(cleanAuthor)}")
            add("page=${page.coerceAtLeast(1)}")
        }.joinToString("&")
        val resp = when (val r = callWithAuth("GET", "/search?$qs")) {
            is LtResult.Ok -> r.value
            is LtResult.Err -> return r
        }
        return runCatching {
            val root = JSONObject(resp.body)
            val arr = root.optJSONArray("results")
            val results = buildList {
                if (arr != null) {
                    for (i in 0 until arr.length()) {
                        val o = arr.optJSONObject(i) ?: continue
                        add(
                            LtSearchResult(
                                mediaId = o.getString("mediaId"),
                                title = o.getString("title"),
                                mediaType = LtMediaType.fromApi(o.optString("mediaType")),
                                author = o.optNullableString("author"),
                                characterCount = o.optNullableNonNegInt("characterCount"),
                                mainChapterCount = o.optNullableNonNegInt("mainChapterCount"),
                                extraChapterCount = o.optNullableNonNegInt("extraChapterCount"),
                                cover = o.optNullableString("cover"),
                            ),
                        )
                    }
                }
            }
            LtResult.Ok(
                LtSearchResponse(
                    results = results,
                    page = root.optInt("page", page.coerceAtLeast(1)),
                    totalResults = root.optInt("totalResults", results.size),
                ),
            )
        }.getOrElse {
            LtResult.Err(LtApiError.Network("Unexpected search response from LastingTales."))
        }
    }

    /** `GET /api/v1/journeys` */
    fun listJourneys(): LtResult<List<LtJourney>> {
        val resp = when (val r = callWithAuth("GET", "/journeys")) {
            is LtResult.Ok -> r.value
            is LtResult.Err -> return r
        }
        return runCatching {
            val root = JSONObject(resp.body)
            val arr = root.optJSONArray("journeys")
            val list = buildList {
                if (arr != null) {
                    for (i in 0 until arr.length()) {
                        val o = arr.optJSONObject(i) ?: continue
                        add(LtJourney.fromJson(o))
                    }
                }
            }
            LtResult.Ok(list)
        }.getOrElse {
            LtResult.Err(LtApiError.Network("Unexpected journeys response from LastingTales."))
        }
    }

    /** `POST /api/v1/journeys` */
    fun startJourney(mediaId: String): LtResult<LtJourney> {
        val cleanId = mediaId.trim()
        if (cleanId.isEmpty()) {
            return LtResult.Err(LtApiError.Validation("Missing media ID."))
        }
        val body = JSONObject().put("mediaId", cleanId).toString().toByteArray(Charsets.UTF_8)
        val resp = when (val r = callWithAuth("POST", "/journeys", "application/json", body)) {
            is LtResult.Ok -> r.value
            is LtResult.Err -> return r
        }
        return runCatching {
            val j = JSONObject(resp.body).getJSONObject("journey")
            LtResult.Ok(LtJourney.fromJson(j))
        }.getOrElse {
            LtResult.Err(LtApiError.Network("Unexpected start-journey response from LastingTales."))
        }
    }

    /** `PATCH /api/v1/journeys/{id}` */
    fun patchJourney(journeyId: String, patch: LtPatchJourneyRequest): LtResult<LtJourney> {
        if (patch.isEmpty) {
            return LtResult.Err(LtApiError.Validation("Change at least one field before saving."))
        }
        fun validateCount(field: LtPatchField<Int>): String? = when (field) {
            is LtPatchField.Set -> if (field.value < 0) "Count must be a whole number from 0 to $LtMaxCountValue." else null
            else -> null
        }
        validateCount(patch.characterCount)?.let { return LtResult.Err(LtApiError.Validation(it)) }
        validateCount(patch.mainChapterCount)?.let { return LtResult.Err(LtApiError.Validation(it)) }
        validateCount(patch.extraChapterCount)?.let { return LtResult.Err(LtApiError.Validation(it)) }

        val obj = JSONObject()
        fun putField(key: String, field: LtPatchField<Int>) {
            when (field) {
                LtPatchField.Unchanged -> Unit
                LtPatchField.Clear -> obj.put(key, JSONObject.NULL)
                is LtPatchField.Set -> obj.put(key, field.value)
            }
        }
        putField("characterCount", patch.characterCount)
        putField("mainChapterCount", patch.mainChapterCount)
        putField("extraChapterCount", patch.extraChapterCount)

        val body = obj.toString().toByteArray(Charsets.UTF_8)
        val path = "/journeys/${ltEncodeQueryComponent(journeyId.trim())}"
        val resp = when (val r = callWithAuth("PATCH", path, "application/json", body)) {
            is LtResult.Ok -> r.value
            is LtResult.Err -> return r
        }
        return runCatching {
            val j = JSONObject(resp.body).getJSONObject("journey")
            LtResult.Ok(LtJourney.fromJson(j))
        }.getOrElse {
            LtResult.Err(LtApiError.Network("Unexpected update-journey response from LastingTales."))
        }
    }

    /** `POST /api/v1/journeys/{id}/progress` */
    fun postProgress(journeyId: String, progress: Int, comment: String? = null): LtResult<LtProgressResponse> {
        if (progress !in 0..LtMaxProgress) {
            return LtResult.Err(LtApiError.Validation("Progress must be between 0 and $LtMaxProgress."))
        }
        val cleanComment = comment?.trim()?.takeIf { it.isNotEmpty() }
        if (cleanComment != null && cleanComment.codePointCount(0, cleanComment.length) > LtMaxCommentChars) {
            return LtResult.Err(LtApiError.Validation("Comment must be at most $LtMaxCommentChars characters."))
        }
        val obj = JSONObject().put("progress", progress)
        if (cleanComment != null) obj.put("comment", cleanComment)
        val body = obj.toString().toByteArray(Charsets.UTF_8)
        val path = "/journeys/${ltEncodeQueryComponent(journeyId.trim())}/progress"
        val resp = when (val r = callWithAuth("POST", path, "application/json", body)) {
            is LtResult.Ok -> r.value
            is LtResult.Err -> return r
        }
        return runCatching {
            LtResult.Ok(LtProgressResponse(JSONObject(resp.body).getString("eventId")))
        }.getOrElse {
            LtResult.Err(LtApiError.Network("Unexpected progress response from LastingTales."))
        }
    }

    /** `POST /api/v1/journeys/{id}/finish` */
    fun finishJourney(journeyId: String, request: LtFinishJourneyRequest): LtResult<LtProgressResponse> {
        val cleanId = journeyId.trim()
        if (cleanId.isEmpty()) {
            return LtResult.Err(LtApiError.Validation("Missing journey ID."))
        }
        if (request.progress != null && request.progress !in 0..LtMaxProgress) {
            return LtResult.Err(LtApiError.Validation("Progress must be between 0 and $LtMaxProgress."))
        }
        val cleanComment = request.comment?.trim()?.takeIf { it.isNotEmpty() }
        if (cleanComment != null && cleanComment.codePointCount(0, cleanComment.length) > LtMaxCommentChars) {
            return LtResult.Err(LtApiError.Validation("Comment must be at most $LtMaxCommentChars characters."))
        }
        if (request.ratingHalfStars != null && request.ratingHalfStars !in 1..10) {
            return LtResult.Err(LtApiError.Validation("Rating must be between 0.5 and 5 in half-star steps."))
        }
        val cleanReview = request.review?.trim()?.takeIf { it.isNotEmpty() }
        if (cleanReview != null && cleanReview.codePointCount(0, cleanReview.length) > LtMaxReviewChars) {
            return LtResult.Err(LtApiError.Validation("Review must be at most $LtMaxReviewChars characters."))
        }

        val obj = JSONObject()
        if (request.progress != null) obj.put("progress", request.progress)
        if (cleanComment != null) obj.put("comment", cleanComment)
        if (request.ratingHalfStars != null) {
            val half = request.ratingHalfStars
            if (half % 2 == 0) obj.put("rating", half / 2) else obj.put("rating", half * 0.5)
        }
        if (cleanReview != null) obj.put("review", cleanReview)

        val body = obj.toString().toByteArray(Charsets.UTF_8)
        if (body.size > LtMaxFinishBodyBytes) {
            return LtResult.Err(LtApiError.Validation("Finish note and review together exceed the 64 KB limit."))
        }
        val path = "/journeys/${ltEncodeQueryComponent(cleanId)}/finish"
        val resp = when (val r = callWithAuth("POST", path, "application/json", body)) {
            is LtResult.Ok -> r.value
            is LtResult.Err -> return r
        }
        return runCatching {
            LtResult.Ok(LtProgressResponse(JSONObject(resp.body).getString("eventId")))
        }.getOrElse {
            LtResult.Err(LtApiError.Network("Unexpected finish-journey response from LastingTales."))
        }
    }

    /** `POST /api/v1/suggestions` (JSON without cover, `multipart/form-data` with cover). */
    fun suggestTitle(request: LtSuggestionRequest): LtResult<LtSuggestionResponse> {
        val name = request.name.trim()
        if (name.isEmpty()) {
            return LtResult.Err(LtApiError.Validation("Enter a title."))
        }
        if (name.codePointCount(0, name.length) > LtMaxTitleChars) {
            return LtResult.Err(LtApiError.Validation("Title must be at most $LtMaxTitleChars characters."))
        }
        val language = request.language.trim()
        if (LtSuggestionLanguages.none { it.first == language }) {
            return LtResult.Err(LtApiError.Validation("Choose a supported written language."))
        }
        val author = request.author?.trim()?.takeIf { it.isNotEmpty() }
        if (author != null && author.codePointCount(0, author.length) > LtMaxAuthorChars) {
            return LtResult.Err(LtApiError.Validation("Author must be at most $LtMaxAuthorChars characters."))
        }
        val region = request.region?.trim()?.takeIf { it.isNotEmpty() }
        if (region != null && LtSuggestionRegions.none { it.first.isNotEmpty() && it.first == region }) {
            return LtResult.Err(LtApiError.Validation("Choose a supported region."))
        }
        for (c in listOfNotNull(request.characterCount, request.mainChapterCount, request.extraChapterCount)) {
            if (c < 0) {
                return LtResult.Err(LtApiError.Validation("Count must be a whole number from 0 to $LtMaxCountValue."))
            }
        }

        val (contentType, body) = if (request.cover != null) {
            when (val built = buildSuggestionMultipart(request, name, language, author, region, request.cover)) {
                is LtResult.Ok -> built.value
                is LtResult.Err -> return built
            }
        } else {
            val obj = JSONObject()
                .put("type", request.mediaType.apiValue)
                .put("name", name)
                .put("language", language)
            if (author != null) obj.put("author", author)
            if (region != null) obj.put("region", region)
            if (request.characterCount != null) obj.put("characterCount", request.characterCount)
            if (request.mainChapterCount != null) obj.put("mainChapterCount", request.mainChapterCount)
            if (request.extraChapterCount != null) obj.put("extraChapterCount", request.extraChapterCount)
            "application/json" to obj.toString().toByteArray(Charsets.UTF_8)
        }

        val resp = when (val r = callWithAuth("POST", "/suggestions", contentType, body)) {
            is LtResult.Ok -> r.value
            is LtResult.Err -> return r
        }
        return runCatching {
            val root = JSONObject(resp.body)
            val imageAdded = if (root.has("imageAdded") && !root.isNull("imageAdded")) root.getBoolean("imageAdded") else null
            val imageError = root.optNullableString("imageError")
            LtResult.Ok(
                LtSuggestionResponse(
                    id = root.getString("id"),
                    status = root.optString("status", "pending"),
                    imageAdded = imageAdded,
                    imageError = imageError,
                ),
            )
        }.getOrElse {
            LtResult.Err(LtApiError.Network("Unexpected suggestion response from LastingTales."))
        }
    }

    companion object {
        internal fun parseError(status: Int, body: String): LtApiError {
            val parsed = runCatching { JSONObject(body).optJSONObject("error") }.getOrNull()
            if (parsed != null) {
                val rawCode = parsed.optString("code").trim()
                val message = parsed.optString("message").trim().ifEmpty { "LastingTales returned HTTP $status." }
                val code = when (rawCode) {
                    "unauthorized" -> LtApiErrorCode.Unauthorized
                    "journey_not_found" -> LtApiErrorCode.JourneyNotFound
                    "media_not_found" -> LtApiErrorCode.MediaNotFound
                    "journey_not_open" -> LtApiErrorCode.JourneyNotOpen
                    "progress_above_total" -> LtApiErrorCode.ProgressAboveTotal(parsed.optNullableNonNegInt("total"))
                    "count_below_progress" -> LtApiErrorCode.CountBelowProgress(parsed.optNullableNonNegInt("progress"))
                    "journey_already_open" -> LtApiErrorCode.JourneyAlreadyOpen(parsed.optString("journeyId").trim())
                    "pending_limit_reached" -> LtApiErrorCode.PendingLimitReached
                    "invalid_request" -> LtApiErrorCode.InvalidRequest
                    "monthly_limit_reached" -> LtApiErrorCode.MonthlyLimitReached
                    "server_error" -> LtApiErrorCode.ServerError
                    else -> LtApiErrorCode.Unknown(rawCode)
                }
                return LtApiError.Remote(status, code, message)
            }
            val code = when (status) {
                401 -> LtApiErrorCode.Unauthorized
                429 -> LtApiErrorCode.MonthlyLimitReached
                in 500..599 -> LtApiErrorCode.ServerError
                else -> LtApiErrorCode.Unknown("http_$status")
            }
            val message = when (status) {
                401 -> "Unauthorized. Please reconnect LastingTales."
                429 -> "You've used this month's 1000 app requests."
                in 500..599 -> "LastingTales had a server error. Try again later."
                else -> "LastingTales returned HTTP $status."
            }
            return LtApiError.Remote(status, code, message)
        }

        internal fun collapseTerm(raw: String, maxChars: Int): String {
            val collapsed = raw.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
            return collapsed.take(maxChars)
        }

        internal fun buildSuggestionMultipart(
            request: LtSuggestionRequest,
            name: String,
            language: String,
            author: String?,
            region: String?,
            cover: LtPreparedCover,
        ): LtResult<Pair<String, ByteArray>> {
            val rnd = ByteArray(12).also { SecureRandom().nextBytes(it) }
            val boundary = "----YeduLastingTales" + rnd.joinToString("") { "%02x".format(it) }
            val out = ByteArrayOutputStream(cover.bytes.size + 1024)
            fun writeStr(s: String) = out.write(s.toByteArray(Charsets.UTF_8))
            fun pushField(field: String, value: String) {
                writeStr("--$boundary\r\nContent-Disposition: form-data; name=\"$field\"\r\n\r\n$value\r\n")
            }
            pushField("type", request.mediaType.apiValue)
            pushField("name", name)
            pushField("language", language)
            if (author != null) pushField("author", author)
            if (region != null) pushField("region", region)
            if (request.characterCount != null) pushField("characterCount", request.characterCount.toString())
            if (request.mainChapterCount != null) pushField("mainChapterCount", request.mainChapterCount.toString())
            if (request.extraChapterCount != null) pushField("extraChapterCount", request.extraChapterCount.toString())

            writeStr(
                "--$boundary\r\nContent-Disposition: form-data; name=\"image\"; filename=\"${cover.filename}\"\r\n" +
                    "Content-Type: ${cover.contentType}\r\n\r\n",
            )
            out.write(cover.bytes)
            writeStr("\r\n--$boundary--\r\n")

            val bytes = out.toByteArray()
            if (bytes.size > LtMaxMultipartBytes) {
                return LtResult.Err(LtApiError.Validation("Cover image and form data exceed the 300 KB upload limit."))
            }
            return LtResult.Ok("multipart/form-data; boundary=$boundary" to bytes)
        }
    }
}

private fun JSONObject.optNullableString(key: String): String? {
    if (!has(key) || isNull(key)) return null
    return optString(key).trim().takeIf { it.isNotEmpty() }
}

private fun JSONObject.optNullableNonNegInt(key: String): Int? {
    if (!has(key) || isNull(key)) return null
    val v = optInt(key, -1)
    return v.takeIf { it >= 0 }
}
