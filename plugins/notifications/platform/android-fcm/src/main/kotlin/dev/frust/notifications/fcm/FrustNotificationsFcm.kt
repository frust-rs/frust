package dev.frust.notifications.fcm

import android.app.Activity
import android.app.Application
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.database.Cursor
import android.net.Uri
import android.os.Bundle
import android.util.Log
import com.google.android.gms.common.ConnectionResult
import com.google.android.gms.common.GoogleApiAvailabilityLight
import com.google.android.gms.tasks.Task
import com.google.android.gms.tasks.Tasks
import com.google.firebase.FirebaseApp
import com.google.firebase.FirebaseOptions
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.RemoteMessage
import java.util.concurrent.Executor
import org.json.JSONObject

/**
 * The Firebase Cloud Messaging half of `frust-notifications`, reached from Rust over JNI
 * (`plugins/notifications/src/android.rs`, feature `fcm`).
 *
 * The `@JvmStatic` calls may come from any thread, do not wait for the network and answer
 * [OK] or [FAILED]. Nothing here logs a token, an API key, message content or the text of
 * an exception, which may quote any of them.
 *
 * `getToken` and `deleteToken` are deprecated for `register` and `unregister`, but those
 * yield a Firebase installation id instead of a registration token, and fail unless the
 * app's manifest sets `firebase_messaging_installation_id_enabled`.
 */
object FrustNotificationsFcm {
    // Twins of the base module's codes and of the constants in `src/android.rs`.
    internal const val OK = 0
    private const val FAILED = 4

    /** On every intent Firebase builds for a notification it displayed. */
    private const val EXTRA_MESSAGE_ID = "google.message_id"

    /** Private to this plugin: marks an intent whose tap was reported. */
    private const val EXTRA_TAP_SEEN = "dev.frust.notifications.fcm.tap.seen"
    private const val MAX_CAUSES = 5
    private const val LOG_TAG = "frust"

    private val direct = Executor { it.run() }
    private val lock = Any()

    /** The latest request; the next one starts when it has ended. */
    private var last: Task<*> = Tasks.forResult(null)

    /** The app gave its token up: one still on its way is not reported. */
    private var unregistered = false

    internal val isUnregistered: Boolean
        get() = synchronized(lock) { unregistered }

    /** The token reported since the latest request: Firebase announces a new one twice. */
    private var reported: String? = null

    /**
     * Creates the default [FirebaseApp], unless there is one: the app may use the
     * google-services plugin, and creating it twice throws.
     */
    @JvmStatic
    fun configure(
        context: Context,
        applicationId: String,
        projectId: String,
        apiKey: String,
        senderId: String?,
    ): Int = guarded("configure") {
        val existing = FirebaseApp.getApps(context)
            .firstOrNull { it.name == FirebaseApp.DEFAULT_APP_NAME }
        if (existing == null) {
            val options = FirebaseOptions.Builder()
                .setApplicationId(applicationId)
                .setProjectId(projectId)
                .setApiKey(apiKey)
            if (senderId != null) options.setGcmSenderId(senderId)
            FirebaseApp.initializeApp(context, options.build())
        } else if (existing.options.applicationId != applicationId) {
            Log.w(LOG_TAG, "frust-notifications: the app's own Firebase app is used instead")
        }
    }

    /** Answers later, with [nativeOnToken] or [nativeOnFailure]. */
    @JvmStatic
    @Suppress("DEPRECATION")
    fun requestToken(context: Context): Int = guarded("requestToken") {
        unregistered = false
        reported = null
        enqueue { FirebaseMessaging.getInstance().token }.addOnCompleteListener(direct) { task ->
            if (task.isSuccessful) {
                onToken(task.result)
            } else {
                onRequestFailed(context, task.exception)
            }
        }
    }

    /**
     * No token is reported after this returns, until the next [requestToken]. A failure to
     * delete it is, with [nativeOnFailure]: messages may still be sent to that token.
     */
    @JvmStatic
    @Suppress("DEPRECATION")
    fun deleteToken(context: Context): Int = guarded("deleteToken") {
        unregistered = true
        enqueue { FirebaseMessaging.getInstance().deleteToken() }
            .addOnFailureListener(direct) { error ->
                report(context, "the FCM token could not be deleted", error)
            }
    }

    // These run in the app's Rust library and take all they need, so no surface has to
    // exist.

    @JvmStatic
    private external fun nativeOnToken(token: String)

    @JvmStatic
    private external fun nativeOnFailure(message: String)

    @JvmStatic
    private external fun nativeOnTap(payload: String)

