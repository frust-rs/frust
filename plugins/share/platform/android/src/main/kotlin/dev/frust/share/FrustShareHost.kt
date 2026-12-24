package dev.frust.share

import android.app.Activity
import android.app.Application
import android.app.PendingIntent
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import java.io.File
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/**
 * Shares files through the system chooser using content URIs, and reports how a
 * share of files or text ended where the caller asks for that.
 *
 * The Rust side (`plugins/share/src/android.rs`) loads this class through the
 * application classloader and calls [shareFiles], which validates and returns;
 * a background thread then copies each file into
 * `cacheDir/frust-share/<unique>/<name>`, removing every directory it created
 * for the call if any file fails. The copies are snapshots taken when staging
 * runs; only that directory is exposed by [FrustShareFileProvider], and the
 * chooser receives read grants on the copies, never on the originals.
 *
 * [shareFilesForResult] and [shareTextForResult] take a request id. When they
 * return [OK], [nativeOnShareResult] is called for that id once: with the choice
 * [FrustShareResultReceiver] was told of, with [KIND_UNKNOWN] when the app is
 * back in front and no choice was reported, or with a failure.
 */
object FrustShareHost {
    const val OK = 0
    const val ERR_INVALID_ARGUMENT = 1
    const val ERR_COPY_FAILED = 2
    const val ERR_LAUNCH_FAILED = 3

    /** The user chose: a flattened component, [ACTIVITY_COPY], [ACTIVITY_EDIT], or null if unnamed. */
    const val KIND_COMPLETED = 0

    /** The chooser ended and nothing said how. */
    const val KIND_UNKNOWN = 1

    /** As [ERR_COPY_FAILED], but found after the call returned. */
    const val KIND_COPY_FAILED = 2

    /** As [ERR_LAUNCH_FAILED], but found after the call returned. */
    const val KIND_LAUNCH_FAILED = 3

    const val ACTIVITY_COPY = "copy"
    const val ACTIVITY_EDIT = "edit"

    private const val TAG = "FrustShare"
    private const val STAGING_DIR = "frust-share"
    private const val MAX_AGE_MS = 24L * 60 * 60 * 1000

    /**
     * How long the app is in front before a share with no report counts as ended.
     * The chooser's report and the app's resume are delivered independently; Android
     * documents no bound between them, so this is an estimate.
     */
    private const val SILENT_END_GRACE_MS = 500L

    private const val RESULT_SCHEME = "frust-share-result"
    private const val EXTRA_REQUEST_ID = "dev.frust.share.REQUEST_ID"
    private const val EXTRA_TOKEN = "dev.frust.share.TOKEN"

    /** Tells this process's result intents from any other's: request ids restart with it. */
    private val token = UUID.randomUUID().toString()

    private val main = Handler(Looper.getMainLooper())

    /** The shares whose chooser was started and has not reported, by request id. */
    private val waiting = ConcurrentHashMap<Long, SilentEnd>()

    private val executor: ExecutorService by lazy {
        Executors.newSingleThreadExecutor { task ->
            Thread(task, "frust-share-stage").apply { isDaemon = true }
        }
    }

    /**
     * Validates [paths] and returns [OK] once the share is enqueued. The
     * staging and the chooser launch run on a background thread, so this never
     * blocks on file size; a later failure is logged under tag `FrustShare`
     * (error class only) and shows no chooser. If the app is backgrounded
     * while staging runs, Android may refuse the chooser launch without an
     * error, so that case shows no chooser and logs nothing.
     */
    @JvmStatic
    fun shareFiles(context: Context, paths: Array<String>, subject: String?): Int {
        if (paths.isEmpty()) return ERR_INVALID_ARGUMENT
        val sources = paths.map { File(it) }
        if (sources.any { !it.isFile }) return ERR_COPY_FAILED
        val app = context.applicationContext ?: context
        return try {
            executor.execute { stageAndLaunch(app, sources, subject) }
            OK
        } catch (e: RuntimeException) {
            ERR_LAUNCH_FAILED
        }
    }

