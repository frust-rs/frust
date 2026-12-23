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
     * with data alone is ignored.
     */
    override fun onMessageReceived(message: RemoteMessage) {
        val block = message.notification ?: return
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
            block.icon,
        )
        if (status != FrustNotificationsFcm.OK) {
            Log.w("frust", "frust-notifications: a foreground message was not shown ($status)")
        }
    }

    private companion object {
        /** Twin of `NotificationId::REMOTE` in `src/types.rs`. */
        const val REMOTE_ID = Int.MIN_VALUE
    }
}
