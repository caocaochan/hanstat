package io.github.caocaochan.hanstat

import android.Manifest
import android.app.Notification
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

internal enum class SyncStep { Waiting, Connecting, Choosing, Preparing, Receiving, Sending, Saving }

/** How far a sync is. [total] is 0 where it is not known. */
internal data class SyncProgress(
    val step: SyncStep,
    /** The file on its way. */
    val name: String = "",
    val done: Long = 0L,
    val total: Long = 0L,
)

/** A sync that is waiting or running. */
internal data class SyncJob(
    /** The paired computer's id, "" for one that is being paired, or [DropboxKey]. */
    val key: String,
    val with: String,
    val startedMs: Long,
    val progress: SyncProgress,
    /** When this amount began to move, and what was there already. */
    val began: Pair<Long, Long>? = null,
) {
    fun at(next: SyncProgress): SyncJob {
        val same = next.step == progress.step && next.total == progress.total && next.done >= progress.done
        return copy(progress = next, began = began?.takeIf { same } ?: (SystemClock.elapsedRealtime() to next.done))
    }

    /** Once there is enough to go by. */
    private val left: String get() {
        val (since, from) = began ?: return ""
        val seconds = (SystemClock.elapsedRealtime() - since) / 1000.0
        val moved = progress.done - from
        if (seconds < 5.0 || moved < 2_000_000L) return ""
        val rest = ((progress.total - progress.done).coerceAtLeast(0L) * seconds / moved).toLong()
        return if (rest < 60L) " · ${(rest / 5L + 1L) * 5L} s left" else " · ${(rest + 59L) / 60L} min left"
    }

    val text: String get() {
        val far = if (progress.total > 5_000_000L) {
            " · ${syncSize(progress.done.coerceAtMost(progress.total))} of ${syncSize(progress.total)}$left"
        } else ""
        return when (progress.step) {
            SyncStep.Waiting -> "Waiting for another sync…"
            SyncStep.Connecting -> "Connecting with $with…"
            SyncStep.Choosing -> "Waiting for your choice…"
            SyncStep.Preparing -> if (progress.name.isNotEmpty()) "${progress.name}…" else "Preparing…"
            SyncStep.Receiving -> "Receiving “${progress.name}”$far"
            SyncStep.Sending -> "Sending “${progress.name}”$far"
            SyncStep.Saving -> "Saving…"
        }
    }

    companion object {
        const val DropboxKey = "dropbox"
    }
}

/**
 * Runs the syncs of this app one after the other, since they all work on the same data, and holds
 * what every screen and the notification show about them.
 */
internal object SyncJobs {
    private const val LongBytes = 20_000_000L
    private const val LongMs = 30_000L

    private val turn = Mutex()
    private val main = Handler(Looper.getMainLooper())
    private val cancels = HashMap<String, () -> Unit>()

    @Volatile
    private var lastReport = 0L

    @Volatile
    private var serviceAsked = false

    /** The running one first. */
    var jobs by mutableStateOf<List<SyncJob>>(emptyList())
        private set

    val current: SyncJob? get() = jobs.firstOrNull { it.progress.step != SyncStep.Waiting } ?: jobs.firstOrNull()

    fun of(key: String): SyncJob? = jobs.firstOrNull { it.key == key }

    /** Run [block] when it is its turn. One with the same [key] is not started twice: the result is null. */
    suspend fun <T> run(context: Context, key: String, with: String, cancel: () -> Unit, block: suspend () -> T): T? {
        val app = context.applicationContext
        synchronized(cancels) {
            if (key in cancels) return null
            cancels[key] = cancel
            jobs = jobs + SyncJob(key, with, SystemClock.elapsedRealtime(), SyncProgress(SyncStep.Waiting))
        }
        try {
            return turn.withLock {
                serviceAsked = false
                synchronized(cancels) {
                    jobs = jobs.map { if (it.key == key) it.copy(startedMs = SystemClock.elapsedRealtime()) else it }
                }
                report(app, key, SyncProgress(SyncStep.Connecting))
                // One that takes long also gets the notification if nothing moves for a while.
                val late = Runnable { if (of(key)?.progress?.step != SyncStep.Choosing) showWhileRunning(app) }
                main.postDelayed(late, LongMs)
                try {
                    block()
                } finally {
                    main.removeCallbacks(late)
                }
            }
        } finally {
            synchronized(cancels) {
                cancels.remove(key)
                jobs = jobs.filterNot { it.key == key }
            }
        }
    }

