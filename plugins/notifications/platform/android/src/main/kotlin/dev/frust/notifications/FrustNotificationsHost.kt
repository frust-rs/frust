package dev.frust.notifications

import android.app.Activity
import android.app.AlarmManager
import android.app.Application
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.os.Bundle
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import androidx.core.app.NotificationCompat
import org.json.JSONException
import org.json.JSONObject

/**
 * The Android half of `frust-notifications`, reached from Rust over JNI
 * (`plugins/notifications/src/android.rs`).
 *
 * The `@JvmStatic` calls may come from any thread and answer one of the status codes
 * below. [lock] serializes them with a firing alarm, so a cancelled or replaced schedule
 * is never posted. Nothing here logs a title, a body or a payload.
 */
object FrustNotificationsHost {
    // Twins of the constants in `src/android.rs`.
    private const val OK = 0
    private const val PERMISSION_DENIED = 1
    private const val UNKNOWN_CHANNEL = 2
    private const val INVALID_CHANNEL = 3
    private const val FAILED = 4

    /** Private to this plugin: the content intent's extras, read back by [deliverTap]. */
    private const val EXTRA_TAP_ID = "dev.frust.notifications.tap.id"
    private const val EXTRA_TAP_PAYLOAD = "dev.frust.notifications.tap.payload"

    /** Keeps this plugin's ids apart from ids other code posts in the same app. */
    private const val TAG = "frust.notifications"
    private const val DEFAULT_CHANNEL_ID = "frust_notifications_default"
    private const val DEFAULT_CHANNEL_NAME = "Notifications"
    private const val PREFS_FILE = "frust.notifications"
    private const val PENDING_KEY_PREFIX = "frust.notifications.pending."

    /** Clock rounding allowed before a firing alarm counts as early. */
    private const val EARLY_SLACK_MS = 1_000L
    private const val LOG_TAG = "frust"

    private val lock = Any()
    private var started = false

    private class Note(
        val title: String,
        val body: String,
        val payload: String?,
        val channel: String?,
        val smallIcon: String?,
    )

    /**
     * A pending schedule. [at] is epoch milliseconds when [wallClock], else
     * `elapsedRealtime` milliseconds, which mean something within boot [boot] only.
     */
    private class Pending(val note: Note, val wallClock: Boolean, val at: Long, val boot: Int) {
        fun remaining(): Long =
            at - if (wallClock) System.currentTimeMillis() else SystemClock.elapsedRealtime()
    }

    @JvmStatic
    fun createChannel(context: Context, id: String, name: String, importance: Int): Int =
        guarded("createChannel") {
            if (id.isEmpty() || name.isEmpty()) return@guarded INVALID_CHANNEL
            manager(context).createNotificationChannel(NotificationChannel(id, name, importance))
            OK
        }

    @JvmStatic
    fun show(
        context: Context,
        id: Int,
        title: String,
        body: String,
        payload: String?,
        channel: String?,
        smallIcon: String?,
    ): Int = guarded("show") {
        val note = Note(title, body, payload, channel, smallIcon)
        val status = check(context, note)
        if (status != OK) return@guarded status
        // The id is in use by at most one notification: this one replaces a pending one.
        if (!forget(context, id)) return@guarded FAILED
        post(context, id, note)
        OK
    }

    /** [millis] is epoch milliseconds when [wallClock], else a delay from now. */
    @JvmStatic
    fun schedule(
        context: Context,
        id: Int,
        title: String,
        body: String,
        payload: String?,
        channel: String?,
        smallIcon: String?,
        wallClock: Boolean,
        millis: Long,
    ): Int = guarded("schedule") {
        val note = Note(title, body, payload, channel, smallIcon)
        val status = check(context, note)
        if (status != OK) return@guarded status
        val at = if (wallClock) {
            millis
        } else {
            val now = SystemClock.elapsedRealtime()
            now + millis.coerceAtMost(Long.MAX_VALUE - now)
        }
        val pending = Pending(note, wallClock, at, bootCount(context))
        // `commit`, not `apply`, throughout: the alarm outlives this process, so what it
        // will read must be on disk before it is armed.
        if (!prefs(context).edit().putString(key(id), encode(pending)).commit()) {
            return@guarded FAILED
        }
        try {
            arm(context, id, pending)
        } catch (e: RuntimeException) {
            forget(context, id)
            throw e
        }
        OK
    }

    @JvmStatic
    fun cancel(context: Context, id: Int): Int = guarded("cancel") {
        val forgotten = forget(context, id)
        manager(context).cancel(TAG, id)
        if (forgotten) OK else FAILED
    }

    @JvmStatic
    fun cancelAll(context: Context): Int = guarded("cancelAll") {
        val prefs = prefs(context)
        pendingIds(prefs).forEach { disarm(context, it) }
        val cleared = prefs.edit().clear().commit()
        manager(context).cancelAll()
        if (cleared) OK else FAILED
    }

