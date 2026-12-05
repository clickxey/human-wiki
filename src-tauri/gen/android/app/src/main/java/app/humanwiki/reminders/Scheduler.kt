package app.humanwiki.reminders

import android.Manifest
import android.app.AlarmManager
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import app.humanwiki.MainActivity
import app.humanwiki.R
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneId

object Scheduler {
    private const val CHANNEL_DIGEST = "reminders"
    private const val CHANNEL_IMPORTANT = "important"
    private const val REQUEST = 1

    /**
     * Sets one inexact alarm for the next digest time. Inexact alarms need no special
     * permission; a few minutes of drift is fine for birthdays. Re-armed after each run,
     * after a reboot, and whenever the app opens (in case the time setting changed).
     */
    fun schedule(context: Context) {
        val at = readIndex(context)?.digestTime ?: LocalTime.of(9, 0)
        val now = LocalDateTime.now()
        val today = now.toLocalDate()
        val todayAt = LocalDateTime.of(today, at)
        val next = when {
            lastSent(context) == today -> todayAt.plusDays(1)
            now.isBefore(todayAt) -> todayAt
            // Today's time already passed and nothing went out yet: catch up in a minute.
            else -> now.plusMinutes(1)
        }

        val millis = next.atZone(ZoneId.systemDefault()).toInstant().toEpochMilli()
        val alarms = context.getSystemService(AlarmManager::class.java)
        alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, millis, pendingIntent(context))
    }

    private fun pendingIntent(context: Context): PendingIntent =
        PendingIntent.getBroadcast(
            context,
            REQUEST,
            Intent(context, ReminderReceiver::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

    /** Sends today's reminders if they're due and haven't gone out yet. */
    fun runIfDue(context: Context) {
        val index = readIndex(context) ?: return
        val today = LocalDate.now()
        if (!isDue(LocalTime.now(), today, index.digestTime, lastSent(context))) return
        val notices = Composer(Messages.load(context)).compose(index, today)
        notices.forEachIndexed { i, n -> post(context, i, n) }
        markSent(context, today)
    }

    private fun post(context: Context, i: Int, n: Notice) {
        if (Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) return
        createChannels(context)
        val open = PendingIntent.getActivity(
            context, 0, Intent(context, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE,
        )
        val notification = NotificationCompat.Builder(context, if (n.important) CHANNEL_IMPORTANT else CHANNEL_DIGEST)
            .setSmallIcon(R.mipmap.ic_launcher)
            .setContentTitle(n.title)
            .setContentText(n.body.lineSequence().first())
            .setStyle(NotificationCompat.BigTextStyle().bigText(n.body))
            .setContentIntent(open)
            .setAutoCancel(true)
            // Hide the text on the lock screen; the reminder file already limits what it says.
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .build()
        try {
            NotificationManagerCompat.from(context).notify(1000 + i, notification)
        } catch (e: SecurityException) {
            // Permission was revoked between the check and the call.
        }
    }

    private fun createChannels(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java)
        val m = Messages.load(context)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_DIGEST, m.t("android.channel_digest"), NotificationManager.IMPORTANCE_DEFAULT),
        )
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_IMPORTANT, m.t("android.channel_important"), NotificationManager.IMPORTANCE_HIGH),
        )
    }
}

/** Fired by the alarm: send what's due, then arm the next one. */
class ReminderReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        Scheduler.runIfDue(context)
        Scheduler.schedule(context)
    }
}

/** Alarms are cleared on reboot, app update and clock changes; set them again. */
class RescheduleReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        Scheduler.schedule(context)
    }
}
