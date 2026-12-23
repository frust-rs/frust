package dev.frust.notifications

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import android.util.Log
import dev.frust.FrustNativeLibrary

/**
 * The target of a background action's button.
 *
 * The tap may have started the process: the app's native library is loaded here, and its
 * background handler runs with no Activity and no frust runtime. Nothing here opens the
 * app; a foreground action's button does that itself. The notification is cancelled
 * only once the handler has returned in time.
 */
class FrustNotificationsActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext
        if (!FrustNotificationsHost.isAction(app, intent)) return
        val received = SystemClock.elapsedRealtime()
        val pending = goAsync()
        // Loading the library and waiting for the handler both block.
        Thread({
            try {
                val posts = FrustNotificationsHost.postsBeforeAction(intent)
                FrustNativeLibrary.ensureLoaded(app)
                val spent = SystemClock.elapsedRealtime() - received
                val completed = FrustNotificationsHost.runBackgroundAction(
                    intent,
                    (BUDGET_MILLIS - spent).coerceAtLeast(0),
                )
                // Otherwise the notification stays, and the Rust side has logged why.
                if (completed) FrustNotificationsHost.cancelActedOn(app, intent, posts)
            } catch (e: UnsatisfiedLinkError) {
                unhandled(e)
            } catch (e: RuntimeException) {
                unhandled(e)
            } finally {
                pending.finish()
            }
        }, "frust-notifications-action").start()
    }

    /** Logs the class name only: a message may quote what the intent carried. */
    private fun unhandled(e: Throwable) {
        Log.w(LOG_TAG, "frust-notifications: an action was not handled (${e.javaClass.name})")
    }

    private companion object {
        /** From receipt to [BroadcastReceiver.PendingResult.finish]; Android allows about 10 s. */
        const val BUDGET_MILLIS = 9_000L
        const val LOG_TAG = "frust"
    }
}