    /** Runs in the app's Rust library; takes all it needs, so no surface has to exist. */
    @JvmStatic
    private external fun nativeOnTap(id: Int, payload: String?)

    /** Called once, by [FrustNotificationsInitProvider]. */
    internal fun onProcessStart(context: Context) {
        if (started) return
        started = true
        (context as? Application)?.registerActivityLifecycleCallbacks(tapObserver)
        // Off the main thread: this reads a file and may make one binder call per schedule.
        Thread({ guarded("rearm") { rearm(context) } }, "frust-notifications-rearm").start()
    }

    /** An alarm for [id] went off. */
    internal fun fire(context: Context, id: Int) {
        guarded("fire") {
            val pending = decode(prefs(context).getString(key(id), null)) ?: return@guarded OK
            // The broadcast of a schedule that was replaced while it was on its way.
            if (pending.remaining() > EARLY_SLACK_MS) {
                arm(context, id, pending)
                return@guarded OK
            }
            forget(context, id)
            val status = check(context, pending.note)
            if (status == OK) {
                post(context, id, pending.note)
            } else {
                Log.w(LOG_TAG, "frust-notifications: scheduled notification $id dropped ($status)")
            }
            status
        }
    }

    /** Logs the class name only: an exception message may quote what was posted. */
    private fun guarded(what: String, block: () -> Int): Int = synchronized(lock) {
        try {
            block()
        } catch (e: RuntimeException) {
            Log.w(LOG_TAG, "frust-notifications: $what failed (${e.javaClass.name})")
            FAILED
        }
    }

    // Posting

    /** Whether [note] can be posted now; creates the default channel when it needs it. */
    private fun check(context: Context, note: Note): Int {
        val manager = manager(context)
        if (!manager.areNotificationsEnabled()) return PERMISSION_DENIED
        val id = note.channel ?: DEFAULT_CHANNEL_ID
        if (manager.getNotificationChannel(id) != null) return OK
        if (note.channel != null) return UNKNOWN_CHANNEL
        manager.createNotificationChannel(
            NotificationChannel(id, DEFAULT_CHANNEL_NAME, NotificationManager.IMPORTANCE_DEFAULT),
        )
        return OK
    }

    private fun post(context: Context, id: Int, note: Note) {
        val notification = NotificationCompat.Builder(context, note.channel ?: DEFAULT_CHANNEL_ID)
            .setSmallIcon(smallIcon(context, note.smallIcon))
            .setContentTitle(note.title)
            .setContentText(note.body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(note.body))
            .setContentIntent(contentIntent(context, id, note.payload))
            .setAutoCancel(true)
            .build()
        manager(context).notify(TAG, id, notification)
    }

    private fun smallIcon(context: Context, name: String?): Int {
        val named = name?.let {
            context.resources.getIdentifier(it, "drawable", context.packageName)
        } ?: 0
        if (named != 0) return named
        if (name != null) {
            Log.w(LOG_TAG, "frust-notifications: no drawable `$name`; using the app icon")
        }
        val app = context.applicationInfo.icon
        return if (app != 0) app else android.R.drawable.sym_def_app_icon
    }

