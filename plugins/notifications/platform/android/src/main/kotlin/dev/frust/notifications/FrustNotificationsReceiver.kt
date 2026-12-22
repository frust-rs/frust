package dev.frust.notifications

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/**
 * The target of the alarms [FrustNotificationsHost.schedule] sets.
 *
 * The alarm may have started the process, so the app's native library may not be
 * loaded: everything reached from here is Kotlin only and never calls into Rust.
 */
class FrustNotificationsReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (!intent.hasExtra(EXTRA_ID)) return
        FrustNotificationsHost.fire(context.applicationContext, intent.getIntExtra(EXTRA_ID, 0))
    }

    internal companion object {
        const val EXTRA_ID = "dev.frust.notifications.alarm.id"
    }
}
