package io.github.caocaochan.hanstat

import android.Manifest
import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import java.time.LocalTime
import java.time.ZonedDateTime
import kotlin.concurrent.thread
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull

/** A notification at the time the user chose, on days when cards wait. Without it nothing here runs. */
internal object ReviewReminder {
    /** For [MainActivity]: opens the Review tab. */
    const val OPEN = "io.github.caocaochan.hanstat.OPEN_REVIEW"
    private const val CHANNEL = "review"
    private const val ID = 4102

    fun may(context: Context) = Build.VERSION.SDK_INT < 33 ||
        ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

    private fun alarm(context: Context, flags: Int) =
        PendingIntent.getBroadcast(context, 0, Intent(context, ReviewReminderReceiver::class.java), flags or PendingIntent.FLAG_IMMUTABLE)

    /** [at]: minutes after midnight, or `null` for none. */
    fun set(context: Context, at: Int?) {
        val alarms = context.getSystemService(AlarmManager::class.java) ?: return
        context.packageManager.setComponentEnabledSetting(
            // The class is not in the package of a test build.
            ComponentName(context, ReviewReminderReceiver::class.java),
            if (at != null) PackageManager.COMPONENT_ENABLED_STATE_ENABLED else PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
            PackageManager.DONT_KILL_APP,
        )
        if (at == null) {
            alarm(context, PendingIntent.FLAG_NO_CREATE or PendingIntent.FLAG_UPDATE_CURRENT)?.let(alarms::cancel)
            NotificationManagerCompat.from(context).cancel(ID)
            return
        }
        NotificationManagerCompat.from(context).createNotificationChannel(
            NotificationChannelCompat.Builder(CHANNEL, NotificationManagerCompat.IMPORTANCE_DEFAULT)
                .setName("Flashcards").setDescription("Once a day, when cards wait").build(),
        )
        val now = ZonedDateTime.now()
        val today = now.with(LocalTime.of(at / 60, at % 60))
        val next = if (today.isAfter(now)) today else today.plusDays(1).with(LocalTime.of(at / 60, at % 60))
        val then = next.toInstant().toEpochMilli()
        val rings = checkNotNull(alarm(context, PendingIntent.FLAG_UPDATE_CURRENT))
        // Android 12 lets the user take this away. Then it comes some minutes later.
        if (Build.VERSION.SDK_INT < 31 || alarms.canScheduleExactAlarms()) alarms.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, then, rings)
        else alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, then, rings)
    }

    fun show(context: Context, cards: Int, minutes: Int?) {
        if (cards == 0 || !may(context)) return
        val open = PendingIntent.getActivity(
            context, 0, Intent(context, MainActivity::class.java).setAction(OPEN).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_IMMUTABLE,
        )
        @Suppress("MissingPermission")
        NotificationManagerCompat.from(context).notify(
            ID,
            NotificationCompat.Builder(context, CHANNEL).setSmallIcon(R.drawable.ic_review_notification)
                .setContentTitle("${many(cards, "card")} ${if (cards == 1) "is" else "are"} waiting")
                .setContentText(minutes?.let { "About ${lasting(it)}" }.orEmpty())
                .setContentIntent(open).setAutoCancel(true).setCategory(NotificationCompat.CATEGORY_REMINDER).build(),
        )
    }
}

/** At the time of the reminder, and when Android has forgotten the alarm: after a restart, an update or a change of the clock. */
class ReviewReminderReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext
        val at = ReviewTab.reminderOf(app)
        ReviewReminder.set(app, at)
        // Only the alarm itself has no action.
        if (at == null || intent.action != null) return
        val done = goAsync()
        thread(name = "review-reminder") {
            runCatching {
                runBlocking { withTimeoutOrNull(8_000) { ReviewTab.waitingNow(app) } }?.let { (cards, minutes) -> ReviewReminder.show(app, cards, minutes) }
            }
            done.finish()
        }
    }
}
