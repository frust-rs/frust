package dev.frust.backgroundtask

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log

/**
 * The one live long task behind [FrustLongTaskService], reached from Rust over JNI.
 *
 * [setProgress], [setText] and [finish] may be called from any thread, so the task is
 * guarded by [lock]; everything else runs on the main thread. No native callback is made
 * with the lock held.
 *
 * The service is never stopped before it has called `startForeground`: stopping a service
 * started with `startForegroundService` earlier than that crashes the app. [finish] only
 * forgets the task then, and the service decides.
 */
object FrustLongTaskHost {
    /** What the notification shows. [permille] is negative while the total is unknown. */
    internal data class Task(
        val id: Long,
        val title: String,
        val subtitle: String?,
        val permille: Int = -1,
    )

    /** [available]'s answers, mirrored in the Rust backend. */
    private const val GRANT_NONE = 0
    private const val GRANT_LONG = 1

    /** [nativeOnLongTaskStop]'s reasons, mirrored in the Rust backend. */
    private const val STOP_USER_CANCELLED = 1
    private const val STOP_EXPIRED = 2

    /** At most two notification updates per second. */
    private const val UPDATE_INTERVAL_MS = 500L
    private const val TAG = "frust"

    private val mainHandler = Handler(Looper.getMainLooper())
    private val update = Runnable { showLatest() }
    private var service: FrustLongTaskService? = null

    private val lock = Any()
    private var task: Task? = null
    private var updatePending = false
    private var lastShownMs = 0L

    /**
     * Whether the app may run a foreground service of the type this Android version uses.
     *
     * An app that opted out of foreground services does not hold `FOREGROUND_SERVICE`, and
     * its service must never be started: `startForeground` would throw, and the system
     * then crashes the app whether the service stops or not.
     */
    @JvmStatic
    fun available(context: Context): Int {
        if (!holds(context, Manifest.permission.FOREGROUND_SERVICE)) return GRANT_NONE
        val permission = when {
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM ->
                Manifest.permission.FOREGROUND_SERVICE_MEDIA_PROCESSING
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE ->
                Manifest.permission.FOREGROUND_SERVICE_DATA_SYNC
            else -> return GRANT_LONG
        }
        return if (holds(context, permission)) GRANT_LONG else GRANT_NONE
    }

    private fun holds(context: Context, permission: String): Boolean =
        context.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED

    /**
     * Record task [id] and start the service. Returns whether the start was accepted; the
     * system can still refuse later, through [nativeOnLongTaskRefused]. A null
     * `ComponentName` means the app removed the service from its manifest.
     */
    @JvmStatic
    fun begin(context: Context, id: Long, title: String, subtitle: String?): Boolean {
        if (available(context) == GRANT_NONE) {
            logRefusal("the foreground service", "permission not declared")
            return false
        }
        synchronized(lock) { task = Task(id, title, subtitle) }
        var failure: Exception? = null
        val started = try {
            context.startForegroundService(
                Intent(context, FrustLongTaskService::class.java),
            ) != null
        } catch (e: Exception) {
            failure = e
            false
        }
        if (started) return true
        synchronized(lock) { task = null }
        logRefusal("startForegroundService", failure?.javaClass?.name ?: "no component")
        return false
    }

    @JvmStatic
    fun setProgress(id: Long, done: Long, total: Long) {
        // In floating point, because `done * 1000` can overflow for byte counts.
        val permille = if (total <= 0) {
            -1
        } else {
            (done.coerceIn(0, total).toDouble() / total * 1000).toInt()
        }
        change(id) { it.copy(permille = permille) }
    }

    @JvmStatic
    fun setText(id: Long, title: String, subtitle: String?) {
        change(id) { it.copy(title = title, subtitle = subtitle) }
    }

    /**
     * Forget task [id] and stop the service, unless a newer task already uses it.
     * [context] and [success] are part of the JNI contract, and unused.
     */
    @Suppress("UNUSED_PARAMETER")
    @JvmStatic
    fun finish(context: Context, id: Long, success: Boolean) {
        mainHandler.post {
            val idle = synchronized(lock) {
                if (task?.id == id) clearLocked()
                task == null
            }
            if (idle) service?.stopIfForeground()
        }
    }

    @JvmStatic
    external fun nativeOnLongTaskStop(id: Long, reason: Int)

    @JvmStatic
    external fun nativeOnLongTaskRefused(id: Long)

    internal fun attach(instance: FrustLongTaskService) {
        service = instance
    }

    internal fun detach(instance: FrustLongTaskService) {
        if (service === instance) service = null
    }

    internal fun current(): Task? = synchronized(lock) { task }

    /** The task to put in a notification posted now, which counts against the rate. */
    internal fun taskToShow(): Task? = synchronized(lock) {
        lastShownMs = SystemClock.uptimeMillis()
        task
    }

    /** The user pressed Cancel for task [id]. It stays live until the app finishes it. */
    internal fun cancelled(id: Long) {
        if (current()?.id == id) nativeOnLongTaskStop(id, STOP_USER_CANCELLED)
    }

    /** The system's time for the service ran out. */
    internal fun expired() {
        takeTask()?.let { nativeOnLongTaskStop(it.id, STOP_EXPIRED) }
    }

    /** The system refused the service after [begin] had returned true. */
    internal fun refused(cause: Exception) {
        logRefusal("startForeground", cause.javaClass.name)
        takeTask()?.let { nativeOnLongTaskRefused(it.id) }
    }

    private fun takeTask(): Task? = synchronized(lock) { task.also { clearLocked() } }

    private fun clearLocked() {
        task = null
        mainHandler.removeCallbacks(update)
        updatePending = false
    }

    /** Apply [edit] to task [id] and schedule one update carrying the latest values. */
    private fun change(id: Long, edit: (Task) -> Task) {
        synchronized(lock) {
            val old = task?.takeIf { it.id == id } ?: return
            val new = edit(old)
            if (new == old) return
            task = new
            if (updatePending) return
            updatePending = true
            val wait = lastShownMs + UPDATE_INTERVAL_MS - SystemClock.uptimeMillis()
            mainHandler.postDelayed(update, wait.coerceAtLeast(0))
        }
    }

    private fun showLatest() {
        synchronized(lock) { updatePending = false }
        service?.refresh()
    }

    private fun logRefusal(what: String, reason: String) {
        Log.w(TAG, "frust-background-task: long task: $what was refused ($reason)")
    }
}