    /**
     * As [shareFiles], and reports how the share ended as [requestId]. Any return but
     * [OK] means nothing will be reported.
     */
    @JvmStatic
    fun shareFilesForResult(
        context: Context,
        requestId: Long,
        paths: Array<String>,
        subject: String?,
    ): Int {
        if (paths.isEmpty()) return ERR_INVALID_ARGUMENT
        val sources = paths.map { File(it) }
        if (sources.any { !it.isFile }) return ERR_COPY_FAILED
        val app = context.applicationContext as? Application ?: return ERR_LAUNCH_FAILED
        return try {
            executor.execute {
                val created = ArrayList<File>(sources.size)
                try {
                    val send = stage(app, sources, subject, created)
                    main.post { launchForResult(app, requestId, send, created) }
                } catch (e: Exception) {
                    created.forEach { it.deleteRecursively() }
                    Log.w(TAG, "file share failed: " + e.javaClass.simpleName)
                    nativeOnShareResult(requestId, KIND_COPY_FAILED, null)
                }
            }
            OK
        } catch (e: RuntimeException) {
            ERR_LAUNCH_FAILED
        }
    }

    /**
     * Shares [text] and reports how the share ended as [requestId]. Any return but
     * [OK] means nothing will be reported.
     */
    @JvmStatic
    fun shareTextForResult(context: Context, requestId: Long, text: String): Int {
        val app = context.applicationContext as? Application ?: return ERR_LAUNCH_FAILED
        val send = Intent(Intent.ACTION_SEND)
        send.type = "text/plain"
        send.putExtra(Intent.EXTRA_TEXT, text)
        main.post { launchForResult(app, requestId, send, emptyList()) }
        return OK
    }

    /**
     * Starts the chooser and waits for its end. On the main thread, so that no Activity
     * callback runs between the launch and the registration that waits for one.
     */
    private fun launchForResult(
        app: Application,
        requestId: Long,
        send: Intent,
        created: List<File>,
    ) {
        val result: PendingIntent
        try {
            result = resultIntent(app, requestId)
            val chooser = Intent.createChooser(send, null, result.intentSender)
            chooser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            app.startActivity(chooser)
        } catch (e: Exception) {
            created.forEach { it.deleteRecursively() }
            Log.w(TAG, "share chooser failed: " + e.javaClass.simpleName)
            nativeOnShareResult(requestId, KIND_LAUNCH_FAILED, null)
            return
        }
        val silentEnd = SilentEnd(app, requestId, result)
        waiting[requestId] = silentEnd
        app.registerActivityLifecycleCallbacks(silentEnd)
    }

    /**
     * What the chooser sends once the user chose. Mutable, because the system adds the
     * choice to it; Android 14 therefore requires the explicit component. One shot: a
     * share has one choice.
     */
    private fun resultIntent(context: Context, requestId: Long): PendingIntent {
        val intent = Intent(context, FrustShareResultReceiver::class.java)
            // Part of the intent's identity, which extras are not.
            .setData(Uri.fromParts(RESULT_SCHEME, "$token/$requestId", null))
            .putExtra(EXTRA_REQUEST_ID, requestId)
            .putExtra(EXTRA_TOKEN, token)
        return PendingIntent.getBroadcast(
            context,
            requestId.toInt(),
            intent,
            PendingIntent.FLAG_ONE_SHOT or PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
        )
    }

    /** The request [intent] answers, or null if this process did not make it. */
    internal fun requestOf(intent: Intent): Long? =
        if (intent.getStringExtra(EXTRA_TOKEN) == token && intent.hasExtra(EXTRA_REQUEST_ID)) {
            intent.getLongExtra(EXTRA_REQUEST_ID, 0)
        } else {
            null
        }

    /**
     * Takes a started share away from its [SilentEnd], which can no longer report it; false
     * if it ended already. Whoever claims a share has to report it, once. Main thread, where
     * the silent end runs too, so exactly one of the two gets the share.
     */
    internal fun claim(requestId: Long): Boolean {
        val silentEnd = waiting.remove(requestId) ?: return false
        silentEnd.stop()
        return true
    }

    /** Reports a [claim]ed share the user made a choice for. The library has to be loaded. */
    internal fun reportChoice(requestId: Long, activity: String?) =
        nativeOnShareResult(requestId, KIND_COMPLETED, activity)

    /**
     * Ends a [claim]ed share whose choice could not be reported. This process loaded the
     * library before it could start the share, so the call has a receiver; Rust drops an
     * answer to a request that has one already.
     */
    internal fun reportUnknown(requestId: Long) {
        try {
            nativeOnShareResult(requestId, KIND_UNKNOWN, null)
        } catch (e: UnsatisfiedLinkError) {
            Log.w(TAG, "share end not reported: " + e.javaClass.simpleName)
        }
    }

