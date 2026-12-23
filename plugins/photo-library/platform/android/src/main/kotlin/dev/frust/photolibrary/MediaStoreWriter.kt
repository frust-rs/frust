package dev.frust.photolibrary

import android.content.ContentResolver
import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.util.Log
import android.webkit.MimeTypeMap
import java.io.File
import java.io.FileInputStream
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Saves a file into the photo library as a new `MediaStore` row, on its own
 * single-thread executor. Never touches the host's pick slot.
 *
 * ## Platform facts this builds on
 *
 * - A pending row: inserting into a typed collection with
 *   `RELATIVE_PATH`/`IS_PENDING` needs no permission for the app's own items
 *   from API 29 (scoped storage); `IS_PENDING` hides the row from other apps
 *   until `IS_PENDING=0` is written after the bytes land.
 *   `MediaStore.VOLUME_EXTERNAL_PRIMARY` is available from API 29 (minSdk).
 * - `MediaProvider` de-duplicates a clashing `DISPLAY_NAME` itself.
 * - A save that dies before publishing leaves a pending row. There is no
 *   sweep: Android stamps a pending row with `DATE_EXPIRES` (about a week out)
 *   and `MediaProvider` removes it after that, on every API level this
 *   supports. A sweep of our own could delete pending rows the host app
 *   created for its own reasons, and it could not run on API 29.
 * - The row's MIME type comes from the display name's extension when that maps
 *   to the kind, else from the source file's extension, else the kind's
 *   default; the display name itself is kept as given.
 *
 * ## Cancel
 *
 * [cancel] flips the save's flag, checked before the row is inserted, before
 * every chunk and once more before the row is published. A cancelled save
 * closes its stream, deletes the pending row and answers
 * [FrustPhotoLibraryHost.CANCELLED]. A save still queued is answered from
 * [cancel] and never inserts anything. A cancel after the last check does
 * nothing: the row is published and the save answers [FrustPhotoLibraryHost.OK].
 *
 * ## Answers
 *
 * [save] always answers exactly once through
 * [FrustPhotoLibraryHost.notifySaveDone]: [FrustPhotoLibraryHost.OK] with the
 * asset's typed `external` URI (the form browsing reports), or a failure code
 * after the row is deleted. Only exception class names are logged.
 */
internal object MediaStoreWriter {
    private const val TAG = "frust"

    /** Bytes per write of the copy into the row. */
    private const val SAVE_CHUNK_BYTES = 1024 * 1024

    /** Saves not yet answered, by request id. */
    private val saves = ConcurrentHashMap<Long, SaveFlight>()

    /**
     * One queued or running save. [started] is claimed by whichever of the
     * save and a cancel gets there first, so a queued cancel and the save
     * answer exactly once.
     */
    private class SaveFlight {
        val cancelled = AtomicBoolean(false)
        val started = AtomicBoolean(false)
    }

    /** Unwinds a cancelled save through the same row cleanup as a failure. */
    private class SaveCancelled : Exception()

