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
 * app; a foreground action's button does that itself.
 */
class FrustNotificationsActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (!FrustNotificationsHost.isAction(intent)) return
        val received = SystemClock.elapsedRealtime()
        val app = context.applicationContext
        val pending = goAsync()
        try {
            FrustNotificationsHost.cancelActedOn(app, intent)
        } catch (e: RuntimeException) {
            Log.w(LOG_TAG, "frust-notifications: a cancel failed (${e.javaClass.name})")
        }
        // Loading the library and waiting for the handler both block.
        Thread({
            try {
                FrustNativeLibrary.ensureLoaded(app)
                val spent = SystemClock.elapsedRealtime() - received
                FrustNotificationsHost.runBackgroundAction(
                    intent,
                    (BUDGET_MILLIS - spent).coerceAtLeast(0),
                )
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
