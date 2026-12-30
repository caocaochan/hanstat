package io.github.caocaochan.hanstat

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import android.os.Build
import android.os.UserManager
import android.provider.Settings
import android.util.Log
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.IntentCompat
import io.github.caocaochan.hanstat.readerbridge.UpdateRoute
import io.github.caocaochan.hanstat.readerbridge.updateIsAllowedDownloadHost
import io.github.caocaochan.hanstat.readerbridge.updateLatestApiUrl
import io.github.caocaochan.hanstat.readerbridge.updatePackNames
import io.github.caocaochan.hanstat.readerbridge.updateParseGithubRelease
import io.github.caocaochan.hanstat.readerbridge.updateRebuildApk
import io.github.caocaochan.hanstat.readerbridge.updateRoutes
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.MessageDigest
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** What a release has for one kind of processor: its APK, and its pack in the update manifest (crates/update). */
internal class UpdateAsset(val target: String, vararg val apks: String)

// Releases carry one APK per ABI (see .github/workflows/android.yml); prefer yedu-android*.apk
// and fall back to legacy hanstat-android*.apk during the rename transition.
private val assetForAbi: Map<String, UpdateAsset> = if (BuildConfig.EREADER_BUILD) {
    mapOf(
        "arm64-v8a" to UpdateAsset("ereader-arm64", "yedu-ereader.apk"),
        "armeabi-v7a" to UpdateAsset("ereader-armv7", "yedu-ereader-armeabi-v7a.apk"),
    )
} else {
    mapOf(
        "arm64-v8a" to UpdateAsset("android-arm64", "yedu-android.apk", "hanstat-android.apk"),
        "armeabi-v7a" to UpdateAsset("android-armv7", "yedu-android-armeabi-v7a.apk", "hanstat-android-armeabi-v7a.apk"),
        "x86_64" to UpdateAsset("android-x64", "yedu-android-x86_64.apk", "hanstat-android-x86_64.apk"),
    )
}
private const val MAX_APK = 256L * 1024 * 1024
private const val TAG = "AppUpdate"

internal data class AndroidRelease(
    val tag: String,
    val code: Long,
    val url: URI,
    val size: Long,
    val sha256: String,
    val notes: String = "",
    val pack: UpdatePack? = null,
) {
    /** Whether only what changed is downloaded. */
    val hasPatch get() = pack?.routes?.firstOrNull()?.from != null

    /** Bytes to download, if nothing goes wrong. */
    val downloadSize get() = pack?.routes?.firstOrNull()?.length?.toLong() ?: size
}

/** The release's update pack: [routes] are the parts of it that make the new APK, the smallest first. */
internal data class UpdatePack(val target: String, val url: URI, val manifest: String, val routes: List<UpdateRoute>)

/**
 * Updates from GitHub releases. The new APK comes by the first of these ways that works: a patch for the
 * installed APK, the compressed APK from the same pack, the APK as published. Whichever it was, the file has
 * the SHA-256 GitHub gives for the published APK and the signature of the installed app.
 */
internal object AppUpdate {
    /** Held while files of an update are written or deleted. */
    private val busy = Mutex()

    private fun folder(context: Context) = File(context.cacheDir, "apk-updates")

    /** Android's answer to [install], until the screen has taken it. */
    val answer = MutableStateFlow<InstallAnswer?>(null)

    sealed interface InstallAnswer {
        data object Cancelled : InstallAnswer
        data class Failed(val message: String) : InstallAnswer
    }

    /** The latest release, with [AndroidRelease.pack] if it is newer than this app. Null: it has no APK for this device. */
    suspend fun latest(context: Context): AndroidRelease? = withContext(Dispatchers.IO) {
        val json = text(URI(updateLatestApiUrl()), "application/vnd.github+json", 1024 * 1024L)
        // The device's preferred ABI first (a 64-bit phone lists arm64-v8a before armeabi-v7a).
        for (asset in Build.SUPPORTED_ABIS.mapNotNull { assetForAbi[it] }) {
            val parsed = asset.apks.firstNotNullOfOrNull { runCatching { updateParseGithubRelease(json, it) }.getOrNull() } ?: continue
            val size = parsed.size.toLong()
            check(size in 1..MAX_APK) { "Unexpected Android APK size." }
            val release = AndroidRelease(
                tag = parsed.tag,
                code = parsed.versionFormatted.replace(".", "").toLong(),
                url = URI(parsed.downloadUrl),
                size = size,
                sha256 = parsed.sha256Digest ?: error("GitHub did not provide an APK checksum."),
                notes = parsed.notes,
            )
            if (release.code <= BuildConfig.VERSION_CODE) return@withContext release
            return@withContext release.copy(pack = optional("pack") { pack(context, json, release, asset.target) })
        }
        null
    }

