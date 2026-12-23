package dev.frust.notifications.fcm

import android.app.NotificationManager
import android.os.SystemClock
import android.util.Log
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import dev.frust.notifications.FrustNotificationsHost
import dev.frust.notifications.FrustNotificationsInitProvider

/**
 * What Firebase delivers to the app: new tokens and messages.
 *
 * Firebase calls it on a background thread, possibly in a process that has no Activity.
 */
class FrustNotificationsMessagingService : FirebaseMessagingService() {
    // Deprecated for `onRegistered`, which receives an installation id, not a token.
    @Suppress("OVERRIDE_DEPRECATION")
    override fun onNewToken(token: String) = FrustNotificationsFcm.onToken(token)

    /**
     * With an Activity resumed, the app hears of every message. A message with a
     * notification block is posted here; Firebase calls this for one only while the app
     * is in the foreground, and displays it itself otherwise. A message with data alone
     * is posted if it carries a title or body under the reserved keys, and with no
     * resumed Activity it goes to the app's background handler. Every message after the
     * app unregistered is ignored: one may still arrive, above all when the token could
     * not be deleted.
     */
    override fun onMessageReceived(message: RemoteMessage) {
        if (FrustNotificationsFcm.isUnregistered) return
        val received = SystemClock.elapsedRealtime()
        val block = message.notification
        val data = message.data
        val json = FrustNotificationsFcm.json(data)
        val foreground = FrustNotificationsInitProvider.isInForeground
        if (foreground) {
            inRust { nativeOnRemoteReceived(json, block?.title, block?.body) }
        }
        if (block != null) {
            post(
                block.title.orEmpty(),
                block.body.orEmpty(),
                json,
                block.channelId,
                block.icon?.takeIf(::isDrawable),
                category = null,
                tag = null,
            )
            return
        }
        if (DATA_KEY_TITLE in data || DATA_KEY_BODY in data) {
            post(
                data[DATA_KEY_TITLE].orEmpty(),
                data[DATA_KEY_BODY].orEmpty(),
                json,
                data[DATA_KEY_CHANNEL],
                smallIcon = null,
                category = data[DATA_KEY_CATEGORY],
                tag = data[DATA_KEY_TAG],
            )
        }
        if (!foreground) {
            inRust {
                val spent = SystemClock.elapsedRealtime() - received
                nativeOnBackgroundRemote(json, (BUDGET_MILLIS - spent).coerceAtLeast(0))
            }
        }
    }

    private fun post(
        title: String,
        body: String,
        payload: String,
        channel: String?,
        smallIcon: String?,
        category: String?,
        tag: String?,
    ) {
        val status = FrustNotificationsHost.show(
            applicationContext,
            REMOTE_ID,
            title,
            body,
            payload,
            // A channel the app has not created falls back to the plugin's default one.
            channel?.takeIf {
                getSystemService(NotificationManager::class.java).getNotificationChannel(it) != null
            },
            smallIcon,
            category,
            tag,
            null,
        )
        if (status != FrustNotificationsFcm.OK) {
            Log.w("frust", "frust-notifications: a remote message was not shown ($status)")
        }
    }

    /** Runs [call] with the app's native library loaded, which needs no Activity. */
    private fun inRust(call: () -> Unit) {
        try {
            FrustNotificationsHost.ensureLibraryLoaded(applicationContext)
            call()
        } catch (e: UnsatisfiedLinkError) {
            unhandled(e)
        } catch (e: RuntimeException) {
            unhandled(e)
        }
    }

    private fun unhandled(e: Throwable) {
        Log.w("frust", "frust-notifications: a message did not reach the app (${e.javaClass.name})")
    }

    // These run in the app's Rust library and take all they need, so no surface has to
    // exist.

    private external fun nativeOnRemoteReceived(data: String, title: String?, body: String?)

    /** Blocks for up to [budgetMillis] while the app's background handler runs. */
    private external fun nativeOnBackgroundRemote(data: String, budgetMillis: Long)

    /**
     * Whether [name], which the sender chose, is a drawable of this app. The lookup would
     * read a number as a resource id, and the base module logs a name it does not find.
     */
    private fun isDrawable(name: String): Boolean =
        RESOURCE_NAME.matches(name) &&
            resources.getIdentifier(name, "drawable", packageName) != 0

    private companion object {
        /** Twin of `NotificationId::REMOTE` in `src/types.rs`. */
        const val REMOTE_ID = Int.MIN_VALUE

        /** From a message's arrival to the end of the wait for the background handler. */
        const val BUDGET_MILLIS = 9_000L

        // Twins of the reserved data keys in `src/types.rs`.
        const val DATA_KEY_TITLE = "frust.notifications.title"
        const val DATA_KEY_BODY = "frust.notifications.body"
        const val DATA_KEY_CATEGORY = "frust.notifications.category"
        const val DATA_KEY_TAG = "frust.notifications.tag"
        const val DATA_KEY_CHANNEL = "frust.notifications.channel"

        /** Lower-case letters, digits and underscores, but not digits alone. */
        val RESOURCE_NAME = Regex("[0-9]*[a-z_][a-z0-9_]*")
    }
}