    /**
     * Opens the launcher Activity with the tap's extras.
     *
     * `CLEAR_TOP | SINGLE_TOP` hands the extras to the running Activity even when another
     * one is above it in the task; the launch intent alone would only bring the task to
     * the front and lose the tap. Nothing but extras is added, because a changed action,
     * data or identifier would become the task's root intent and make the launcher icon
     * stack a second instance.
     */
    private fun contentIntent(context: Context, id: Int, payload: String?): PendingIntent? {
        val intent = context.packageManager.getLaunchIntentForPackage(context.packageName)
            ?: return null
        intent.addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        intent.putExtra(EXTRA_TAP_ID, id)
        if (payload != null) intent.putExtra(EXTRA_TAP_PAYLOAD, payload)
        return PendingIntent.getActivity(
            context,
            id,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    // Scheduling

    /** Inexact, and needs no permission. Replaces the alarm already set for [id]. */
    private fun arm(context: Context, id: Int, pending: Pending) {
        val type = if (pending.wallClock) {
            AlarmManager.RTC_WAKEUP
        } else {
            AlarmManager.ELAPSED_REALTIME_WAKEUP
        }
        alarms(context).setAndAllowWhileIdle(type, pending.at, alarmIntent(context, id))
    }

    private fun disarm(context: Context, id: Int) = alarms(context).cancel(alarmIntent(context, id))

    private fun alarmIntent(context: Context, id: Int): PendingIntent = PendingIntent.getBroadcast(
        context,
        id,
        Intent(context, FrustNotificationsReceiver::class.java)
            .putExtra(FrustNotificationsReceiver.EXTRA_ID, id),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    /** Drops the schedule [id], if any; false if that did not reach the disk. */
    private fun forget(context: Context, id: Int): Boolean {
        val prefs = prefs(context)
        if (!prefs.contains(key(id))) return true
        disarm(context, id)
        return prefs.edit().remove(key(id)).commit()
    }

    /**
     * Sets every pending alarm again: a force stop clears them. One that came due
     * meanwhile fires at once. A schedule from an earlier boot is dropped.
     */
    private fun rearm(context: Context): Int {
        val prefs = prefs(context)
        val ids = pendingIds(prefs)
        if (ids.isEmpty()) return OK
        val boot = bootCount(context)
        for (id in ids) {
            val pending = decode(prefs.getString(key(id), null))
            if (pending == null || pending.boot != boot) {
                forget(context, id)
            } else {
                arm(context, id, pending)
            }
        }
        return OK
    }

    private fun pendingIds(prefs: SharedPreferences): List<Int> = prefs.all.keys.mapNotNull {
        if (it.startsWith(PENDING_KEY_PREFIX)) {
            it.removePrefix(PENDING_KEY_PREFIX).toIntOrNull()
        } else {
            null
        }
    }

    private fun encode(pending: Pending): String = JSONObject()
        .put("title", pending.note.title)
        .put("body", pending.note.body)
        .putOpt("payload", pending.note.payload)
        .putOpt("channel", pending.note.channel)
        .putOpt("smallIcon", pending.note.smallIcon)
        .put("wallClock", pending.wallClock)
        .put("at", pending.at)
        .put("boot", pending.boot)
        .toString()

    /** Null for a missing or unreadable entry. */
    private fun decode(text: String?): Pending? {
        if (text == null) return null
        return try {
            val json = JSONObject(text)
            fun optional(name: String) = if (json.has(name)) json.getString(name) else null
            Pending(
                Note(
                    json.getString("title"),
                    json.getString("body"),
                    optional("payload"),
                    optional("channel"),
                    optional("smallIcon"),
                ),
                json.getBoolean("wallClock"),
                json.getLong("at"),
                json.getInt("boot"),
            )
        } catch (_: JSONException) {
            null
        }
    }

    private fun key(id: Int): String = PENDING_KEY_PREFIX + id

    private fun prefs(context: Context): SharedPreferences =
        context.getSharedPreferences(PREFS_FILE, Context.MODE_PRIVATE)

    private fun bootCount(context: Context): Int =
        Settings.Global.getInt(context.contentResolver, Settings.Global.BOOT_COUNT, 0)

    private fun manager(context: Context): NotificationManager =
        context.getSystemService(NotificationManager::class.java)

    private fun alarms(context: Context): AlarmManager =
        context.getSystemService(AlarmManager::class.java)

    // Taps

    /**
     * `onActivityPostCreated`, not `onActivityCreated`: `FrustActivity` loads the native
     * library after `super.onCreate` has already dispatched the latter. A new intent has
     * no callback of its own but is always followed by a resume.
     */
    private val tapObserver = object : Application.ActivityLifecycleCallbacks {
        override fun onActivityPostCreated(activity: Activity, savedInstanceState: Bundle?) =
            deliverTap(activity, recreated = savedInstanceState != null)

        override fun onActivityResumed(activity: Activity) = deliverTap(activity, recreated = false)

        override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) = Unit

        override fun onActivityStarted(activity: Activity) = Unit

        override fun onActivityPaused(activity: Activity) = Unit

        override fun onActivityStopped(activity: Activity) = Unit

        override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) = Unit

        override fun onActivityDestroyed(activity: Activity) = Unit
    }

    /**
     * Reports the tap in [activity]'s intent, once: the extras are removed from it.
     *
     * The system keeps its own copy of the intent and hands it back, extras included,
     * when it recreates the Activity after its process died or starts it from Recents.
     * Those taps were reported already, so they are removed without a report.
     */
    private fun deliverTap(activity: Activity, recreated: Boolean) {
        try {
            val intent = activity.intent ?: return
            if (!intent.hasExtra(EXTRA_TAP_ID)) return
            val replayed = recreated ||
                intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
            if (!replayed) {
                nativeOnTap(
                    intent.getIntExtra(EXTRA_TAP_ID, 0),
                    intent.getStringExtra(EXTRA_TAP_PAYLOAD),
                )
            }
            intent.removeExtra(EXTRA_TAP_ID)
            intent.removeExtra(EXTRA_TAP_PAYLOAD)
        } catch (_: UnsatisfiedLinkError) {
            // The library is not loaded yet; the extras stay for the next callback.
            Log.d(LOG_TAG, "frust-notifications: a tap waits for the native library")
        } catch (e: RuntimeException) {
            // The launcher Activity is exported: another app may send unreadable extras.
            Log.w(LOG_TAG, "frust-notifications: unreadable intent (${e.javaClass.name})")
        }
    }
}
