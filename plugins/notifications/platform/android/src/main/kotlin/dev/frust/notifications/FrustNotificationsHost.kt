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
import android.net.Uri
import android.os.Bundle
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import androidx.core.app.NotificationCompat
import dev.frust.FrustNativeLibrary
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.util.UUID

/**
 * The Android half of `frust-notifications`, reached from Rust over JNI
 * (`plugins/notifications/src/android.rs`).
 *
 * The public `@JvmStatic` calls may come from any thread and answer one of the status
 * codes below. [lock] serializes them with a firing alarm, so a cancelled or replaced schedule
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

    /**
     * Only on an action's intent, beside the two above: the action, where the
     * notification was posted, and whether it stays when the action is tapped. A remote
     * notification's `data` is its payload, so it needs no extra of its own.
     */
    private const val EXTRA_ACTION_ID = "dev.frust.notifications.action.id"
    private const val EXTRA_SLOT_TAG = "dev.frust.notifications.action.slot.tag"
    private const val EXTRA_SLOT_ID = "dev.frust.notifications.action.slot.id"
    private const val EXTRA_KEEPS = "dev.frust.notifications.action.keeps"

    /** Only on a foreground action's intent: it was built as one, whatever is stored now. */
    private const val EXTRA_FOREGROUND = "dev.frust.notifications.action.foreground"

    /**
     * On every pending intent: this install's secret. The launcher Activity is exported,
     * so an action is believed only from an intent that carries it.
     */
    private const val EXTRA_TOKEN = "dev.frust.notifications.token"

    /** Keeps this plugin's ids apart from ids other code posts in the same app. */
    private const val TAG = "frust.notifications"
    private const val DEFAULT_CHANNEL_ID = "frust_notifications_default"
    private const val DEFAULT_CHANNEL_NAME = "Notifications"
    private const val PREFS_FILE = "frust.notifications"
    private const val PENDING_KEY_PREFIX = "frust.notifications.pending."

    /** In [PREFS_FILE]: the id of the latest notification posted under each tag. */
    private const val TAGGED_KEY_PREFIX = "frust.notifications.tagged."

    /** A file of its own: [cancelAll] clears [PREFS_FILE], and categories outlive it. */
    private const val CATEGORY_PREFS_FILE = "frust.notifications.categories"
    private const val CATEGORIES_KEY = "frust.notifications.categories"

    /** A file of its own too: the token and the code counter outlive [cancelAll]. */
    private const val IDENTITY_PREFS_FILE = "frust.notifications.identity"
    private const val TOKEN_KEY = "token"
    private const val NEXT_CODE_KEY = "next"

    /** In [IDENTITY_PREFS_FILE]: the first request code of each slot's block. */
    private const val CODE_KEY_PREFIX = "code."

    /** Request codes start high, clear of the small numbers apps choose as ids. */
    private const val FIRST_CODE = 1 shl 30
    private const val GROUP_PREFIX = "frust.notifications.thread."
    private const val ACTION_SCHEME = "frust-notifications-action"

    /** Android shows no more buttons than this; later actions of a category are dropped. */
    private const val MAX_ACTIONS = 3

    /** One request code for the content intent and one for each button. */
    private const val CODES_PER_SLOT = MAX_ACTIONS + 1

    /** Twin of `NotificationId::REMOTE` in `src/types.rs`. */
    private const val REMOTE_ID = Int.MIN_VALUE

    /** Clock rounding allowed before a firing alarm counts as early. */
    private const val EARLY_SLACK_MS = 1_000L

    /**
     * How long after a post a slot counts as shown although the system does not list it
     * yet: `notify` is asynchronous in the system server.
     */
    private const val JUST_POSTED_MS = 5_000L
    private const val LOG_TAG = "frust"

    private val lock = Any()
    private var started = false

    /** By [codeKey], the latest post of this process to a slot. Guarded by [lock]. */
    private val posts = HashMap<String, Post>()

    /** Numbers every post of this process, so no [Post.sequence] repeats. Guarded by [lock]. */
    private var lastSequence = 0L

    /** [at] is `elapsedRealtime` milliseconds. */
    private class Post(val sequence: Long, val at: Long)

    private class Note(
        val title: String,
        val body: String,
        val payload: String?,
        val channel: String?,
        val smallIcon: String?,
        val category: String?,
        val tag: String?,
        val thread: String?,
    )

    /**
     * Where a notification is posted: `notify(tag, id)`. A tagged one is posted under its
     * tag alone, so that a later one with the same tag replaces it.
     */
    private class Slot(val tag: String, val id: Int)

    private class Button(
        val id: String,
        val title: String,
        val foreground: Boolean,
        val authenticationRequired: Boolean,
        val keeps: Boolean,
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

    /**
     * [categories] is a JSON array of `{id, actions: [{id, title, foreground,
     * authentication, keeps}]}`, stored so that a process with no UI has it too.
     */
    @JvmStatic
    fun setCategories(context: Context, categories: String): Int = guarded("setCategories") {
        val prefs = context.getSharedPreferences(CATEGORY_PREFS_FILE, Context.MODE_PRIVATE)
        if (prefs.edit().putString(CATEGORIES_KEY, categories).commit()) OK else FAILED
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
        category: String?,
        tag: String?,
        thread: String?,
    ): Int = guarded("show") {
        val note = Note(title, body, payload, channel, smallIcon, category, tag, thread)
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
        category: String?,
        tag: String?,
        thread: String?,
        wallClock: Boolean,
        millis: Long,
    ): Int = guarded("schedule") {
        val note = Note(title, body, payload, channel, smallIcon, category, tag, thread)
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
        dropTagged(context, id, keep = null)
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

    // These run in the app's Rust library and take all they need, so no surface has to
    // exist.

    @JvmStatic
    private external fun nativeOnTap(id: Int, payload: String?)

    @JvmStatic
    private external fun nativeOnActionTap(id: Int, actionId: String, payload: String?)

    /**
     * Blocks for up to [budgetMillis] while the app's background handler runs; true if
     * it returned in that time.
     */
    @JvmStatic
    private external fun nativeOnBackgroundAction(
        id: Int,
        actionId: String,
        payload: String?,
        budgetMillis: Long,
    ): Boolean

    /**
     * `FrustNativeLibrary.ensureLoaded`, for this plugin's other Gradle module, which
     * does not depend on the embedding.
     */
    fun ensureLibraryLoaded(context: Context) = FrustNativeLibrary.ensureLoaded(context)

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
        val slot = slotOf(note.tag, id)
        // The id is in use by at most one notification, wherever that one was posted.
        // Remote notifications all share one id, and differ by their tags.
        if (id != REMOTE_ID) {
            if (note.tag != null) manager(context).cancel(TAG, id)
            dropTagged(context, id, keep = note.tag)
        }
        val builder = NotificationCompat.Builder(context, note.channel ?: DEFAULT_CHANNEL_ID)
            .setSmallIcon(smallIcon(context, note.smallIcon))
            .setContentTitle(note.title)
            .setContentText(note.body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(note.body))
            .setContentIntent(contentIntent(context, slot, id, note.payload))
            .setAutoCancel(true)
        if (note.thread != null) builder.setGroup(GROUP_PREFIX + note.thread)
        buttons(context, note.category).forEachIndexed { index, button ->
            val intent = actionIntent(context, slot, index + 1, button, id, note.payload)
                ?: return@forEachIndexed
            builder.addAction(
                NotificationCompat.Action.Builder(0, button.title, intent)
                    // Honoured from API 31; below that the action runs on a locked device.
                    .setAuthenticationRequired(button.authenticationRequired)
                    .build(),
            )
        }
        if (note.tag != null) {
            val index = prefs(context)
            val key = TAGGED_KEY_PREFIX + note.tag
            if (!index.contains(key) || index.getInt(key, 0) != id) {
                index.edit().putInt(key, id).apply()
            }
        }
        manager(context).notify(slot.tag, slot.id, builder.build())
        posts[codeKey(slot)] = Post(++lastSequence, SystemClock.elapsedRealtime())
        try {
            prune(context)
        } catch (e: RuntimeException) {
            Log.w(LOG_TAG, "frust-notifications: a cleanup failed (${e.javaClass.name})")
        }
    }

    private fun slotOf(tag: String?, id: Int): Slot =
        tag?.let { Slot("$TAG.tag:$it", 0) } ?: Slot(TAG, id)

    /**
     * Forgets the slots that hold no shown notification, await no schedule and were not
     * posted within [JUST_POSTED_MS], so that the tag index, the request codes and
     * [posts] stay as small as what can still be shown or cancelled. A slot that can
     * still appear must not be forgotten: [cancel] and a re-post under another tag find
     * a tagged notification through the index alone.
     */
    private fun prune(context: Context) {
        val index = prefs(context)
        val identity = identity(context)
        val now = SystemClock.elapsedRealtime()
        val live = posts.filterValues { now - it.at < JUST_POSTED_MS }.keys.toMutableSet()
        for (shown in manager(context).activeNotifications) {
            val tag = shown.tag ?: continue
            live.add(codeKey(Slot(tag, shown.id)))
        }
        for (id in pendingIds(index)) {
            val pending = decode(index.getString(key(id), null)) ?: continue
            live.add(codeKey(slotOf(pending.note.tag, id)))
        }
        val tags = index.all.keys.filter {
            it.startsWith(TAGGED_KEY_PREFIX) &&
                codeKey(slotOf(it.removePrefix(TAGGED_KEY_PREFIX), 0)) !in live
        }
        if (tags.isNotEmpty()) {
            index.edit().apply { tags.forEach { remove(it) } }.apply()
        }
        val codes = identity.all.keys.filter { it.startsWith(CODE_KEY_PREFIX) && it !in live }
        if (codes.isNotEmpty()) {
            identity.edit().apply { codes.forEach { remove(it) } }.apply()
        }
        posts.keys.removeAll { it !in live }
    }

    // Identity

    /** Names [slot] in [IDENTITY_PREFS_FILE]; the tag is encoded, a sender may choose it. */
    private fun codeKey(slot: Slot): String = "$CODE_KEY_PREFIX${slot.id}/${Uri.encode(slot.tag)}"

    /**
     * The request code of [slot]'s content intent ([button] 0) or of one of its buttons.
     *
     * Pending intents built on the launch intent are told apart by this number alone, so
     * it is never derived from the tag's text: each slot takes a block from a persisted
     * counter and keeps it for as long as it is remembered. The write of a new block is
     * on disk before the code is used, so a later process does not hand it out again.
     */
    private fun requestCode(context: Context, slot: Slot, button: Int): Int {
        val identity = identity(context)
        val key = codeKey(slot)
        if (identity.contains(key)) return identity.getInt(key, 0) + button
        // Only a counter that has gone all the way round can meet a block in use.
        val used = identity.all.filterKeys { it.startsWith(CODE_KEY_PREFIX) }.values.toSet()
        var block = identity.getInt(NEXT_CODE_KEY, FIRST_CODE)
        while (block in used) block = blockAfter(block)
        identity.edit().putInt(key, block).putInt(NEXT_CODE_KEY, blockAfter(block)).commit()
        return block + button
    }

    private fun blockAfter(block: Int): Int =
        if (block > Int.MAX_VALUE - 2 * CODES_PER_SLOT) FIRST_CODE else block + CODES_PER_SLOT

    /** Random, made on first use and kept for the life of the install. */
    private fun token(context: Context): String = synchronized(lock) {
        val identity = identity(context)
        identity.getString(TOKEN_KEY, null) ?: UUID.randomUUID().toString().also {
            identity.edit().putString(TOKEN_KEY, it).commit()
        }
    }

    /** Whether this plugin built [intent]. */
    private fun hasToken(context: Context, intent: Intent): Boolean =
        intent.getStringExtra(EXTRA_TOKEN) == token(context)

    private fun identity(context: Context): SharedPreferences =
        context.getSharedPreferences(IDENTITY_PREFS_FILE, Context.MODE_PRIVATE)

    /** Removes the tagged notifications posted as [id], except the one tagged [keep]. */
    private fun dropTagged(context: Context, id: Int, keep: String?) {
        val prefs = prefs(context)
        val stale = prefs.all.filter { (key, value) ->
            key.startsWith(TAGGED_KEY_PREFIX) && value == id &&
                key.removePrefix(TAGGED_KEY_PREFIX) != keep
        }.keys
        if (stale.isEmpty()) return
        val editor = prefs.edit()
        for (key in stale) {
            manager(context).cancel("$TAG.tag:${key.removePrefix(TAGGED_KEY_PREFIX)}", 0)
            editor.remove(key)
        }
        editor.apply()
    }

    /** The first [MAX_ACTIONS] actions of the stored category [id], in order. */
    private fun buttons(context: Context, id: String?): List<Button> {
        if (id == null) return emptyList()
        val text = context.getSharedPreferences(CATEGORY_PREFS_FILE, Context.MODE_PRIVATE)
            .getString(CATEGORIES_KEY, null) ?: return emptyList()
        return try {
            val categories = JSONArray(text)
            val actions = (0 until categories.length())
                .map { categories.getJSONObject(it) }
                .firstOrNull { it.getString("id") == id }
                ?.getJSONArray("actions")
                ?: return emptyList()
            (0 until minOf(actions.length(), MAX_ACTIONS)).map {
                val action = actions.getJSONObject(it)
                Button(
                    action.getString("id"),
                    action.getString("title"),
                    action.getBoolean("foreground"),
                    action.getBoolean("authentication"),
                    action.getBoolean("keeps"),
                )
            }
        } catch (e: JSONException) {
            Log.w(LOG_TAG, "frust-notifications: unreadable categories (${e.javaClass.name})")
            emptyList()
        }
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
     * The launcher Activity's intent, carrying a tap's extras.
     *
     * `CLEAR_TOP | SINGLE_TOP` hands the extras to the running Activity even when another
     * one is above it in the task; the launch intent alone would only bring the task to
     * the front and lose the tap. Nothing but extras is added, because a changed action,
     * data or identifier would become the task's root intent and make the launcher icon
     * stack a second instance. Pending intents built on it are therefore told apart by
     * [requestCode] alone.
     */
    private fun launchIntent(context: Context, id: Int, payload: String?): Intent? {
        val intent = context.packageManager.getLaunchIntentForPackage(context.packageName)
            ?: return null
        intent.addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        intent.putExtra(EXTRA_TAP_ID, id)
        intent.putExtra(EXTRA_TOKEN, token(context))
        if (payload != null) intent.putExtra(EXTRA_TAP_PAYLOAD, payload)
        return intent
    }

    /** Opens the app for a tap on the notification itself. */
    private fun contentIntent(
        context: Context,
        slot: Slot,
        id: Int,
        payload: String?,
    ): PendingIntent? {
        val intent = launchIntent(context, id, payload) ?: return null
        return PendingIntent.getActivity(
            context,
            requestCode(context, slot, 0),
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    /**
     * A foreground action opens the launcher Activity itself, never through a component
     * that would then start one (Android 12 forbids that). Any other action is a
     * broadcast to [FrustNotificationsActionReceiver].
     */
    private fun actionIntent(
        context: Context,
        slot: Slot,
        number: Int,
        button: Button,
        id: Int,
        payload: String?,
    ): PendingIntent? {
        val intent = if (button.foreground) {
            launchIntent(context, id, payload)?.putExtra(EXTRA_FOREGROUND, true) ?: return null
        } else {
            Intent(context, FrustNotificationsActionReceiver::class.java)
                // Part of the intent's identity, which extras are not.
                .setData(Uri.fromParts(ACTION_SCHEME, "${slot.id}/$number/${slot.tag}", null))
                .putExtra(EXTRA_TAP_ID, id)
                .putExtra(EXTRA_TOKEN, token(context))
                .apply { if (payload != null) putExtra(EXTRA_TAP_PAYLOAD, payload) }
        }
        intent.putExtra(EXTRA_ACTION_ID, button.id)
            .putExtra(EXTRA_SLOT_TAG, slot.tag)
            .putExtra(EXTRA_SLOT_ID, slot.id)
            .putExtra(EXTRA_KEEPS, button.keeps)
        val code = requestCode(context, slot, number)
        return if (button.foreground) {
            PendingIntent.getActivity(
                context,
                code,
                intent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
        } else {
            PendingIntent.getBroadcast(
                context,
                code,
                intent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
        }
    }

    // Actions

    /**
     * Removes the notification whose action [intent] reports, unless it stays. With
     * [postsAtReceipt], from [postsBeforeAction], one posted to the same slot since then
     * stays too: the app's handler may have replaced the notification it was run for.
     */
    internal fun cancelActedOn(context: Context, intent: Intent, postsAtReceipt: Long? = null) {
        if (intent.getBooleanExtra(EXTRA_KEEPS, false)) return
        val slot = actedOn(intent) ?: return
        // The launcher Activity is exported: only this plugin's own tags are touched.
        if (!slot.tag.startsWith(TAG)) return
        synchronized(lock) {
            if (postsAtReceipt != null && postsAtReceipt != postsTo(slot)) return
            manager(context).cancel(slot.tag, slot.id)
        }
    }

    /** What [cancelActedOn] compares, read before the action's handler runs. */
    internal fun postsBeforeAction(intent: Intent): Long = synchronized(lock) {
        actedOn(intent)?.let { postsTo(it) } ?: 0L
    }

    /** The number of the latest post to [slot], or 0. */
    private fun postsTo(slot: Slot): Long = posts[codeKey(slot)]?.sequence ?: 0L

    private fun actedOn(intent: Intent): Slot? {
        val tag = intent.getStringExtra(EXTRA_SLOT_TAG) ?: return null
        return Slot(tag, intent.getIntExtra(EXTRA_SLOT_ID, 0))
    }

    /** Whether [intent] is one [actionIntent] built for this install. */
    internal fun isAction(context: Context, intent: Intent): Boolean =
        intent.hasExtra(EXTRA_ACTION_ID) && hasToken(context, intent)

    /**
     * Runs the app's background handler on the action in [intent], and returns whether
     * it completed. The native library has to be loaded. Blocks, so never on the main
     * thread; takes no [lock], because the handler may call back into this object from
     * its own thread.
     */
    internal fun runBackgroundAction(intent: Intent, budgetMillis: Long): Boolean {
        return nativeOnBackgroundAction(
            intent.getIntExtra(EXTRA_TAP_ID, 0),
            intent.getStringExtra(EXTRA_ACTION_ID) ?: return false,
            intent.getStringExtra(EXTRA_TAP_PAYLOAD),
            budgetMillis,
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
            .putExtra(FrustNotificationsReceiver.EXTRA_ID, id)
            .putExtra(EXTRA_TOKEN, token(context)),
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
        .putOpt("category", pending.note.category)
        .putOpt("tag", pending.note.tag)
        .putOpt("thread", pending.note.thread)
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
                    optional("category"),
                    optional("tag"),
                    optional("thread"),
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
     * An action is reported, and its notification cancelled, only from an intent with
     * this install's token that was built for a foreground action. The categories stored
     * now are not asked: the app may have replaced them since the notification was posted.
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
                val id = intent.getIntExtra(EXTRA_TAP_ID, 0)
                val payload = intent.getStringExtra(EXTRA_TAP_PAYLOAD)
                val action = intent.getStringExtra(EXTRA_ACTION_ID)
                if (action == null) {
                    nativeOnTap(id, payload)
                } else if (
                    hasToken(activity, intent) &&
                    intent.getBooleanExtra(EXTRA_FOREGROUND, false)
                ) {
                    // `setAutoCancel` covers a tap on the notification only.
                    cancelActedOn(activity, intent)
                    nativeOnActionTap(id, action, payload)
                } else {
                    Log.w(LOG_TAG, "frust-notifications: an unverified action was ignored")
                }
            }
            intent.removeExtra(EXTRA_TAP_ID)
            intent.removeExtra(EXTRA_TAP_PAYLOAD)
            intent.removeExtra(EXTRA_ACTION_ID)
            intent.removeExtra(EXTRA_SLOT_TAG)
            intent.removeExtra(EXTRA_SLOT_ID)
            intent.removeExtra(EXTRA_KEEPS)
            intent.removeExtra(EXTRA_FOREGROUND)
            intent.removeExtra(EXTRA_TOKEN)
        } catch (_: UnsatisfiedLinkError) {
            // The library is not loaded yet; the extras stay for the next callback.
            Log.d(LOG_TAG, "frust-notifications: a tap waits for the native library")
        } catch (e: RuntimeException) {
            // The launcher Activity is exported: another app may send unreadable extras.
            Log.w(LOG_TAG, "frust-notifications: unreadable intent (${e.javaClass.name})")
        }
    }
}
