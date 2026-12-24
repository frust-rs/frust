package dev.frust.share

import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Build
import android.service.chooser.ChooserResult
import android.util.Log
import androidx.core.content.IntentCompat
import dev.frust.FrustNativeLibrary

/**
 * Told by the system chooser what the user chose, for a share started with a result.
 *
 * An intent this process did not make is ignored: the share it belongs to ended with
 * its process. An accepted one claims its share at once, so that the wait for a silent
 * end cannot win while the report is on its way. If the report cannot be passed on, the
 * share still ends, as unknown.
 */
class FrustShareResultReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext
        val requestId = FrustShareHost.requestOf(intent) ?: return
        if (!FrustShareHost.claim(requestId)) return
        val pending = goAsync()
        // Loading the library may block, and the report wakes the app's own code. Nothing
        // here waits for that code, so the broadcast's time limit needs no budget.
        Thread({
            try {
                FrustNativeLibrary.ensureLoaded(app)
                FrustShareHost.reportChoice(requestId, activityOf(intent))
            } catch (e: UnsatisfiedLinkError) {
                unreported(requestId, e)
            } catch (e: RuntimeException) {
                unreported(requestId, e)
            } finally {
                pending.finish()
            }
        }, "frust-share-result").start()
    }

    /** What was chosen; null when the system names nothing. */
    private fun activityOf(intent: Intent): String? {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM) {
            val result =
                intent.getParcelableExtra(Intent.EXTRA_CHOOSER_RESULT, ChooserResult::class.java)
            when (result?.type) {
                ChooserResult.CHOOSER_RESULT_COPY -> return FrustShareHost.ACTIVITY_COPY
                ChooserResult.CHOOSER_RESULT_EDIT -> return FrustShareHost.ACTIVITY_EDIT
            }
            result?.selectedComponent?.let { return it.flattenToShortString() }
        }
        return IntentCompat.getParcelableExtra(
            intent,
            Intent.EXTRA_CHOSEN_COMPONENT,
            ComponentName::class.java,
        )?.flattenToShortString()
    }

    /** Logs the class name only, as a message may quote what the intent carried, and ends the share. */
    private fun unreported(requestId: Long, e: Throwable) {
        Log.w("FrustShare", "share result not reported: " + e.javaClass.simpleName)
        FrustShareHost.reportUnknown(requestId)
    }
}