    private val saveExecutor: ExecutorService by lazy {
        Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "frust-photo-library-save").apply { isDaemon = true }
        }
    }

    /** Queues one save; the answer arrives through the host's save callback. */
    fun save(ctx: Context, requestId: Long, source: File, isVideo: Boolean, displayName: String, album: String?) {
        val flight = SaveFlight()
        saves[requestId] = flight
        saveExecutor.execute {
            if (!flight.started.compareAndSet(false, true)) return@execute
            var uri: String? = null
            val code = try {
                uri = insertRow(ctx, source, isVideo, displayName, album, flight)
                if (uri == null) FrustPhotoLibraryHost.SAVE_FAILED else FrustPhotoLibraryHost.OK
            } catch (e: SaveCancelled) {
                FrustPhotoLibraryHost.CANCELLED
            } catch (e: SecurityException) {
                FrustPhotoLibraryHost.PERMISSION_DENIED
            } catch (e: Throwable) {
                Log.w(TAG, "frust-photo-library: saving to the library failed: ${e.javaClass.name}")
                FrustPhotoLibraryHost.SAVE_FAILED
            }
            saves.remove(requestId)
            FrustPhotoLibraryHost.notifySaveDone(requestId, code, uri)
        }
    }

    /** Cancels save [requestId] (class doc). Any thread; an unknown id is ignored. */
    fun cancel(requestId: Long) {
        val flight = saves[requestId] ?: return
        flight.cancelled.set(true)
        if (flight.started.compareAndSet(false, true)) {
            saves.remove(requestId)
            FrustPhotoLibraryHost.notifySaveDone(requestId, FrustPhotoLibraryHost.CANCELLED, null)
        }
    }

    /**
     * Inserts a pending row, streams [source] into it, and publishes it; any
     * failure, and a cancel of [flight], deletes the row and rethrows. Null
     * when no row could be inserted.
     */
    private fun insertRow(ctx: Context, source: File, isVideo: Boolean, displayName: String, album: String?, flight: SaveFlight): String? {
        if (flight.cancelled.get()) throw SaveCancelled()
        val resolver = ctx.contentResolver
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, displayName)
            put(MediaStore.MediaColumns.MIME_TYPE, mimeFor(displayName, source, isVideo))
            put(MediaStore.MediaColumns.RELATIVE_PATH, relativePath(ctx, isVideo, album))
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val row = resolver.insert(collection(isVideo), values) ?: return null
        try {
            writeRow(resolver, row, source, flight)
            if (flight.cancelled.get()) throw SaveCancelled()
            val published = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
            if (resolver.update(row, published, null, null) < 1) throw IOException("the row was not published")
        } catch (e: Throwable) {
            deleteRow(resolver, row)
            throw e
        }
        return ContentUris.withAppendedId(typedExternalUri(isVideo), ContentUris.parseId(row)).toString()
    }

    /**
     * Copies [source] into [row], checking [flight]'s cancel flag before every
     * chunk; the stream is closed before the row is published or deleted.
     */
    private fun writeRow(resolver: ContentResolver, row: Uri, source: File, flight: SaveFlight) {
        val output = resolver.openOutputStream(row) ?: throw IOException("no output stream")
        output.use { sink ->
            FileInputStream(source).use { from ->
                val buffer = ByteArray(SAVE_CHUNK_BYTES)
                while (true) {
                    if (flight.cancelled.get()) throw SaveCancelled()
                    val read = from.read(buffer)
                    if (read < 0) break
                    sink.write(buffer, 0, read)
                }
            }
        }
    }

    private fun deleteRow(resolver: ContentResolver, row: Uri) {
        try {
            resolver.delete(row, null, null)
        } catch (e: Exception) {
            Log.w(TAG, "frust-photo-library: removing a failed row failed: ${e.javaClass.name}")
        }
    }

    private fun collection(isVideo: Boolean): Uri =
        if (isVideo) {
            MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
        } else {
            MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
        }

    private fun typedExternalUri(isVideo: Boolean): Uri =
        if (isVideo) MediaStore.Video.Media.EXTERNAL_CONTENT_URI else MediaStore.Images.Media.EXTERNAL_CONTENT_URI

    /**
     * The MIME type of the bytes being saved: the display name's extension when
     * it maps to the kind, else the source file's extension, else the kind's
     * common type.
     */
    private fun mimeFor(displayName: String, source: File, isVideo: Boolean): String {
        val prefix = if (isVideo) "video/" else "image/"
        for (name in listOf(displayName, source.name)) {
            val extension = name.substringAfterLast('.', "").lowercase()
            if (extension.isEmpty()) continue
            val known = MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension)
            if (known != null && known.startsWith(prefix)) return known
        }
        return if (isVideo) "video/mp4" else "image/jpeg"
    }

    /** `Pictures/<album or app label>/` or `Movies/<...>/`; a name with nothing usable is dropped. */
    private fun relativePath(ctx: Context, isVideo: Boolean, album: String?): String {
        val root = if (isVideo) Environment.DIRECTORY_MOVIES else Environment.DIRECTORY_PICTURES
        val raw = album ?: ctx.applicationInfo.loadLabel(ctx.packageManager).toString()
        return folderName(raw)?.let { "$root/$it/" } ?: "$root/"
    }

    /** One safe path segment: separators and control characters become `_`, and a name of only dots has no segment. */
    internal fun folderName(raw: String): String? {
        val cleaned = raw
            .map { c -> if (c < ' ' || c in "/\\:*?\"<>|") '_' else c }
            .joinToString("")
            .trim()
        return cleaned.takeIf { it.isNotEmpty() && it.any { c -> c != '.' } }
    }
}
