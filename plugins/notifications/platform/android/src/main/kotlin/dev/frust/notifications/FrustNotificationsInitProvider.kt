package dev.frust.notifications

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.net.Uri

/**
 * Starts [FrustNotificationsHost] at process start, with no app-side code: the system
 * creates a declared `ContentProvider` before `Application.onCreate`, so the host sees
 * the first Activity.
 *
 * It provides no data: every `ContentProvider` operation returns null/0.
 */
class FrustNotificationsInitProvider : ContentProvider() {
    override fun onCreate(): Boolean {
        context?.let { FrustNotificationsHost.onProcessStart(it.applicationContext) }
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
