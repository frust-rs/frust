package dev.frust.backgroundtask

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat

/**
 * Keeps the process running while a `frust::LongTask` is live, and shows its progress. It
 * is started by [FrustLongTaskHost.begin] and by its own notification's Cancel action.
 */
class FrustLongTaskService : Service() {
    private var inForeground = false
    private var lastStartId = 0

    override fun onCreate() {
        super.onCreate()
        FrustLongTaskHost.attach(this)
    }

    override fun onDestroy() {
        FrustLongTaskHost.detach(this)
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    /**
     * A start from [FrustLongTaskHost.begin] always calls `startForeground` first, even if
     * the task already ended: the service must reach it before it may stop.
     */
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        lastStartId = startId
        if (intent?.action == ACTION_CANCEL) {
            FrustLongTaskHost.cancelled(intent.getLongExtra(EXTRA_TASK_ID, 0))
            // A press can arrive after the task ended, and then starts the service again.
            if (!inForeground) stopSelf(lastStartId)
            return START_NOT_STICKY
        }
        try {
            val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM) {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROCESSING
            } else {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
            }
            createChannelOnce()
            // The platform method, not `ServiceCompat`'s: that one drops every type its
            // androidx.core release does not know, which includes `mediaProcessing`.
            startForeground(NOTIFICATION_ID, buildNotification(), type)
            inForeground = true
        } catch (e: Exception) {
            FrustLongTaskHost.refused(e)
            // Stopping is safe after the refusals that can happen here: a start from the
            // background, a missing service-type permission or a spent time limit. The
            // system takes this call as the promised `startForeground` before it checks
            // those. It checks `FOREGROUND_SERVICE` earlier, and then neither stopping nor
            // staying is safe, so `FrustLongTaskHost.begin` never starts the service
            // without that permission.
            stopNow()
            return START_NOT_STICKY
        }
        if (FrustLongTaskHost.current() == null) stopNow()
        return START_NOT_STICKY
    }

    override fun onTimeout(startId: Int) {
        expire()
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        expire()
    }

    /** The system crashes an app whose service keeps running after its timeout. */
    private fun expire() {
        FrustLongTaskHost.expired()
        stopNow()
    }

    /**
     * Show the task's latest values. Without the notification permission the system drops
     * the update, and the service runs on.
     */
    internal fun refresh() {
        if (!inForeground) return
        getSystemService(NotificationManager::class.java)
            .notify(NOTIFICATION_ID, buildNotification())
    }

    internal fun stopIfForeground() {
        if (inForeground) stopNow()
    }

    /** `stopSelf(lastStartId)`, so a begin whose start is already in flight keeps it alive. */
    private fun stopNow() {
        if (inForeground) {
            ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
            inForeground = false
        }
        stopSelf(lastStartId)
    }

    private fun buildNotification(): Notification {
        val task = FrustLongTaskHost.taskToShow()
        val builder = NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(applicationInfo.icon)
            .setContentTitle(task?.title ?: applicationInfo.loadLabel(packageManager))
            .setContentText(task?.subtitle)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
        if (task != null) {
            builder
                .setProgress(PROGRESS_MAX, task.permille.coerceAtLeast(0), task.permille < 0)
                .addAction(0, getString(android.R.string.cancel), cancelIntent(task.id))
        }
        return builder.build()
    }

    /** One per task id, so a late press never cancels a newer task. */
    private fun cancelIntent(id: Long): PendingIntent = PendingIntent.getService(
        this,
        id.toInt(),
        Intent(this, FrustLongTaskService::class.java)
            .setAction(ACTION_CANCEL)
            .putExtra(EXTRA_TASK_ID, id),
        PendingIntent.FLAG_IMMUTABLE,
    )

    private fun createChannelOnce() {
        if (channelCreated) return
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(
                CHANNEL_ID,
                "Ongoing work",
                NotificationManager.IMPORTANCE_LOW,
            ),
        )
        channelCreated = true
    }

    private companion object {
        const val CHANNEL_ID = "frust_long_task"
        const val NOTIFICATION_ID = 0x46524C54
        const val ACTION_CANCEL = "dev.frust.backgroundtask.CANCEL_LONG_TASK"
        const val EXTRA_TASK_ID = "dev.frust.backgroundtask.LONG_TASK_ID"
        const val PROGRESS_MAX = 1000
        var channelCreated = false
    }
}
