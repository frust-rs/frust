package dev.frust

import android.content.Context
import android.graphics.PixelFormat
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView

/**
 * The view a frust hosted surface draws on: one per hosted id, created by
 * [FrustViewHost] on the `hostedSurface` op and destroyed on
 * `disposeHostedSurface`. A caller places it in its own container, possibly
 * in another window such as a sheet dialog ([FrustViewHost.acquireHostedSurface]),
 * and hands it back with [FrustViewHost.releaseHostedSurface].
 *
 * **Surface.** Translucent (`PixelFormat.TRANSLUCENT`), because the Rust side
 * draws on it through a translucent swapchain and refuses an opaque one. The
 * default z-order is kept: the surface sits behind its own window with a hole
 * punched through it, so whatever the container draws above it (a grabber, a
 * title) stays on top. A caller that wants another stacking calls the
 * `SurfaceView` z-order setters itself before attaching the view.
 *
 * **Size.** The subtree is laid out to THIS surface's size, reported from its
 * own `surfaceCreated`/`surfaceChanged`, never to the main window's; a
 * container that resizes the view (a sheet moving between detents) resizes
 * the subtree with it.
 *
 * **Surface loss.** Android destroys and recreates the surface whenever the
 * view is detached, re-parented or its window is hidden. On destroy an
 * in-flight gesture is cancelled first (the Rust side ignores hosted input
 * once the surface is not drawable), then the window is withdrawn; on the
 * next create it is published again and the subtree repaints.
 *
 * **Touch.** The view takes the touches that land on it and forwards one
 * contact per gesture, the first down pointer, in view-local physical px:
 * the hosted pointer event names no pointer, so a second finger has nothing
 * to address and is ignored. The gesture ends with that pointer's up, or a
 * cancel when the platform takes the gesture away (a parent intercepting a
 * drag) or the surface goes. Every method runs on the main thread.
 */
class FrustHostedSurfaceView internal constructor(
    context: Context,
    private val frustView: FrustSurfaceView,
    /** The hosted id this view draws, as the `hostedSurface` op carried it. */
    val surfaceId: Long,
) : SurfaceView(context), SurfaceHolder.Callback {
    /** The forwarded contact's pointer id, or [NO_POINTER] between gestures. */
    private var activePointerId = NO_POINTER

    /** The forwarded contact's last position, for a cancel the platform did not send. */
    private var lastX = 0f
    private var lastY = 0f

    init {
        holder.setFormat(PixelFormat.TRANSLUCENT)
        holder.addCallback(this)
        isClickable = true
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        val frame = holder.surfaceFrame
        frustView.hostedSurfaceChanged(surfaceId, holder.surface, frame.width(), frame.height())
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        frustView.hostedSurfaceChanged(surfaceId, holder.surface, width, height)
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        // Cancel before withdrawing: once the surface is not drawable the
        // Rust side ignores hosted input, a cancel included.
        cancelGesture()
        frustView.hostedSurfaceDestroyed(surfaceId)
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                // A down always opens a gesture; one left open is ended first.
                cancelGesture()
                val index = event.actionIndex
                activePointerId = event.getPointerId(index)
                forward(TOUCH_DOWN, event.getX(index), event.getY(index))
            }
            MotionEvent.ACTION_MOVE -> {
                if (activePointerId == NO_POINTER) return true
                val index = event.findPointerIndex(activePointerId)
                if (index >= 0) forward(TOUCH_MOVE, event.getX(index), event.getY(index))
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val index = event.actionIndex
                if (activePointerId != NO_POINTER && event.getPointerId(index) == activePointerId) {
                    forward(TOUCH_UP, event.getX(index), event.getY(index))
                    activePointerId = NO_POINTER
                }
            }
            MotionEvent.ACTION_CANCEL -> cancelGesture()
            // A second finger joins nothing (see the class docs).
            MotionEvent.ACTION_POINTER_DOWN -> {}
            else -> return false
        }
        return true
    }

    /** End the forwarded gesture with a cancel at its last position; a no-op between gestures. */
    internal fun cancelGesture() {
        if (activePointerId == NO_POINTER) return
        frustView.hostedTouch(surfaceId, TOUCH_CANCEL, activePointerId, lastX, lastY)
        activePointerId = NO_POINTER
    }

    private fun forward(action: Int, x: Float, y: Float) {
        lastX = x
        lastY = y
        frustView.hostedTouch(surfaceId, action, activePointerId, x, y)
    }

    private companion object {
        /** No forwarded contact (`MotionEvent` pointer ids are never negative). */
        const val NO_POINTER = -1

        // `nativeHostedTouch`'s action ABI, the main surface's `nativeOnTouch`
        // codes (decoded by `ffi_support::touch_phase_from_action`) — DO NOT
        // renumber without changing both sides.
        const val TOUCH_DOWN = 0
        const val TOUCH_MOVE = 1
        const val TOUCH_UP = 2
        const val TOUCH_CANCEL = 3
    }
}