    private suspend fun pack(context: Context, json: String, release: AndroidRelease, target: String): UpdatePack? {
        val names = updatePackNames(target)
        val about = runCatching { updateParseGithubRelease(json, names.manifest) }.getOrNull() ?: return null
        val pack = updateParseGithubRelease(json, names.pack)
        val manifest = text(URI(about.downloadUrl), "application/octet-stream", 4 * 1024 * 1024L)
        // GitHub's own hash of the file: the root of all the others in it.
        check(sha256(manifest.toByteArray()) == about.sha256Digest) { "Checksum mismatch for ${names.manifest}" }
        val routes = updateRoutes(
            manifest, release.tag, target, normalizeVersionTag(BuildConfig.VERSION_NAME), installedApk(context), pack.size, release.sha256,
        )
        return UpdatePack(target, URI(pack.downloadUrl), manifest, routes)
    }

    private fun installedApk(context: Context): String = context.applicationInfo.sourceDir

    /**
     * Whether to download [release] without being asked: only a patch, and not over a connection that may cost money.
     */
    fun mayPrepare(context: Context, release: AndroidRelease): Boolean {
        if (!release.hasPatch || installsBlocked(context)) return false
        val manager = context.getSystemService(ConnectivityManager::class.java) ?: return false
        val network = manager.getNetworkCapabilities(manager.activeNetwork) ?: return false
        return network.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) &&
            network.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
    }

    /**
     * Get the patch of [release] ready to install, unasked. A failure is no reason to download more: the release
     * to offer then has no patch and its full size, or still the patch if only the connection was at fault.
     */
    suspend fun prepare(context: Context, release: AndroidRelease): AndroidRelease = try {
        get(context, release, patchOnly = true) { _, _ -> }
        release
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (_: IOException) {
        release
    } catch (_: Exception) {
        release.copy(pack = release.pack?.let { pack -> pack.copy(routes = pack.routes.filter { it.from == null }) })
    }

    /** Whether nothing of [release] is left to download. Checked again before it is installed. */
    fun isReady(context: Context, release: AndroidRelease) = ready(context, release).length() == release.size

    private fun ready(context: Context, release: AndroidRelease) = File(folder(context), "${release.tag}.apk")

    /** The checked APK of [release]. [progress]: bytes so far, and of how many. */
    suspend fun get(
        context: Context,
        release: AndroidRelease,
        patchOnly: Boolean = false,
        progress: suspend (Long, Long) -> Unit,
    ): File = withContext(Dispatchers.IO) {
        busy.withLock {
            tidy(context, release)
            val file = ready(context, release)
            // It may have been here for days.
            if (file.length() == release.size && optional("waiting update") { verify(context, file, release); true } == true) return@withLock file
            file.delete()
            val made = File(folder(context).apply { mkdirs() }, "${release.tag}.new")
            try {
                val pack = release.pack
                val routes = pack?.routes.orEmpty().filter { !patchOnly || it.from != null }
                var why: Exception? = null
                val done = pack != null && routes.any { route ->
                    optional(if (route.from != null) "patch" else "compressed APK", { why = it }) {
                        val part = part(context, pack, route, progress)
                        try {
                            updateRebuildApk(pack.manifest, release.tag, pack.target, route, part.path, installedApk(context), made.path)
                        } finally {
                            part.delete()
                        }
                        verify(context, made, release)
                        true
                    } == true
                }
                if (!done) {
                    if (patchOnly) throw why ?: IllegalStateException("There is no patch.")
                    whole(release, made, progress)
                    verify(context, made, release)
                }
                Files.move(made.toPath(), file.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
                file
            } finally {
                made.delete()
            }
        }
    }

    /** Delete what other releases have left; with null, everything. */
    private fun tidy(context: Context, keep: AndroidRelease?) {
        folder(context).listFiles()?.forEach { if (keep == null || !it.name.startsWith("${keep.tag}.")) it.delete() }
    }

    /** At the start of the app: the files of an update that is installed are of no use. */
    suspend fun cleanUp(context: Context, newer: AndroidRelease?) = withContext(Dispatchers.IO) {
        if (busy.tryLock()) try { tidy(context, newer) } finally { busy.unlock() }
        NotificationManagerCompat.from(context).cancel(UpdatedReceiver.ID)
    }

    /** Download a part of the pack, going on where an earlier try stopped. The library checks its SHA-256. */
    private suspend fun part(context: Context, pack: UpdatePack, route: UpdateRoute, progress: suspend (Long, Long) -> Unit): File {
        val length = route.length.toLong()
        // Named after its contents, so a patch and the full APK don't mix.
        val file = File(folder(context), "${releaseOf(pack.url)}.${route.sha256.take(16)}.part")
        if (file.length() > length) file.delete()
        var tries = 0
        while (file.length() < length) {
            val before = file.length()
            try {
                val from = route.offset.toLong() + before
                request(pack.url, "application/octet-stream", from until route.offset.toLong() + length).useConnection { connection ->
                    FileOutputStream(file, true).use { output ->
                        connection.inputStream.use { copyLimited(it, output, length - before) { bytes -> progress(before + bytes, length) } }
                    }
                }
                if (file.length() == before) throw IOException("The download was cut off.")
            } catch (failure: IOException) {
                tries = if (file.length() > before) 1 else tries + 1
                if (tries >= 3) throw failure
                kotlinx.coroutines.delay(500)
            }
        }
        progress(length, length)
        return file
    }

    private fun releaseOf(url: URI) = url.path.split('/').let { it[it.size - 2] }

    private suspend fun whole(release: AndroidRelease, to: File, progress: suspend (Long, Long) -> Unit) {
        request(release.url, "application/octet-stream").useConnection { connection ->
            connection.inputStream.use { input ->
                to.outputStream().buffered().use { output ->
                    check(copyLimited(input, output, release.size) { progress(it, release.size) } == release.size) { "The APK download was incomplete." }
                }
            }
        }
    }

    /** Whether [file] is the published APK of [release], newer than this app and signed like it. */
    @Suppress("DEPRECATION") // Both flag overloads return the same signing information for this API level.
    private fun verify(context: Context, file: File, release: AndroidRelease) {
        check(file.length() == release.size && sha256(file) == release.sha256) { "APK checksum verification failed." }
        val manager = context.packageManager
        val flags = PackageManager.GET_SIGNING_CERTIFICATES
        val candidate = manager.getPackageArchiveInfo(file.absolutePath, flags)
            ?: error("Android could not read the update package.")
        val installed = manager.getPackageInfo(context.packageName, flags)
        check(candidate.packageName == installed.packageName) { "The download is for a different app." }
        check(candidate.longVersionCode == release.code && release.code > installed.longVersionCode) { "The download is not the expected newer version." }
        val currentSigners = installed.signingInfo?.apkContentsSigners.orEmpty().toSet()
        val updateSigners = candidate.signingInfo?.apkContentsSigners.orEmpty().toSet()
        check(currentSigners.isNotEmpty() && currentSigners == updateSigners) { "The APK was signed with a different key." }
    }

    /**
     * Whether no app but a store may install apps on this device. Android's Advanced Protection does that, and so
     * can an employer. Its page for [mayInstall] has nothing to switch on then.
     */
    fun installsBlocked(context: Context): Boolean {
        val manager = context.getSystemService(UserManager::class.java) ?: return false
        return manager.hasUserRestriction(UserManager.DISALLOW_INSTALL_UNKNOWN_SOURCES) ||
            manager.hasUserRestriction(UserManager.DISALLOW_INSTALL_UNKNOWN_SOURCES_GLOBALLY)
    }

    /** Whether the user lets 夜读 install apps. If not, opens Android's page for it. */
    fun mayInstall(context: Context): Boolean {
        if (context.packageManager.canRequestPackageInstalls()) return true
        context.startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.fromParts("package", context.packageName, null)))
        return false
    }

    /**
     * Hand [file] to Android. From Android 12 on it installs an app's update of itself without a question where
     * it can; else [InstallReceiver] shows the question. Android ends 夜读 for it, so everything must be saved.
     */
    suspend fun install(context: Context, file: File) = withContext(Dispatchers.IO) {
        answer.value = null
        val installer = context.packageManager.packageInstaller
        // Left by a try that was cut short.
        installer.mySessions.forEach { quietly { installer.abandonSession(it.sessionId) } }
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
            setAppPackageName(context.packageName)
            setSize(file.length())
            if (Build.VERSION.SDK_INT >= 31) setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
        }
        val id = installer.createSession(params)
        try {
            installer.openSession(id).use { session ->
                session.openWrite("base.apk", 0, file.length()).use { output ->
                    file.inputStream().use { it.copyTo(output, 1 shl 20) }
                    session.fsync(output)
                }
                UpdatedReceiver.expect(context)
                // Android fills in the answer, so it has to be mutable.
                val mutable = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
                val answers = PendingIntent.getBroadcast(
                    context, id, Intent(context, InstallReceiver::class.java), PendingIntent.FLAG_UPDATE_CURRENT or mutable,
                )
                session.commit(answers.intentSender)
            }
        } catch (failure: Exception) {
            quietly { installer.abandonSession(id) }
            throw failure
        }
    }

    /** A step that may fail because there is another way. */
    private suspend fun <T> optional(what: String, failed: (Exception) -> Unit = {}, block: suspend () -> T): T? = try {
        block()
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (failure: Exception) {
        Log.w(TAG, "$what: ${failure.message}")
        failed(failure)
        null
    }

    private suspend fun text(url: URI, accept: String, limit: Long): String {
        val buffer = ByteArrayOutputStream()
        request(url, accept).useConnection { connection -> connection.inputStream.use { copyLimited(it, buffer, limit) } }
        return buffer.toString(Charsets.UTF_8.name())
    }

    private fun sha256(data: ByteArray) = MessageDigest.getInstance("SHA-256").digest(data).toHexString()

    private fun sha256(file: File): String {
        val digest = MessageDigest.getInstance("SHA-256")
        val buffer = ByteArray(1 shl 20)
        file.inputStream().use { input ->
            while (true) {
                val count = input.read(buffer)
                if (count < 0) break
                digest.update(buffer, 0, count)
            }
        }
        return digest.digest().toHexString()
    }

    /**
     * Debug builds can take updates from a computer over `adb reverse`: `http://127.0.0.1:<port>` in the file
     * `update-server` of the app's own folder. Null in a release.
     */
    fun testServer(context: Context): String? {
        if (!BuildConfig.DEBUG) return null
        return runCatching { File(context.filesDir, "update-server").readText().trim() }.getOrNull()?.takeIf { it.startsWith("http://127.0.0.1:") }
            .also { server = it }
    }

    @Volatile private var server: String? = null

    private fun request(original: URI, accept: String, range: LongRange? = null): HttpURLConnection {
        var url = original
        repeat(5) {
            check(url.scheme == "https" && url.host != null && updateIsAllowedDownloadHost(url.host) && url.userInfo == null && url.port == -1) { "Unexpected GitHub network destination." }
            val address = server?.let { URI(it + url.rawPath) } ?: url
            val connection = address.toURL().openConnection() as HttpURLConnection
            connection.instanceFollowRedirects = false
            connection.connectTimeout = 12_000
            connection.readTimeout = 18_000
            connection.setRequestProperty("Accept", accept)
            connection.setRequestProperty("User-Agent", "Yedu-Android")
            // Android's own compression would change the numbers of a range.
            if (range != null) {
                connection.setRequestProperty("Range", "bytes=${range.first}-${range.last}")
                connection.setRequestProperty("Accept-Encoding", "identity")
            }
            try {
                when (val code = connection.responseCode) {
                    200, 206 -> {
                        val sent = connection.getHeaderField("Content-Range")
                        // A server that ignores the range would send all of the pack.
                        check(if (range == null) code == 200 else code == 206 && sent?.startsWith("bytes ${range.first}-") == true) {
                            "The server sent another part of the file."
                        }
                        return connection
                    }
                    301, 302, 303, 307, 308 -> url = url.resolve(connection.getHeaderField("Location") ?: error("GitHub redirected without a destination."))
                    else -> throw IOException("GitHub returned HTTP $code.")
                }
            } catch (failure: Exception) {
                connection.disconnect()
                throw failure
            }
            connection.disconnect()
        }
        error("GitHub redirected too many times.")
    }

    private inline fun <T> HttpURLConnection.useConnection(block: (HttpURLConnection) -> T): T =
        try { block(this) } finally { disconnect() }

    private suspend fun copyLimited(input: java.io.InputStream, output: java.io.OutputStream, limit: Long, progress: suspend (Long) -> Unit = {}): Long {
        val buffer = ByteArray(64 * 1024)
        var total = 0L
        var nextReport = 0L
        while (true) {
            currentCoroutineContext().ensureActive()
            val count = input.read(buffer)
            if (count < 0) return total
            check(total + count <= limit) { "GitHub sent more data than expected." }
            output.write(buffer, 0, count)
            total += count
            val now = android.os.SystemClock.elapsedRealtime()
            if (now >= nextReport || total == limit) {
                progress(total)
                nextReport = now + 100
            }
        }
    }
}