    internal fun onToken(token: String) = synchronized(lock) {
        if (unregistered || token == reported) return@synchronized
        try {
            nativeOnToken(token)
            reported = token
        } catch (_: UnsatisfiedLinkError) {
            // Firebase can start the process without an Activity, which is what loads the
            // library. The app gets the token when it next registers.
            Log.d(LOG_TAG, "frust-notifications: a token came before the native library")
        }
    }

    private fun onRequestFailed(context: Context, error: Throwable?) = synchronized(lock) {
        if (!unregistered) report(context, "FCM registration failed", error)
    }

    /** The app gets the text of [error]; the log gets its class name only. */
    private fun report(context: Context, what: String, error: Throwable?) {
        Log.w(LOG_TAG, "frust-notifications: $what (${error?.javaClass?.name})")
        try {
            nativeOnFailure("$what: ${reason(context, error)}")
        } catch (_: UnsatisfiedLinkError) {
            Log.d(LOG_TAG, "frust-notifications: a failure came before the native library")
        }
    }

    internal fun json(data: Map<String, String>): String = JSONObject(data).toString()

    /** Called once per process, by [FrustNotificationsFcmInitProvider]. */
    internal fun onProcessStart(context: Context) {
        (context as? Application)?.registerActivityLifecycleCallbacks(tapObserver)
    }

    /** Runs [request] after the earlier ones, so a deletion never overtakes a request. */
    private fun <T> enqueue(request: () -> Task<T>): Task<T> {
        val next = last.continueWithTask(direct) { request() }
        last = next
        return next
    }

    /** The messages of [error] and its causes, and the state of Google Play services. */
    private fun reason(context: Context, error: Throwable?): String {
        val messages = generateSequence(error) { it.cause }
            .take(MAX_CAUSES)
            .map { it.message ?: it.javaClass.name }
            .toList()
        // A cause's message is usually quoted by the error that wraps it.
        val text = messages.filterIndexed { index, message ->
            messages.take(index).none { message in it }
        }.joinToString(": ")
        val services = GoogleApiAvailabilityLight.getInstance()
        val status = services.isGooglePlayServicesAvailable(context)
        if (status == ConnectionResult.SUCCESS) return text
        return "Google Play services is not available (${services.getErrorString(status)}): $text"
    }

    /** Logs the class name only: an exception message may quote an option. */
    private fun guarded(what: String, block: () -> Unit): Int = synchronized(lock) {
        try {
            block()
            OK
        } catch (e: RuntimeException) {
            Log.w(LOG_TAG, "frust-notifications: $what failed (${e.javaClass.name})")
            FAILED
        }
    }

    // Taps on a notification Firebase displayed while the app was in the background

    /** The callbacks and their reasons are those of the base module's observer. */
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
     * Reports the tap in [activity]'s intent, once. The system hands the same intent back
     * when it recreates the Activity or starts it from Recents; that is not a tap.
     */
    private fun deliverTap(activity: Activity, recreated: Boolean) {
        try {
            val intent = activity.intent ?: return
            if (!intent.hasExtra(EXTRA_MESSAGE_ID) || intent.hasExtra(EXTRA_TAP_SEEN)) return
            val replayed = recreated ||
                intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
            if (!replayed) {
                // `RemoteMessage` leaves out the extras Firebase adds to the app's data.
                nativeOnTap(json(RemoteMessage(intent.extras ?: Bundle()).data))
            }
            intent.putExtra(EXTRA_TAP_SEEN, true)
        } catch (_: UnsatisfiedLinkError) {
            // The library is not loaded yet; the next callback tries again.
            Log.d(LOG_TAG, "frust-notifications: a tap waits for the native library")
        } catch (e: RuntimeException) {
            // The launcher Activity is exported: another app may send unreadable extras.
            Log.w(LOG_TAG, "frust-notifications: unreadable intent (${e.javaClass.name})")
        }
    }
}

/**
 * Lets [FrustNotificationsFcm] see the first Activity: the system creates a declared
 * `ContentProvider` before `Application.onCreate`. It provides no data.
 */
class FrustNotificationsFcmInitProvider : ContentProvider() {
    override fun onCreate(): Boolean {
        context?.let { FrustNotificationsFcm.onProcessStart(it.applicationContext) }
        return true
    }

    override fun query(
        uri: Uri,
        projection: Array<out String>?,
        selection: String?,
        selectionArgs: Array<out String>?,
        sortOrder: String?,
    ): Cursor? = null

    override fun getType(uri: Uri): String? = null

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null

    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int = 0

    override fun update(
        uri: Uri,
        values: ContentValues?,
        selection: String?,
        selectionArgs: Array<out String>?,
    ): Int = 0
}
