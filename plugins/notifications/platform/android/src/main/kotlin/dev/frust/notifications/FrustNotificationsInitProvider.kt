package dev.frust.notifications

import android.app.Activity
import android.app.Application
import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.net.Uri
import android.os.Bundle

/**
 * Starts [FrustNotificationsHost] at process start, with no app-side code: the system
 * creates a declared `ContentProvider` before `Application.onCreate`, so the host sees
 * the first Activity. It also tracks whether the app is in the foreground
 * ([isInForeground]).
 *
 * It provides no data: every `ContentProvider` operation returns null/0.
 */
class FrustNotificationsInitProvider : ContentProvider() {
    override fun onCreate(): Boolean {
        context?.let {
            val app = it.applicationContext
            (app as? Application)?.registerActivityLifecycleCallbacks(foreground)
            FrustNotificationsHost.onProcessStart(app)
        }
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

    companion object {
        /** Written on the main thread only. */
        @Volatile
        private var resumed = 0

        /** Whether an Activity of the app is resumed. Safe from any thread. */
        val isInForeground: Boolean
            get() = resumed > 0

        private val foreground = object : Application.ActivityLifecycleCallbacks {
            override fun onActivityResumed(activity: Activity) {
                resumed += 1
            }

            override fun onActivityPaused(activity: Activity) {
                resumed = (resumed - 1).coerceAtLeast(0)
            }

            override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) = Unit

            override fun onActivityStarted(activity: Activity) = Unit

            override fun onActivityStopped(activity: Activity) = Unit

            override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) = Unit

            override fun onActivityDestroyed(activity: Activity) = Unit
        }
    }
}
