package dev.frust

import android.content.Context
import android.graphics.PixelFormat
import android.graphics.Rect
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.VelocityTracker
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityNodeProvider
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import androidx.core.view.NestedScrollingChild3
import androidx.core.view.NestedScrollingChildHelper
import androidx.core.view.ViewCompat
import dev.accesskit.android.Delegate
import kotlin.math.abs
import kotlin.math.roundToInt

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
 * **Nested scrolling.** The view is a nested-scrolling child, so a parent
 * such as a bottom sheet's behavior can share a vertical drag. A drag decided
 * vertical at the touch slop (not after a long press) offers upward travel to
 * the parent first, and downward travel once frust has shown it cannot take
 * that way; frust gets the rest at a position that leaves out what the parent
 * took and this view's own movement, and what frust consumed (the native
 * call's return) decides the remainder. Frust "cannot take" a direction when
 * a move it received after its own slop (`TOUCH_SLOP`, [FRUST_TOUCH_SLOP_DP])
 * consumed nothing; [canScrollVertically] answers from that. Once the parent
 * takes travel frust gets a cancel, and a later frust share opens a new
 * gesture that ends in a cancel unless frust scrolled in it. The release
 * hands the parent the fling velocity. With no nested parent the drag is
 * frust's alone.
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
) : SurfaceView(context), SurfaceHolder.Callback, Delegate.CustomActionHost, NestedScrollingChild3 {
    /** The forwarded contact's pointer id, or [NO_POINTER] between gestures. */
    private var activePointerId = NO_POINTER

    /** The position frust last saw, for a cancel the platform did not send. */
    private var lastX = 0f
    private var lastY = 0f

    /** Whether frust holds an open gesture (a down without its up or cancel). */
    private var frustOpen = false

    // Nested drag state: the drag's kind ([DRAG_NONE] ...), the finger's last
    // y corrected for this view's movement and its sub-pixel carry, frust's
    // down y for its slop, the directions frust cannot take, and whether frust's
    // gesture was reopened after the parent took travel (and scrolled since).
    private var drag = DRAG_NONE
    private var touchY = 0f
    private var carryY = 0f
    private var frustDownY = 0f
    private var atStart = false
    private var atEnd = false
    private var reopened = false
    private var reopenedScrolled = false
    private var nestedYOffset = 0
    private val scrollConsumed = IntArray(2)
    private val scrollOffset = IntArray(2)
    private var velocityTracker: VelocityTracker? = null

    // Created on first use: `View`'s constructor may already ask for it.
    private var nestedHelper: NestedScrollingChildHelper? = null
    private val nested: NestedScrollingChildHelper
        get() = nestedHelper ?: NestedScrollingChildHelper(this).also { nestedHelper = it }

    // The forwarded contact's down position and time, and whether the gesture
    // is still a tap (the main surface's rule: within the touch slop, shorter
    // than the long-press timeout, no cancel).
    private var tapDownX = 0f
    private var tapDownY = 0f
    private var tapDownTime = 0L
    private var gestureIsTap = false

    init {
        FrustSurfaceView.disableAutoHandwriting(this)
        holder.setFormat(PixelFormat.TRANSLUCENT)
        holder.addCallback(this)
        isClickable = true
        // Key focus in its own window, so the IME can serve it and hardware
        // keys reach it while its window (a sheet's dialog) has the focus.
        isFocusable = true
        isFocusableInTouchMode = true
        isNestedScrollingEnabled = true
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

    /**
     * The main surface's stylus bookkeeping, for a field inside this surface. A
     * stroke that becomes handwriting is withheld here, before [onTouchEvent],
     * so it starts no nested drag either.
     */
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        frustView.noteContactTool(event)
        if (frustView.withholdStroke(this, event)) return true
        val handled = super.dispatchTouchEvent(event)
        frustView.trackHandwriting(this, event)
        frustView.endContact(event)
        return handled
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
                drag = DRAG_PENDING
                touchY = tapDownY
                carryY = 0f
                nestedYOffset = 0
                atStart = false
                atEnd = false
                reopened = false
                trackVelocity(event)
                frustDownY = tapDownY
                frustOpen = true
                forward(TOUCH_DOWN, tapDownX, tapDownY)
            }
            MotionEvent.ACTION_MOVE -> {
                if (activePointerId == NO_POINTER) return true
                val index = event.findPointerIndex(activePointerId)
                if (index >= 0) {
                    trackVelocity(event)
                    val x = event.getX(index)
                    val y = event.getY(index)
                    if (gestureIsTap) {
                        val slop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
                        val dx = x - tapDownX
                        val dy = y - tapDownY
                        if (dx * dx + dy * dy > slop * slop) gestureIsTap = false
                    }
                    if (drag == DRAG_NESTED) {
                        nestedMove(x, y)
                    } else {
                        if (frustOpen) forward(TOUCH_MOVE, x, y)
                        if (drag == DRAG_PENDING && !gestureIsTap) decideDrag(x, y, event.eventTime)
                    }
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val index = event.actionIndex
                if (activePointerId != NO_POINTER && event.getPointerId(index) == activePointerId) {
                    val tap = gestureIsTap &&
                        event.eventTime - tapDownTime < ViewConfiguration.getLongPressTimeout()
                    gestureIsTap = false
                    if (drag == DRAG_NESTED) {
                        trackVelocity(event)
                        endNestedDrag(event.getX(index), event.getY(index))
                    } else if (frustOpen) {
                        forward(TOUCH_UP, event.getX(index), event.getY(index), tap)
                    }
                    frustOpen = false
                    endDrag()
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

    /**
     * At the touch slop: a vertical drag that a nested-scrolling parent accepts
     * becomes [DRAG_NESTED]; any other (horizontal, after a long press, no
     * parent) stays frust's alone.
     */
    private fun decideDrag(x: Float, y: Float, time: Long) {
        val vertical = abs(y - tapDownY) > abs(x - tapDownX)
        val early = time - tapDownTime < ViewConfiguration.getLongPressTimeout()
        drag = if (vertical && early && startNestedScroll(ViewCompat.SCROLL_AXIS_VERTICAL, ViewCompat.TYPE_TOUCH)) {
            DRAG_NESTED
        } else {
            DRAG_OWN
        }
        touchY = y
    }

    /** One move of a nested drag: share its vertical travel between the parent and frust. */
    private fun nestedMove(x: Float, y: Float) {
        val raw = touchY - y + carryY
        var dy = raw.toInt()
        carryY = raw - dy
        touchY = y
        if (dy == 0) {
            if (frustOpen && x != lastX) forward(TOUCH_MOVE, x, lastY)
            return
        }
        // Upward travel goes to the parent first; downward only once frust cannot take it.
        if (dy > 0 || atStart) dy -= preScroll(dy)
        if (dy == 0) return
        val used = scrollFrust(x, dy)
        dy -= used
        if (dy < 0 && atStart) dy -= preScroll(dy)
        if (nested.dispatchNestedScroll(0, used, 0, dy, scrollOffset, ViewCompat.TYPE_TOUCH)) applyOffset()
    }

    /** Offer [dy] to the parent; returns what it took, cancelling frust's gesture when it took any. */
    private fun preScroll(dy: Int): Int {
        scrollConsumed[1] = 0
        if (!nested.dispatchNestedPreScroll(0, dy, scrollConsumed, scrollOffset, ViewCompat.TYPE_TOUCH)) return 0
        applyOffset()
        val taken = scrollConsumed[1]
        if (taken != 0) cancelFrust()
        return taken
    }

    /** The parent moved this view: keep that out of the next move's travel and of the velocity. */
    private fun applyOffset() {
        touchY -= scrollOffset[1]
        nestedYOffset += scrollOffset[1]
    }

    /**
     * Hand frust [dy] px of travel and return what it consumed, clamped to
     * [dy]; reopens frust's gesture when the parent had taken it. Past frust's
     * slop, a move it consumed nothing of marks that direction as one it cannot take.
     */
    private fun scrollFrust(x: Float, dy: Int): Int {
        if (!frustOpen) {
            frustOpen = true
            reopened = true
            reopenedScrolled = false
            atStart = false
            atEnd = false
            frustDownY = lastY
            forward(TOUCH_DOWN, x, lastY)
        }
        val pastSlop = abs(lastY - frustDownY) > FRUST_TOUCH_SLOP_DP * resources.displayMetrics.density + 1f
        val packed = forward(TOUCH_MOVE, x, lastY - dy)
        val used = Float.fromBits(packed.toInt()).roundToInt().coerceIn(minOf(0, dy), maxOf(0, dy))
        if (used != 0) reopenedScrolled = true
        if (pastSlop) {
            if (dy < 0) atStart = used == 0 else atEnd = used == 0
        }
        return used
    }

    /**
     * The release of a nested drag: the last travel, then the fling velocity
     * to the parent. Frust's gesture ends with an up only when the parent left
     * the fling and, for a reopened gesture, frust scrolled in it.
     */
    private fun endNestedDrag(x: Float, y: Float) {
        nestedMove(x, y)
        var flingTaken = false
        val tracker = velocityTracker
        if (tracker != null) {
            val config = ViewConfiguration.get(context)
            tracker.computeCurrentVelocity(1000, config.scaledMaximumFlingVelocity.toFloat())
            val velocity = -tracker.getYVelocity(activePointerId)
            if (abs(velocity) >= config.scaledMinimumFlingVelocity) {
                flingTaken = nested.dispatchNestedPreFling(0f, velocity)
                if (!flingTaken) nested.dispatchNestedFling(0f, velocity, frustOpen)
            }
        }
        if (frustOpen) {
            if (!flingTaken && (!reopened || reopenedScrolled)) forward(TOUCH_UP, x, lastY) else cancelFrust()
        }
    }

    /** Record [event] for the release velocity, in window terms (this view may have moved). */
    private fun trackVelocity(event: MotionEvent) {
        val tracker = velocityTracker ?: VelocityTracker.obtain().also { velocityTracker = it }
        val copy = MotionEvent.obtain(event)
        copy.offsetLocation(0f, nestedYOffset.toFloat())
        tracker.addMovement(copy)
        copy.recycle()
    }

    /** End the drag's nested scroll and velocity tracking; a no-op between drags. */
    private fun endDrag() {
        if (drag == DRAG_NESTED) stopNestedScroll(ViewCompat.TYPE_TOUCH)
        drag = DRAG_NONE
        velocityTracker?.recycle()
        velocityTracker = null
    }

    /** End the forwarded gesture with a cancel at its last position; a no-op between gestures. */
    internal fun cancelGesture() {
        if (activePointerId == NO_POINTER) return
        gestureIsTap = false
        cancelFrust()
        endDrag()
        activePointerId = NO_POINTER
    }

    /** Cancel frust's open gesture at the position it last saw. */
    private fun cancelFrust() {
        if (!frustOpen) return
        frustOpen = false
        frustView.hostedTouch(surfaceId, TOUCH_CANCEL, activePointerId, lastX, lastY)
    }

    /** Send frust one contact at ([x], [y]); returns the native call's packed consumed scroll. */
    private fun forward(action: Int, x: Float, y: Float, tap: Boolean = false): Long {
        lastX = x
        lastY = y
        return frustView.hostedTouch(surfaceId, action, activePointerId, x, y, tap)
    }

    /** Whether frust can take a drag that way, as far as this gesture has shown. */
    override fun canScrollVertically(direction: Int): Boolean =
        if (direction < 0) !atStart else direction > 0 && !atEnd

    override fun setNestedScrollingEnabled(enabled: Boolean) {
        nested.isNestedScrollingEnabled = enabled
    }

    override fun isNestedScrollingEnabled(): Boolean = nested.isNestedScrollingEnabled

    override fun startNestedScroll(axes: Int): Boolean = nested.startNestedScroll(axes)

    override fun startNestedScroll(axes: Int, type: Int): Boolean = nested.startNestedScroll(axes, type)

    override fun stopNestedScroll() = nested.stopNestedScroll()

    override fun stopNestedScroll(type: Int) = nested.stopNestedScroll(type)

    override fun hasNestedScrollingParent(): Boolean = nested.hasNestedScrollingParent()

    override fun hasNestedScrollingParent(type: Int): Boolean = nested.hasNestedScrollingParent(type)

    override fun dispatchNestedScroll(
        dxConsumed: Int,
        dyConsumed: Int,
        dxUnconsumed: Int,
        dyUnconsumed: Int,
        offsetInWindow: IntArray?,
    ): Boolean = nested.dispatchNestedScroll(dxConsumed, dyConsumed, dxUnconsumed, dyUnconsumed, offsetInWindow)

    override fun dispatchNestedScroll(
        dxConsumed: Int,
        dyConsumed: Int,
        dxUnconsumed: Int,
        dyUnconsumed: Int,
        offsetInWindow: IntArray?,
        type: Int,
    ): Boolean = nested.dispatchNestedScroll(dxConsumed, dyConsumed, dxUnconsumed, dyUnconsumed, offsetInWindow, type)

    override fun dispatchNestedScroll(
        dxConsumed: Int,
        dyConsumed: Int,
        dxUnconsumed: Int,
        dyUnconsumed: Int,
        offsetInWindow: IntArray?,
        type: Int,
        consumed: IntArray,
    ) = nested.dispatchNestedScroll(dxConsumed, dyConsumed, dxUnconsumed, dyUnconsumed, offsetInWindow, type, consumed)

    override fun dispatchNestedPreScroll(dx: Int, dy: Int, consumed: IntArray?, offsetInWindow: IntArray?): Boolean =
        nested.dispatchNestedPreScroll(dx, dy, consumed, offsetInWindow)

    override fun dispatchNestedPreScroll(
        dx: Int,
        dy: Int,
        consumed: IntArray?,
        offsetInWindow: IntArray?,
        type: Int,
    ): Boolean = nested.dispatchNestedPreScroll(dx, dy, consumed, offsetInWindow, type)

    override fun dispatchNestedFling(velocityX: Float, velocityY: Float, consumed: Boolean): Boolean =
        nested.dispatchNestedFling(velocityX, velocityY, consumed)

    override fun dispatchNestedPreFling(velocityX: Float, velocityY: Float): Boolean =
        nested.dispatchNestedPreFling(velocityX, velocityY)

    override fun getAccessibilityNodeProvider(): AccessibilityNodeProvider? =
        super.getAccessibilityNodeProvider()?.let { frustView.notingActions(it) }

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

        // A gesture's drag: none, not yet past the slop, frust's alone, or
        // shared with a nested-scrolling parent.
        const val DRAG_NONE = 0
        const val DRAG_PENDING = 1
        const val DRAG_OWN = 2
        const val DRAG_NESTED = 3

        /** frust-core's `TOUCH_SLOP` (logical px, which are dp here): a scroll takes a drag past it. */
        const val FRUST_TOUCH_SLOP_DP = 18f

        // `nativeHostedTouch`'s action ABI, the main surface's `nativeOnTouch`
        // codes (decoded by `ffi_support::touch_phase_from_action`) — DO NOT
        // renumber without changing both sides.
        const val TOUCH_DOWN = 0
        const val TOUCH_MOVE = 1
        const val TOUCH_UP = 2
        const val TOUCH_CANCEL = 3
    }
}