/** Android's answers about an update it was given to install. */
class InstallReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                // Android asks after all. 夜读 is in front: the user has just tapped Install.
                val question = IntentCompat.getParcelableExtra(intent, Intent.EXTRA_INTENT, Intent::class.java) ?: return
                try {
                    context.startActivity(question.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                } catch (failure: Exception) {
                    AppUpdate.answer.value = AppUpdate.InstallAnswer.Failed(failure.localizedMessage ?: "Android installer is unavailable.")
                }
            }
            // The new version is running by now.
            PackageInstaller.STATUS_SUCCESS -> Unit
            else -> {
                UpdatedReceiver.forget(context)
                AppUpdate.answer.value = if (status == PackageInstaller.STATUS_FAILURE_ABORTED) {
                    AppUpdate.InstallAnswer.Cancelled
                } else {
                    val why = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)
                    AppUpdate.InstallAnswer.Failed("Android did not install the update" + (why?.let { ": $it" } ?: "."))
                }
            }
        }
    }
}

/** After an update that 夜读 installed itself: Android has closed it, so a notification opens it again. */
class UpdatedReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_MY_PACKAGE_REPLACED || !forget(context) || !ReviewReminder.may(context)) return
        val notifications = NotificationManagerCompat.from(context)
        notifications.createNotificationChannel(
            NotificationChannelCompat.Builder(CHANNEL, NotificationManagerCompat.IMPORTANCE_DEFAULT)
                .setName("Updates").setDescription("When 夜读 has updated itself").build(),
        )
        val open = PendingIntent.getActivity(
            context, 0, Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_IMMUTABLE,
        )
        @Suppress("MissingPermission")
        notifications.notify(
            ID,
            NotificationCompat.Builder(context, CHANNEL).setSmallIcon(R.drawable.ic_sync_notification)
                .setContentTitle("夜读 was updated").setContentText("Version ${BuildConfig.VERSION_NAME}. Tap to open it.")
                .setContentIntent(open).setAutoCancel(true).setCategory(NotificationCompat.CATEGORY_STATUS).build(),
        )
    }

    companion object {
        const val ID = 4103
        private const val CHANNEL = "updates"
        private const val EXPECTED = "installing_update"

        private fun prefs(context: Context) = context.getSharedPreferences("updates", Context.MODE_PRIVATE)

        /** Written at once: Android ends the app soon after. */
        fun expect(context: Context) {
            prefs(context).edit().putBoolean(EXPECTED, true).commit()
        }

        /** Whether [expect] was called before. */
        fun forget(context: Context): Boolean = prefs(context).getBoolean(EXPECTED, false).also {
            if (it) prefs(context).edit().remove(EXPECTED).commit()
        }
    }
}