    /** [kind] is one of the `KIND_*` values; [activity] is set only with [KIND_COMPLETED]. */
    @JvmStatic
    private external fun nativeOnShareResult(requestId: Long, kind: Int, activity: String?)

    /**
     * Reports [KIND_UNKNOWN] once an Activity of the app has stayed resumed for
     * [SILENT_END_GRACE_MS]. A pause starts the wait over: an Activity recreated under
     * the open chooser, as on rotation, is resumed and paused again at once. [result] is
     * cancelled then: a later choice has no share to report to.
     */
    private class SilentEnd(
        private val app: Application,
        private val requestId: Long,
        private val result: PendingIntent,
    ) : Application.ActivityLifecycleCallbacks {
        private val end = Runnable {
            if (claim(requestId)) {
                result.cancel()
                reportUnknown(requestId)
            }
        }

        fun stop() {
            app.unregisterActivityLifecycleCallbacks(this)
            main.removeCallbacks(end)
        }

        override fun onActivityResumed(activity: Activity) {
            main.removeCallbacks(end)
            main.postDelayed(end, SILENT_END_GRACE_MS)
        }

        override fun onActivityPaused(activity: Activity) = main.removeCallbacks(end)

        override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) = Unit

        override fun onActivityStarted(activity: Activity) = Unit

        override fun onActivityStopped(activity: Activity) = Unit

        override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) = Unit

        override fun onActivityDestroyed(activity: Activity) = Unit
    }

    private fun stageAndLaunch(context: Context, sources: List<File>, subject: String?) {
        val created = ArrayList<File>(sources.size)
        try {
            val send = stage(context, sources, subject, created)
            val chooser = Intent.createChooser(send, null)
            chooser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            context.startActivity(chooser)
        } catch (e: Exception) {
            created.forEach { it.deleteRecursively() }
            Log.w(TAG, "file share failed: " + e.javaClass.simpleName)
        }
    }

    /**
     * Copies [sources] and returns the intent that sends the copies. Each directory made
     * is added to [created], for the caller to delete if this or the launch throws.
     */
    private fun stage(
        context: Context,
        sources: List<File>,
        subject: String?,
        created: MutableList<File>,
    ): Intent {
        val root = File(context.cacheDir, STAGING_DIR)
        prune(root)
        val authority = context.packageName + ".frustshare.fileprovider"
        val uris = ArrayList<Uri>(sources.size)
        val mimes = ArrayList<String>(sources.size)
        for (source in sources) {
            val dir = File(root, UUID.randomUUID().toString())
            created.add(dir)
            if (!dir.mkdirs()) throw java.io.IOException("staging directory")
            val copy = File(dir, source.name)
            source.copyTo(copy)
            uris.add(FileProvider.getUriForFile(context, authority, copy))
            mimes.add(mimeOf(copy.name))
        }

        val send = Intent(
            if (uris.size == 1) Intent.ACTION_SEND else Intent.ACTION_SEND_MULTIPLE
        )
        send.type = commonMime(mimes)
        if (uris.size == 1) {
            send.putExtra(Intent.EXTRA_STREAM, uris[0])
        } else {
            send.putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
        }
        val clip = ClipData.newRawUri(null, uris[0])
        for (i in 1 until uris.size) clip.addItem(ClipData.Item(uris[i]))
        send.clipData = clip
        send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        if (subject != null) send.putExtra(Intent.EXTRA_SUBJECT, subject)
        return send
    }

    private fun mimeOf(name: String): String {
        val ext = name.substringAfterLast('.', "").lowercase()
        return MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: "application/octet-stream"
    }

    // The shared MIME type; a wildcard subtype when only the top-level type agrees, else all.
    private fun commonMime(mimes: List<String>): String {
        val first = mimes[0]
        if (mimes.all { it == first }) return first
        val type = first.substringBefore('/')
        return if (mimes.all { it.substringBefore('/') == type }) "$type/*" else "*/*"
    }

    /** Delete staging subdirectories older than [MAX_AGE_MS]. */
    private fun prune(root: File) {
        val cutoff = System.currentTimeMillis() - MAX_AGE_MS
        root.listFiles()?.forEach { dir ->
            if (dir.lastModified() < cutoff) dir.deleteRecursively()
        }
    }
}