    fun report(context: Context, key: String, progress: SyncProgress) {
        val now = SystemClock.elapsedRealtime()
        val before = of(key) ?: return
        // Not for every piece of a file.
        if (before.progress.step == progress.step && before.progress.name == progress.name && now - lastReport < 250L) return
        lastReport = now
        synchronized(cancels) { jobs = jobs.map { if (it.key == key) it.at(progress) else it } }
        val long = progress.total >= LongBytes || now - before.startedMs > LongMs
        if (long && progress.step != SyncStep.Choosing) showWhileRunning(context.applicationContext)
    }

    fun cancel(key: String) {
        val stop = synchronized(cancels) { cancels[key] }
        stop?.invoke()
    }

    /** The app is leaving the screen. Android shows a short one no notification. */
    fun onAppBackground(context: Context) = showWhileRunning(context.applicationContext)

    /** Keep the app awake until the running sync is done. */
    private fun showWhileRunning(app: Context) {
        if (serviceAsked || jobs.isEmpty()) return
        serviceAsked = true
        // Refused if the app is in the background already. Then the sync runs as long as it is let.
        runCatching { app.startForegroundService(Intent(app, SyncService::class.java)) }
    }
}

/** Shows a long sync in a notification, and keeps it going with the screen off. */
internal class SyncService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private var wake: PowerManager.WakeLock? = null
    private var wifi: WifiManager.WifiLock? = null

    private val update = object : Runnable {
        override fun run() {
            val job = SyncJobs.current
            if (job == null) {
                end()
                return
            }
            val app = this@SyncService
            if (ContextCompat.checkSelfPermission(app, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) {
                NotificationManagerCompat.from(app).notify(NotificationId, notification(job))
            }
            main.postDelayed(this, 1_000L)
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ActionCancel) {
            SyncJobs.current?.let { SyncJobs.cancel(it.key) }
            return START_NOT_STICKY
        }
        NotificationManagerCompat.from(this).createNotificationChannel(
            NotificationChannelCompat.Builder(Channel, NotificationManagerCompat.IMPORTANCE_LOW)
                .setName("Sync")
                .setDescription("Progress of long syncs")
                .build(),
        )
        // Android requires this also if the sync has just ended.
        val shown = runCatching {
            ServiceCompat.startForeground(
                this, NotificationId, notification(SyncJobs.current), ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
            )
        }
        if (shown.isFailure) {
            stopSelf()
            return START_NOT_STICKY
        }
        if (wake == null) {
            wake = getSystemService(PowerManager::class.java)
                ?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "yedu:sync")
                ?.apply { runCatching { acquire(6 * 3_600_000L) } }
            @Suppress("DEPRECATION")
            wifi = (applicationContext.getSystemService(WIFI_SERVICE) as? WifiManager)
                ?.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "yedu:sync")
                ?.apply { runCatching { acquire() } }
        }
        main.removeCallbacks(update)
        main.post(update)
        return START_NOT_STICKY
    }

    override fun onTimeout(startId: Int, fgsType: Int) = end()

    override fun onDestroy() {
        main.removeCallbacks(update)
        runCatching { wake?.takeIf { it.isHeld }?.release() }
        runCatching { wifi?.takeIf { it.isHeld }?.release() }
        super.onDestroy()
    }

    private fun end() {
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    private fun notification(job: SyncJob?): Notification {
        val open = packageManager.getLaunchIntentForPackage(packageName)?.let {
            PendingIntent.getActivity(this, 0, it, PendingIntent.FLAG_IMMUTABLE)
        }
        val cancel = PendingIntent.getService(
            this, 1, Intent(this, SyncService::class.java).setAction(ActionCancel), PendingIntent.FLAG_IMMUTABLE,
        )
        val progress = job?.progress
        val known = progress != null && progress.total > 0L
        return NotificationCompat.Builder(this, Channel)
            .setSmallIcon(R.drawable.ic_sync_notification)
            .setContentTitle(if (job == null) "Sync" else "Syncing with ${job.with}")
            .setContentText(job?.text ?: "Done")
            .setProgress(1_000, if (known) (progress.done * 1_000 / progress.total).toInt().coerceIn(0, 1_000) else 0, !known)
            .setContentIntent(open)
            .addAction(0, "Cancel", cancel)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .build()
    }

    private companion object {
        const val Channel = "sync"
        const val NotificationId = 4_183
        const val ActionCancel = "io.github.caocaochan.hanstat.SYNC_CANCEL"
    }
}
