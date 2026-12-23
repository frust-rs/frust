package dev.frust.notifications.fcm

import android.app.NotificationManager
import android.util.Log
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import dev.frust.notifications.FrustNotificationsHost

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
     * Posts a message that has a notification block. Firebase calls this for one only
     * while the app is in the foreground, and displays it itself otherwise. A message
     * with data alone is ignored, and so is every message after the app unregistered:
     * one may still arrive, above all when the token could not be deleted.
     */
    override fun onMessageReceived(message: RemoteMessage) {
        val block = message.notification ?: return
        if (FrustNotificationsFcm.isUnregistered) return
        val status = FrustNotificationsHost.show(
            applicationContext,
            REMOTE_ID,
            block.title.orEmpty(),
            block.body.orEmpty(),
            FrustNotificationsFcm.json(message.data),
            // A channel the app has not created falls back to the plugin's default one.
            block.channelId?.takeIf {
                getSystemService(NotificationManager::class.java).getNotificationChannel(it) != null
            },
            block.icon?.takeIf(::isDrawable),
        )
        if (status != FrustNotificationsFcm.OK) {
            Log.w("frust", "frust-notifications: a foreground message was not shown ($status)")
        }
    }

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

        /** Lower-case letters, digits and underscores, but not digits alone. */
        val RESOURCE_NAME = Regex("[0-9]*[a-z_][a-z0-9_]*")
    }
}
