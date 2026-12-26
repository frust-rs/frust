package dev.frust

import android.graphics.Rect
import androidx.window.layout.FoldingFeature
import androidx.window.layout.WindowLayoutInfo

/** One fold or hinge: its bounds in px, and whether the device is half opened. */
internal data class FoldRect(val bounds: Rect, val halfOpened: Boolean)

/** Builds the float pack `nativeOnDisplayFeatures` takes. */
internal object FrustDisplayFeatures {
    /** Floats per feature; `DISPLAY_FEATURE_STRIDE` on the Rust side. */
    private const val STRIDE = 10

    private const val KIND_FOLD = 0f
    private const val KIND_CUTOUT = 1f

    /** The folds in [info], in window coordinates. A flat fold may be zero-thick. */
    fun folds(info: WindowLayoutInfo): List<FoldRect> =
        info.displayFeatures.filterIsInstance<FoldingFeature>().map {
            FoldRect(it.bounds, it.state == FoldingFeature.State.HALF_OPENED)
        }

    /**
     * Folds first, then cutouts, at most [max] in all. A fold is active only
     * while half opened; a cutout always is. The default [max] is one more than
     * the Rust limit (`DisplayFeatures::MAX`), so Rust does the capping and logs
     * the drop.
     */
    fun pack(folds: List<FoldRect>, cutouts: List<Rect>, max: Int = 5): FloatArray {
        val count = minOf(folds.size + cutouts.size, max)
        val out = FloatArray(count * STRIDE)
        for (i in 0 until count) {
            val fold = folds.getOrNull(i)
            val bounds = fold?.bounds ?: cutouts[i - folds.size]
            val at = i * STRIDE
            // Slots: x, y, width, height, marginLeft, marginTop, marginRight,
            // marginBottom, kind, active. The margins stay 0.
            out[at] = bounds.left.toFloat()
            out[at + 1] = bounds.top.toFloat()
            out[at + 2] = bounds.width().toFloat()
            out[at + 3] = bounds.height().toFloat()
            out[at + 8] = if (fold != null) KIND_FOLD else KIND_CUTOUT
            out[at + 9] = if (fold == null || fold.halfOpened) 1f else 0f
        }
        return out
    }
}
