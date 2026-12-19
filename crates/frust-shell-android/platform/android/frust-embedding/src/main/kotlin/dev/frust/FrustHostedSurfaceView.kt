package dev.frust

import android.content.Context
import android.graphics.PixelFormat
import android.graphics.Rect
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.ViewConfiguration
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import dev.accesskit.android.Delegate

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
 * drag) or the surface goes. A down takes key focus in this view's window.
 *
 * **Text input.** The render root has one focus session; while the focused
 * field is inside this surface's subtree, this view is the IME editor
 * ([FrustSurfaceView.isImeEditor]), because its window (a sheet's dialog) holds
 * the input focus and the platform serves only that window's focused view. It
 * answers `onCheckIsTextEditor` and builds the same input connection against
 * the same IME state as the main surface ([FrustSurfaceView.createInputConnection]);
 * the main surface hands the editor over and back. Hardware keys reaching this
 * view go to the main surface's key handlers, the same key-first path.
 *
 * **Accessibility.** The view carries an accessibility adapter of its own,
 * attached by [FrustViewHost] when it builds the view: its node tree is this
 * surface's subtree, with bounds offset by this view's screen position, and
 * the main surface leaves those nodes out. Actions on them take the main
 * surface's path, custom actions included ([Delegate.CustomActionHost]).
 * Every method runs on the main thread.
 */
class FrustHostedSurfaceView internal constructor(
    context: Context,
    private val frustView: FrustSurfaceView,
    /** The hosted id this view draws, as the `hostedSurface` op carried it. */
    val surfaceId: Long,
) : SurfaceView(context), SurfaceHolder.Callback, Delegate.CustomActionHost {
    /** The forwarded contact's pointer id, or [NO_POINTER] between gestures. */
    private var activePointerId = NO_POINTER

    /** The forwarded contact's last position, for a cancel the platform did not send. */
    private var lastX = 0f
    private var lastY = 0f

    // The forwarded contact's down position and time, and whether the gesture
    // is still a tap (the main surface's rule: within the touch slop, shorter
    // than the long-press timeout, no cancel).
    private var tapDownX = 0f
    private var tapDownY = 0f
    private var tapDownTime = 0L
    private var gestureIsTap = false

    init {
        holder.setFormat(PixelFormat.TRANSLUCENT)
        holder.addCallback(this)
        isClickable = true
        // Key focus in its own window, so the IME can serve it and hardware
        // keys reach it while its window (a sheet's dialog) has the focus.
        isFocusable = true
        isFocusableInTouchMode = true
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
                if (!isFocused) requestFocus()
                val index = event.actionIndex
                activePointerId = event.getPointerId(index)
                tapDownX = event.getX(index)
                tapDownY = event.getY(index)
                tapDownTime = event.eventTime
                gestureIsTap = true
                forward(TOUCH_DOWN, tapDownX, tapDownY)
            }
            MotionEvent.ACTION_MOVE -> {
                if (activePointerId == NO_POINTER) return true
                val index = event.findPointerIndex(activePointerId)
                if (index >= 0) {
                    val x = event.getX(index)
                    val y = event.getY(index)
                    if (gestureIsTap) {
                        val slop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
                        val dx = x - tapDownX
                        val dy = y - tapDownY
                        if (dx * dx + dy * dy > slop * slop) gestureIsTap = false
                    }
                    forward(TOUCH_MOVE, x, y)
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val index = event.actionIndex
                if (activePointerId != NO_POINTER && event.getPointerId(index) == activePointerId) {
                    val tap = gestureIsTap &&
                        event.eventTime - tapDownTime < ViewConfiguration.getLongPressTimeout()
                    gestureIsTap = false
                    forward(TOUCH_UP, event.getX(index), event.getY(index), tap)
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
        gestureIsTap = false
        frustView.hostedTouch(surfaceId, TOUCH_CANCEL, activePointerId, lastX, lastY)
        activePointerId = NO_POINTER
    }

    private fun forward(action: Int, x: Float, y: Float, tap: Boolean = false) {
        lastX = x
        lastY = y
        frustView.hostedTouch(surfaceId, action, activePointerId, x, y, tap)
    }

    override fun armCustomActions(): Boolean = frustView.hostedArmCustomActions(surfaceId)

    override fun takeCustomActions(): Array<String>? = frustView.hostedTakeCustomActions(surfaceId)

    override fun performCustomAction(actionId: Int): Boolean =
        frustView.hostedPerformCustomAction(surfaceId, actionId)

    /** An editor only while the focused frust field is inside this surface. */
    override fun onCheckIsTextEditor(): Boolean = frustView.isImeEditor(this)

    /** The main surface's input connection, built against this view (`null` unless it is the editor). */
    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection? =
        frustView.createInputConnection(this, outAttrs)

    // Hardware keys typed while this view's window has the focus take the
    // main surface's key-first path: offered to the tree before the IME, then
    // the same post-IME rules.
    override fun onKeyPreIme(keyCode: Int, event: KeyEvent): Boolean =
        frustView.onKeyPreIme(keyCode, event)

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean =
        frustView.onKeyDown(keyCode, event)

    override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean =
        frustView.onKeyUp(keyCode, event)

    override fun onFocusChanged(gainFocus: Boolean, direction: Int, previouslyFocusedRect: Rect?) {
        super.onFocusChanged(gainFocus, direction, previouslyFocusedRect)
        if (!gainFocus) frustView.hostedKeyFocusLost()
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        frustView.hostedWindowFocusChanged(this, hasWindowFocus)
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        frustView.hostedViewWindowChanged()
    }

    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        frustView.hostedViewWindowChanged()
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
