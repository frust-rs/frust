package dev.frust

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.res.Configuration
import android.database.ContentObserver
import android.graphics.PixelFormat
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.text.Editable
import android.text.InputType
import android.text.Selection
import android.text.SpannableStringBuilder
import android.util.Log
import android.util.TypedValue
import android.view.Choreographer
import android.view.InputDevice
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeProvider
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import dev.accesskit.android.Delegate
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import org.json.JSONException
import org.json.JSONObject

/**
 * The Frust Android render surface. Package
 * `dev.frust` is fixed across every app — it's what keeps the JNI export
 * names (`Java_dev_frust_FrustSurfaceView_native*`) stable, so do not
 * rename or move this file. The hosting activity (normally [FrustActivity],
 * in the app's own package) owns the activity lifecycle and forwards
 * `onResume`/`onPause`/`onDestroy` here.
 *
 * The native library is NOT loaded by constructing this view: a host must
 * call [loadNativeLibrary] first (as [FrustActivity.onCreate] does), since
 * the library's name is the app's, not the framework's.
 *
 * Soft-keyboard text input uses the Flutter-proven
 * **state-sync** contract, not op-forwarding: [FrustInputConnection] owns
 * composition mechanics against a mirror [Editable], pushes the whole editing
 * state into Rust via `nativeImeApply`, then pulls the reconciled state back via
 * `nativeImeState` to keep the `InputMethodManager` synchronised.
 *
 * Clipboard access is this side's job (`ClipboardManager` is a system service
 * with no Rust-reachable counterpart): the framework publishes copy/paste
 * intent, [syncClipboard] drains it once per frame, and every inbound verb —
 * the IME's own actions ([FrustInputConnection.performContextMenuAction]), a
 * hardware `Ctrl` chord ([onKeyDown]), and the answer to a paste request —
 * arrives through the one `nativeEditCommand` seam.
 *
 * **The selection toolbar is the framework's, not the platform's.** Frust draws
 * its own bar over a selection
 * (`frust_core::SelectionToolbarPolicy::Framework`, the default), so this view
 * deliberately installs **no `ActionMode.Callback` and no `GestureDetector`**.
 * Adding either would raise a second, competing toolbar over the framework's
 * own and take the long-press that summons it — the same choice Flutter makes
 * on this platform.
 *
 * `androidx.core` backs the inset listener
 * ([dispatchInsets]) and status/nav-bar icon contrast
 * ([updateSystemBarsAppearance]) below — the only AndroidX dependency this
 * view uses.
 */
class FrustSurfaceView(
    context: Context,
    /**
     * Host opt-in for a **translucent** (Mode B) render surface, where Frust
     * paints an alpha channel over native sibling views hosted BELOW the
     * surface (platform-views feature). Pass `true` for an app that composites
     * Frust content over native `View`s ([FrustViewHost] reads this to pick the
     * host z-order); the default `false` keeps the opaque (Mode A) surface
     * every app has always had. [FrustActivity.translucentSurface] is the
     * override point an app flips.
     *
     * When `true`, [surfaceCreated] latches the alpha surface on the Rust
     * side via `nativeSetSurfaceMode(true)` BEFORE `nativeInit`, and the
     * [init] block configures the `SurfaceHolder` for the translucent
     * recipe (`PixelFormat.TRANSLUCENT` + `setZOrderOnTop(true)`). The
     * on-top z-order (surface above the window) is needed for native
     * sibling views to composite; media-overlay below-window arrangement
     * erased them. Input routing is unchanged — device-verified: a
     * SurfaceView does not consume input, so taps still reach the frust
     * content painted over a hosted slot.
     *
     * **This parameter is the whole Mode B switch: it must drive the
     * `SurfaceHolder` pixel format, the [FrustViewHost] z-order
     * arrangement, AND the `nativeSetSurfaceMode` declaration together.**
     * Flipping only some of them is a defect — the Rust side trusts
     * `nativeSetSurfaceMode(true)` as proof the window is *already*
     * translucent; calling it without the matching `PixelFormat.TRANSLUCENT`
     * clears to a transparent base and punches an otherwise-opaque
     * swapchain, painting black rectangles where the hole should show
     * through instead. It must also stay paired with the Rust-side
     * `declare_host_translucent_surface` latch: the shell reads that latch
     * once, at surface-creation time, so a mismatch is a startup-visible
     * failure rather than a recoverable one. This is also why there is no
     * app-Rust equivalent call — only a host may declare translucency.
     */
    val translucentSurface: Boolean = false,
) : SurfaceView(context),
    SurfaceHolder.Callback,
    Choreographer.FrameCallback,
    Delegate.CustomActionHost {

    companion object {
        /**
         * Latched by the first successful [loadNativeLibrary] call — the library
         * name is the app's, not the framework's, so this module cannot load it
         * from a static initializer the way a per-app generated copy of this file
         * used to.
         *
         * Plain Boolean (not AtomicBoolean) since the only access path
         * ([loadNativeLibrary]) is @Synchronized; the monitor lock provides the
         * necessary exclusion, and AtomicBoolean's CAS would be redundant.
         */
        private var libraryLoaded = false

        /** Whether [loadNativeLibrary] has succeeded in this process. */
        internal val isNativeLibraryLoaded: Boolean
            @Synchronized get() = libraryLoaded

        /**
         * How long a URI-backed clipboard resolution's answer stays wanted,
         * in milliseconds of `SystemClock.uptimeMillis` (which does not
         * advance in deep sleep, so a device suspended mid-read does not
         * burn the budget).
         *
         * `ClipData.Item.coerceToText` reaches into the CLIP OWNER's process,
         * so how long it takes — or whether it returns at all — is that app's
         * decision, not this one's. Two seconds is well past any healthy
         * `ContentProvider` round-trip and well short of the user having
         * moved on and forgotten they asked. An answer arriving later is
         * dropped rather than pasted: see [readClipboardTextAsync].
         *
         * Measured from the ask being answered, which is the most recent one:
         * a paste asked for while a resolution is outstanding folds into it
         * and re-stamps this budget from its own press, so the window always
         * belongs to the press still waiting on it.
         */
        private const val CLIPBOARD_RESOLUTION_TIMEOUT_MS = 2_000L

        /**
         * Load the app's Rust native library (the `.so` carrying the
         * `Java_dev_frust_FrustSurfaceView_native*` exports) by `name` — the
         * `System.loadLibrary` base name, i.e. `libfoo.so` is `"foo"`.
         *
         * Idempotent; safe to call from any thread. Loads the library on the
         * first successful call and leaves the flag latched, so a second call
         * after success is a silent no-op and does not re-invoke
         * `System.loadLibrary`. A load failure propagates (an
         * `UnsatisfiedLinkError`) and leaves the flag clear, so a later retry
         * (e.g. after fixing a missing `.so` or ABI mismatch) re-attempts the
         * load rather than silently succeeding.
         *
         * **Single-library shape**: a caller that invokes this with different
         * `name` values will load the first, ignore the rest. This is the only
         * supported configuration today; multi-library hosting is not
         * implemented.
         *
         * Must run before any native method on this view is reached;
         * [FrustActivity.onCreate] calls it before constructing the view, and
         * [FrustNativeLibrary.ensureLoaded] for components with no Activity.
         * `@Synchronized` so a concurrent second caller cannot return while the
         * first is still inside `System.loadLibrary`.
         */
        @JvmStatic
        @Synchronized
        fun loadNativeLibrary(name: String) {
            if (!libraryLoaded) {
                System.loadLibrary(name)
                libraryLoaded = true
            }
        }

        /**
         * Wire values `nativeImeState`'s `"keyboardType"` field carries
         * (encoded on the Rust side by
         * `frust_shell_android::jni_glue::keyboard_type_wire` from
         * `frust_core::event::KeyboardType`). Any other value is treated as
         * [KEYBOARD_TYPE_TEXT] by [applyImeKeyboardType]: the type is a
         * layout hint, never a security classification.
         */
        private const val KEYBOARD_TYPE_TEXT = "text"
        private const val KEYBOARD_TYPE_NUMBER = "number"
        private const val KEYBOARD_TYPE_SIGNED_NUMBER = "signedNumber"
        private const val KEYBOARD_TYPE_DECIMAL = "decimal"
        private const val KEYBOARD_TYPE_SIGNED_DECIMAL = "signedDecimal"
        private const val KEYBOARD_TYPE_PHONE = "phone"
        private const val KEYBOARD_TYPE_EMAIL = "email"
        private const val KEYBOARD_TYPE_URL = "url"

        /**
         * [ImeWireState.hostedSurface] for a field on this surface: the IME
         * JSON carries no `"hostedSurface"` key then (hosted ids are never
         * negative; the `hostedSurface` op's own parse uses the same `-1`).
         */
        private const val NO_HOSTED_SURFACE = -1L

        /**
         * `nativeEditCommand`'s fixed command ABI, decoded on the Rust side by
         * `frust_shell_android::ffi_support::edit_command_from_code` — DO NOT
         * renumber without changing both sides. An unrecognised code is
         * dropped there rather than defaulted to a verb, since every verb here
         * edits the focused field's document.
         */
        private const val EDIT_COMMAND_COPY = 0
        private const val EDIT_COMMAND_CUT = 1
        private const val EDIT_COMMAND_PASTE = 2
        private const val EDIT_COMMAND_SELECT_ALL = 3

        /**
         * `nativeOnKey`'s `action` ABI, decoded on the Rust side by
         * `frust_shell_common::hardware_key::KeyAction::from_code` — DO NOT
         * renumber without changing both sides. An unknown code is dropped
         * there and answered [KEY_VERDICT_NOT_DELIVERED].
         */
        private const val KEY_ACTION_DOWN = 0
        private const val KEY_ACTION_UP = 1
        private const val KEY_ACTION_MODIFIERS = 2
        private const val KEY_ACTION_CANCEL = 3

        /** `nativeOnContact`'s tool codes: DO NOT renumber without changing `app/input.rs`. */
        private const val CONTACT_TOOL_FINGER = 0
        private const val CONTACT_TOOL_PEN = 1
        private const val CONTACT_TOOL_ERASER = 2

        /** `nativeOnContact`'s "no pressure reported": any negative value. */
        private const val CONTACT_NO_PRESSURE = -1f

        /**
         * `nativeOnMouseButton`'s `phase` and `button` ABI, decoded on the Rust
         * side by `frust_shell_common::mouse_pointer::mouse_phase_from_code` and
         * `mouse_button_from_code` — DO NOT renumber without changing both
         * sides. An unknown code is dropped there.
         */
        private const val MOUSE_PHASE_DOWN = 0
        private const val MOUSE_PHASE_UP = 1
        private const val MOUSE_PHASE_CANCEL = 2
        private const val MOUSE_BUTTON_PRIMARY = 0
        private const val MOUSE_BUTTON_SECONDARY = 1
        private const val MOUSE_BUTTON_MIDDLE = 2

        /**
         * The platform buttons forwarded through `nativeOnMouseButton`; back,
         * forward and stylus buttons are left to the platform.
         */
        private const val MOUSE_BUTTON_MASK =
            MotionEvent.BUTTON_PRIMARY or MotionEvent.BUTTON_SECONDARY or MotionEvent.BUTTON_TERTIARY

        /** [MOUSE_BUTTON_MASK]'s buttons one by one, in the order their edges go out. */
        private val MOUSE_BUTTONS =
            intArrayOf(MotionEvent.BUTTON_PRIMARY, MotionEvent.BUTTON_SECONDARY, MotionEvent.BUTTON_TERTIARY)

        /** The `nativeOnMouseButton` code of one platform button in [MOUSE_BUTTON_MASK]. */
        private fun mouseButtonCode(platformButton: Int): Int =
            when (platformButton) {
                MotionEvent.BUTTON_SECONDARY -> MOUSE_BUTTON_SECONDARY
                MotionEvent.BUTTON_TERTIARY -> MOUSE_BUTTON_MIDDLE
                else -> MOUSE_BUTTON_PRIMARY
            }

        /**
         * `nativeOnKey`'s answer (`frust_shell_common::hardware_key::KeyVerdict`):
         * nothing reached the tree, so the platform handles the key as usual.
         */
        private const val KEY_VERDICT_NOT_DELIVERED = 0

        /** The tree saw the key and a widget declined it ([onKeyDown]'s declined rules). */
        private const val KEY_VERDICT_DELIVERED = 1

        /** A widget took the key: the platform must not act on it again. */
        private const val KEY_VERDICT_HANDLED = 2

        /**
         * The tree saw the key and the focused field left it to the platform text
         * system, as during a composition ([onKeyDown]'s left rules, [leftKeyInField]).
         */
        private const val KEY_VERDICT_LEFT = 3

        /** Trace-only verdict: the key was typed without being offered to the framework. */
        private const val KEY_VERDICT_NOT_OFFERED = -1

        /**
         * logcat tag of the hardware-key trace, off unless
         * `adb shell setprop log.tag.frust-keys DEBUG`. Names the stage and the
         * route a key took, never the character it typed.
         */
        private const val KEY_TAG = "frust-keys"

        /**
         * Keys never offered to the framework: system, media, telephony and
         * assistant keys always stay the platform's. [KeyEvent.isSystem]
         * already covers most of them; this names every one explicitly.
         */
        private fun neverIntercepted(keyCode: Int): Boolean =
            when (keyCode) {
                KeyEvent.KEYCODE_BACK,
                KeyEvent.KEYCODE_HOME,
                KeyEvent.KEYCODE_APP_SWITCH,
                KeyEvent.KEYCODE_MENU,
                KeyEvent.KEYCODE_POWER,
                KeyEvent.KEYCODE_SLEEP,
                KeyEvent.KEYCODE_WAKEUP,
                KeyEvent.KEYCODE_VOLUME_UP,
                KeyEvent.KEYCODE_VOLUME_DOWN,
                KeyEvent.KEYCODE_VOLUME_MUTE,
                KeyEvent.KEYCODE_MUTE,
                KeyEvent.KEYCODE_MEDIA_PLAY,
                KeyEvent.KEYCODE_MEDIA_PAUSE,
                KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE,
                KeyEvent.KEYCODE_MEDIA_STOP,
                KeyEvent.KEYCODE_MEDIA_NEXT,
                KeyEvent.KEYCODE_MEDIA_PREVIOUS,
                KeyEvent.KEYCODE_MEDIA_REWIND,
                KeyEvent.KEYCODE_MEDIA_FAST_FORWARD,
                KeyEvent.KEYCODE_MEDIA_RECORD,
                KeyEvent.KEYCODE_MEDIA_EJECT,
                KeyEvent.KEYCODE_MEDIA_CLOSE,
                KeyEvent.KEYCODE_MEDIA_AUDIO_TRACK,
                KeyEvent.KEYCODE_MEDIA_TOP_MENU,
                KeyEvent.KEYCODE_MEDIA_SKIP_FORWARD,
                KeyEvent.KEYCODE_MEDIA_SKIP_BACKWARD,
                KeyEvent.KEYCODE_MEDIA_STEP_FORWARD,
                KeyEvent.KEYCODE_MEDIA_STEP_BACKWARD,
                KeyEvent.KEYCODE_HEADSETHOOK,
                KeyEvent.KEYCODE_CAMERA,
                KeyEvent.KEYCODE_FOCUS,
                KeyEvent.KEYCODE_SEARCH,
                KeyEvent.KEYCODE_ASSIST,
                KeyEvent.KEYCODE_VOICE_ASSIST,
                KeyEvent.KEYCODE_NOTIFICATION,
                KeyEvent.KEYCODE_BRIGHTNESS_UP,
                KeyEvent.KEYCODE_BRIGHTNESS_DOWN,
                KeyEvent.KEYCODE_CALL,
                KeyEvent.KEYCODE_ENDCALL,
                KeyEvent.KEYCODE_ALL_APPS,
                -> true
                else -> false
            }

        /** A `getUnicodeChar` result with a dead key (combining accent) read as none. */
        private fun plainCodePoint(codePoint: Int): Int =
            if (codePoint and KeyCharacterMap.COMBINING_ACCENT != 0) 0 else codePoint

        // `EditText`'s handwriting bounds: how far past its edges a stroke may start.
        private const val HANDWRITING_BOUNDS_X_DP = 10f
        private const val HANDWRITING_BOUNDS_Y_DP = 40f

        /**
         * Turn off [view]'s automatic handwriting, which would start a session
         * for a stylus stroke anywhere in it: a frust surface is a whole window
         * of content, and [trackHandwriting] starts one over the field only.
         */
        internal fun disableAutoHandwriting(view: View) {
            if (Build.VERSION.SDK_INT >= 34) {
                view.isAutoHandwritingEnabled = false
            }
        }

        /** logcat tag for this view's best-effort clipboard diagnostics. */
        private const val TAG = "frust"

        /** Ticks averaged into one `frust-perf jni` line. */
        private const val PERF_JNI_WINDOW = 120

        /** `nativeFrameSync` bit 0: the published IME surface moved. */
        private const val FRAME_SYNC_IME_CHANGED = 1L shl 0

        /** Bit 1: a clipboard write is waiting. */
        private const val FRAME_SYNC_CLIPBOARD_WRITE = 1L shl 1

        /** Bit 2: a paste request is waiting. */
        private const val FRAME_SYNC_PASTE_REQUEST = 1L shl 2

        /** Bit 3: the system-UI override generation advanced. */
        private const val FRAME_SYNC_SYSTEM_UI_CHANGED = 1L shl 3

        /** Bit 4: the app's resolved brightness flipped. */
        private const val FRAME_SYNC_DARK_CHANGED = 1L shl 4

        /**
         * Decode the low byte of `nativeSystemUiState`'s packed `u64` (task
         * 03's `system_ui::encoded_state()` doc comment:
         * `(generation << 8) | mode_bits`, low byte: `0..=4` is the mode
         * discriminant, bit 4 (`0x10`) = Manual's `top`, bit 5 (`0x20`) =
         * Manual's `bottom`) into a [SystemUiMode]. `low` must already be
         * masked to the low byte by the caller.
         */
        private fun decodeSystemUiMode(low: Long): SystemUiMode =
            when ((low and 0x0FL).toInt()) {
                0 -> SystemUiMode.EdgeToEdge
                1 -> SystemUiMode.Immersive
                2 -> SystemUiMode.ImmersiveSticky
                3 -> SystemUiMode.LeanBack
                else -> SystemUiMode.Manual(
                    top = (low and 0x10L) != 0L,
                    bottom = (low and 0x20L) != 0L,
                )
            }
    }

    /**
     * Decoded mirror of `frust_shell_common::system_ui::SystemUiMode`
     * (Flutter `SystemUiMode` parity) — the vocabulary
     * [pollSystemUiState] decodes `nativeSystemUiState`'s packed `u64`
     * into for [onSystemUiModeChanged]. `MainActivity` applies
     * one of these via `WindowInsetsControllerCompat`. Declared in the class
     * body, NOT the companion object: Kotlin resolves companion members
     * (`FrustSurfaceView.decodeSystemUiMode`) through the outer class name,
     * but never companion-nested *types* — `FrustSurfaceView.SystemUiMode`
     * only compiles with the declaration here.
     */
    sealed class SystemUiMode {
        object EdgeToEdge : SystemUiMode()
        object Immersive : SystemUiMode()
        object ImmersiveSticky : SystemUiMode()
        object LeanBack : SystemUiMode()
        data class Manual(val top: Boolean, val bottom: Boolean) : SystemUiMode()
    }

    // JNI exports implemented by `frust-shell-android` — these names and
    // signatures are load-bearing, matched exactly by
    // `#[no_mangle] extern "system" fn Java_dev_frust_*`.
    // `cacheDir` is the app's `context.cacheDir.absolutePath` — the Rust side
    // persists the wgpu pipeline cache under it (`<cacheDir>/frust/`) so a
    // warm start skips Vulkan shader-pipeline compilation. The JNI symbol name is
    // unchanged (it doesn't encode params); this signature and the Rust
    // `native_init` gained the parameter together.
    private external fun nativeInit(surface: Surface, scaleFactor: Float, cacheDir: String): Long

    // `density` is `resources.displayMetrics.density`
    // for the current configuration — a BREAKING signature change from the
    // pre-parity three-arg form; the Rust `native_on_surface_changed` gained
    // the same trailing parameter in lockstep.
    private external fun nativeOnSurfaceChanged(
        handle: Long,
        surface: Surface,
        width: Int,
        height: Int,
        density: Float,
    )

    private external fun nativeOnSurfaceDestroyed(handle: Long)

    // Returns whether the framework is still healthy: `false` signals a FATAL,
    // unrecoverable render-thread failure (the first surface install could not
    // succeed — an incapable GPU/driver), on which [doFrame] stops the
    // Choreographer loop instead of driving doomed frames against a permanent
    // black screen. The JNI symbol name is unchanged; this `Boolean` return moves
    // in lockstep with the Rust `native_on_frame` signature.
    private external fun nativeOnFrame(handle: Long, frameTimeNanos: Long): Boolean

    // Touch delivery. `action` is a fixed numeric ABI shared with the
    // Rust `nativeOnTouch` glue — DO NOT renumber without changing both sides:
    //   0 = down (ACTION_DOWN / ACTION_POINTER_DOWN)
    //   1 = move (ACTION_MOVE)
    //   2 = up   (ACTION_UP / ACTION_POINTER_UP)
    //   3 = cancel (ACTION_CANCEL)
    // `pointerId` is that contact's own `MotionEvent.getPointerId(index)` —
    // one call per active contact, never just the primary one (see
    // [onTouchEvent]). `x`/`y` are physical, view-local pixels
    // (`MotionEvent.getX/getY(index)`); the Rust side divides by the display
    // density to get logical coordinates.
    private external fun nativeOnTouch(handle: Long, action: Int, pointerId: Int, x: Float, y: Float)

    // [nativeOnTouch] plus what the contact reports; the touch path sends every
    // contact here. `tool` is a `CONTACT_TOOL_*` code (DO NOT renumber without
    // changing `app/input.rs`), `pressure` 0..1 or negative for "not reported",
    // `tilt`/`orientation` radians or NaN for "not reported".
    private external fun nativeOnContact(
        handle: Long,
        action: Int,
        pointerId: Int,
        x: Float,
        y: Float,
        tool: Int,
        pressure: Float,
        tilt: Float,
        orientation: Float,
    )

    // Mouse and trackpad delivery, hand-written in `jni_glue.rs`; see
    // [dispatchGenericMotionEvent], [onGenericMotionEvent] and
    // [dispatchMouseContact] for which platform events feed each entry. Every
    // call is a mouse-identity pointer on the Rust side, never a touch contact.
    // `x`/`y` are physical, view-local px like [nativeOnTouch]'s; the Rust side
    // divides by the display density.
    //  - [nativeOnMouseHover]: the pointer moved, with or without a button held
    //    (a move with a button held is a drag on the Rust side).
    //  - [nativeOnMouseButton]: `phase` is [MOUSE_PHASE_DOWN]/[MOUSE_PHASE_UP]/
    //    [MOUSE_PHASE_CANCEL], `button` the [MOUSE_BUTTON_PRIMARY] family; an
    //    unknown code is dropped.
    //  - [nativeOnMouseScroll]: `dx`/`dy` are physical px in frust's sense, a
    //    positive `dy` growing the scroll offset (the content moves up).
    //  - [nativeOnMouseZoom]: a wheel turn with Ctrl held, sent in place of the
    //    scroll; `steps` is in wheel notches, positive away from the user.
    //  - [nativeOnMouseLeft]: the pointer left the view; ends any standing hover.
    private external fun nativeOnMouseHover(handle: Long, x: Float, y: Float)

    private external fun nativeOnMouseButton(handle: Long, phase: Int, button: Int, x: Float, y: Float)

    private external fun nativeOnMouseScroll(handle: Long, x: Float, y: Float, dx: Float, dy: Float)

    private external fun nativeOnMouseZoom(handle: Long, x: Float, y: Float, steps: Float)

    private external fun nativeOnMouseLeft(handle: Long)

    private external fun nativeOnStart(handle: Long)

    private external fun nativeOnStop(handle: Long)

    private external fun nativeOnTrimMemory(handle: Long, level: Int)

    private external fun nativeOnWindowFocusChanged(handle: Long, hasFocus: Boolean)

    private external fun nativeOnResume(handle: Long)

    private external fun nativeOnPause(handle: Long)

    // Replays the activity's started / resumed / window-focus facts onto a
    // handle created after those callbacks ran (see [surfaceCreated]).
    private external fun nativeSyncLifecycle(handle: Long, started: Boolean, resumed: Boolean, focused: Boolean)

    private external fun nativeOnDestroy(handle: Long)

    // IME state-sync exports. Indices are UTF-16 code units
    // (Java-native), passed through the Rust seam unchanged.
    private external fun nativeImeApply(
        handle: Long,
        text: String,
        selBase: Int,
        selExt: Int,
        compBase: Int,
        compExt: Int,
    )

    // Returns JSON (`{"active":..,"text":..,"selBase":..,...}`) or null when there
    // is no live native handle.
    private external fun nativeImeState(handle: Long): String?

    // The focused editor's rectangle, `[x, y, width, height]` in physical px in
    // the space of [imeEditor] (a hosted view's own space for a field inside
    // it). Empty or null when nothing editable is focused.
    private external fun nativeImeEditorRect(handle: Long): FloatArray?

    private external fun nativeImeAction(handle: Long, action: Int)

    // Clipboard exports. The host clipboard is the JVM's
    // (`ClipboardManager` is a system service with no Rust-reachable
    // counterpart), so the framework publishes intent and this side performs
    // the actual read/write — see [syncClipboard].

    // Drains (and clears) the text a focused editable asked to put on the
    // system clipboard, or null when nothing was copied / there is no live
    // handle. A one-shot edge: a drained value that is dropped here is lost.
    private external fun nativeTakeClipboardWrite(handle: Long): String?

    // Drains (and clears) whether a focused editable asked this side to read
    // the system clipboard back to it. The answer is delivered as a separate
    // [nativeEditCommand] paste call rather than a return value, because the
    // read happens here and may legitimately yield nothing.
    private external fun nativeTakePasteRequest(handle: Long): Boolean

    // One decoded clipboard/selection verb for the focused editable. `cmd` is a
    // fixed numeric ABI shared with the Rust `nativeEditCommand` glue — DO NOT
    // renumber without changing both sides:
    //   0 = copy
    //   1 = cut
    //   2 = paste (`text` carries the clipboard content)
    //   3 = select all
    // `text` is read only for a paste and is null for every other verb. An
    // unrecognised code is dropped on the Rust side, never defaulted to a verb.
    // See [EDIT_COMMAND_COPY] and friends for the constants to pass.
    private external fun nativeEditCommand(handle: Long, cmd: Int, text: String?)

    // One hardware or injected key callback. `action` is the [KEY_ACTION_DOWN]
    // family; `unicodeChar`/`baseChar` are the typed code point and the one
    // without Ctrl/Meta/Alt (`0` for none or a dead key); `metaState` is
    // `KeyEvent.getMetaState()`. Returns a [KEY_VERDICT_HANDLED]-family code.
    // All mapping and routing lives in `frust_shell_common::hardware_key`.
    private external fun nativeOnKey(
        handle: Long,
        action: Int,
        keyCode: Int,
        unicodeChar: Int,
        baseChar: Int,
        metaState: Int,
        repeatCount: Int,
    ): Int

    // The soft keyboard's Backspace had nothing to delete (caret at 0, no
    // selection), so the platform buffer did not change and Rust was told
    // nothing. Delivers a Backspace press and release to the focused widget.
    // Returns whether the tree took it.
    private external fun nativeOnSoftBackspace(handle: Long): Boolean

    // Appearance: flip the app's theme brightness between
    // light and dark. `dark` mirrors Configuration.UI_MODE_NIGHT_YES — see
    // [isDarkMode]. Called once right after `nativeInit` returns a handle and
    // again on every `onConfigurationChanged` (the manifest declares `uiMode`
    // in `android:configChanges` so a system dark-mode toggle reaches here
    // instead of recreating the activity).
    private external fun nativeSetAppearance(handle: Long, dark: Boolean)

    // The read half of the appearance seam: whether the APP's currently
    // active theme is dark right now — NOT a re-read of `Configuration.
    // uiMode`. Kotlin trusted the device's own dark-mode preference for
    // status-bar icon contrast ([updateSystemBarsAppearance]); that silently
    // disagrees with the app's actual theme whenever an app-forced
    // `frust::set_app_theme` override (or a design system's seeded default)
    // is in play, painting invisible (light-on-light or dark-on-dark) icons.
    // Called right after every [nativeSetAppearance] ([surfaceCreated],
    // [onConfigurationChanged]) and once per frame ([pollAppBrightness]) —
    // the per-frame poll is what picks up a runtime `set_app_theme`/
    // `clear_app_theme` call, which has no `Configuration` event of its own
    // to ride in on.
    private external fun nativeAppIsDark(handle: Long): Boolean

    // The status bar's icon colour: the app's `frust::set_status_bar_style`
    // override, else the theme's brightness. The status bar only; the
    // navigation bar follows [nativeAppIsDark].
    private external fun nativeStatusBarIconsAreLight(handle: Long): Boolean

    // Reduced motion: apply the platform's reduce-motion
    // accessibility preference to the app's motion tokens. `reduce` mirrors
    // `Settings.Global.ANIMATOR_DURATION_SCALE == 0f` — see
    // [reduceMotionEnabled]. Called once right after `nativeInit` returns a
    // handle, again from [onResume] (the setting is toggled in Settings, i.e.
    // while this app is backgrounded), and on every [reduceMotionObserver]
    // fire. NOT driven by `onConfigurationChanged`: animation scale is not a
    // `Configuration` field and that callback never fires for it.
    private external fun nativeSetReduceMotion(handle: Long, reduce: Boolean)

    // Text scale: the user's font-size preference as the effective scale at
    // body size — see [textScale]. Called once right after `nativeInit`
    // returns a handle, again from [onResume], and from
    // [onConfigurationChanged] (the activity declares `fontScale` in
    // `android:configChanges`, so a change lands there instead of recreating it).
    private external fun nativeSetTextScale(handle: Long, scale: Float)

    // Deep links. `url` is the raw `Intent.data` Uri's `toString()`,
    // forwarded to `frust_reactive::push_deep_link` on the Rust side.
    private external fun nativeOnDeepLink(handle: Long, url: String)

    // Accessibility. Attaches the accesskit Android adapter
    // to this view. `view` is the accessibility host — always `this`
    // (`FrustSurfaceView` IS a `View`); the adapter installs a
    // `View.AccessibilityDelegate` + `OnHoverListener` on it (posted to the UI
    // thread) and depends on the bundled `dev.accesskit.android.Delegate` class.
    // Best-effort: the Rust side isolates any init failure so a11y never blocks
    // startup. Called once, right after `nativeInit` returns a live handle.
    private external fun nativeInitAccessibility(handle: Long, view: View)

    // Accessibility custom actions and node descriptions, neither of which the
    // pinned accesskit adapter publishes. The vendored `Delegate` calls them
    // through [Delegate.CustomActionHost] (implemented below) on the UI thread:
    // arm a probe, read back the probed node as
    // `[description, androidId, label, ..]`, and invoke an action by its id.
    private external fun nativeA11yArmCustomActions(handle: Long): Boolean
    private external fun nativeA11yTakeCustomActions(handle: Long): Array<String>?
    private external fun nativeA11yPerformCustomAction(handle: Long, androidActionId: Int): Boolean

    override fun armCustomActions(): Boolean =
        handle != 0L && nativeA11yArmCustomActions(handle)

    override fun takeCustomActions(): Array<String>? =
        if (handle != 0L) nativeA11yTakeCustomActions(handle) else null

    override fun performCustomAction(actionId: Int): Boolean =
        handle != 0L && nativeA11yPerformCustomAction(handle, actionId)

    // Hosted surface accessibility: an accesskit adapter of its own on each
    // [FrustHostedSurfaceView], serving that surface's subtree (which this
    // view's adapter then leaves out), plus the custom-action natives keyed by
    // the hosted id. All hand-written in `jni_glue.rs`.
    private external fun nativeHostedInitAccessibility(handle: Long, surfaceId: Long, view: View)
    private external fun nativeHostedDropAccessibility(handle: Long, surfaceId: Long)
    private external fun nativeHostedA11yArmCustomActions(handle: Long, surfaceId: Long): Boolean
    private external fun nativeHostedA11yTakeCustomActions(handle: Long, surfaceId: Long): Array<String>?
    private external fun nativeHostedA11yPerformCustomAction(
        handle: Long,
        surfaceId: Long,
        androidActionId: Int,
    ): Boolean

    /** [FrustViewHost] built hosted surface [surfaceId]'s [view]: give it its own accessibility. */
    internal fun hostedAccessibilityAttached(surfaceId: Long, view: View) {
        if (handle != 0L) nativeHostedInitAccessibility(handle, surfaceId, view)
    }

    /** [FrustViewHost] disposed hosted surface [surfaceId]'s view: drop its accessibility. */
    internal fun hostedAccessibilityDetached(surfaceId: Long) {
        if (handle != 0L) nativeHostedDropAccessibility(handle, surfaceId)
    }

    // [Delegate.CustomActionHost] for a hosted surface's view, by its id.
    internal fun hostedArmCustomActions(surfaceId: Long): Boolean =
        handle != 0L && nativeHostedA11yArmCustomActions(handle, surfaceId)

    internal fun hostedTakeCustomActions(surfaceId: Long): Array<String>? =
        if (handle != 0L) nativeHostedA11yTakeCustomActions(handle, surfaceId) else null

    internal fun hostedPerformCustomAction(surfaceId: Long, actionId: Int): Boolean =
        handle != 0L && nativeHostedA11yPerformCustomAction(handle, surfaceId, actionId)

    // Insets. The eight floats are physical px: `viewPadding` (system-bar/cutout
    // occlusion, vp*) then `viewInsets` (the IME area, vi*), each l/t/r/b —
    // see [dispatchInsets].
    private external fun nativeOnInsetsChanged(
        handle: Long,
        vpLeft: Float,
        vpTop: Float,
        vpRight: Float,
        vpBottom: Float,
        viLeft: Float,
        viTop: Float,
        viRight: Float,
        viBottom: Float,
    )

    // Folds and cutouts: ten floats per feature, physical px in this view's
    // coordinates — see [FrustDisplayFeatures.pack].
    private external fun nativeOnDisplayFeatures(handle: Long, pack: FloatArray)

    // Android back. Returns whether the framework consumed the press (it
    // will pop on the next rebuild) — see [dispatchBackPress].
    private external fun nativeOnBackPress(handle: Long): Boolean

    // System UI / SystemChrome: returns the process-wide `frust::set_system_ui_mode`
    // override slot's packed `(generation, mode)` state
    // (`frust_shell_common::system_ui::encoded_state()`'s doc comment has the
    // exact bit layout) for [pollSystemUiState] to decode.
    private external fun nativeSystemUiState(handle: Long): Long

    /**
     * The identity of the framework's live focus session, used to bind an
     * async URI-backed clipboard resolution to the session that asked for it
     * ([readClipboardTextAsync]). A cheap `jlong` read, the same shape
     * [nativeSystemUiState] above uses.
     *
     * It advances once per honoured focus claim (a widget's request or a Tab
     * traversal grant) and once per session release, and on nothing else — a
     * Tab step that lands from a live session moves it by two (by one from none), one that lands nowhere leaves it
     * unchanged, and it stands still while the user edits, moves the caret, or
     * has the field moved under them inside one session.
     *
     * `0` means no live native handle, and nothing else: no live session ever
     * reports `0`, because the counter behind it starts at `1` and steps past
     * `0` if it ever wraps. It is unrelated to [clipboardResolutionEpoch],
     * which is this view's own teardown counter.
     */
    private external fun nativeFocusEpoch(handle: Long): Long

    /**
     * The focus holder's generation, which [pollImeAfterDispatch] restarts
     * input on. It moves when a different widget takes focus or the session
     * ends, and stands still when the focused field claims focus again (a
     * caret, double or long press inside it), which [nativeFocusEpoch] counts.
     * The clipboard resolver keeps binding to [nativeFocusEpoch].
     *
     * `0` means no live native handle: no live root ever reports `0`.
     */
    private external fun nativeFocusHolderEpoch(handle: Long): Long

    // Plugin platform initialization: deliver the
    // application Context to the native side so `frust-plugin`'s handles
    // can be initialized. Called from [surfaceCreated] with the application
    // context (never the Activity), strictly before `nativeInit`; a no-op when
    // [FrustNativeLibrary.ensureLoaded] installed them first.
    private external fun nativeInitPlatform(context: Context)

    // Platform views: latch a translucent (Mode B)
    // GPU surface BEFORE `nativeInit` creates it — a process-wide, pre-init-only
    // one-way opt-in (a call after a surface already exists is a no-op on the
    // Rust side). Takes no handle by design. Called from [surfaceCreated] only
    // when [FRUST_TRANSLUCENT_SURFACE] is true.
    private external fun nativeSetSurfaceMode(translucent: Boolean)

    // Platform views: the native-sibling-compositor command backlog (the
    // Rust-side differ) as JSON for [FrustViewHost] to apply, or null on the
    // no-change fast path (or a dead handle) — Kotlin treats null
    // as "nothing to do", keeping a steady frame allocation-free (no JSON parse).
    // `ackGeneration` round-trips [FrustViewHost.ackedGeneration] so the differ
    // can compact acknowledged commands. Rects in the JSON are physical px.
    private external fun nativePlatformViewCommands(handle: Long, ackGeneration: Long): String?

    // Platform-view scroll sync: push this tick's Choreographer
    // frame-timeline delta (`expectedPresentationTimeNanos - frameTimeNanos`) to
    // the native scroll-sync tail, which derives from it how many display frames
    // a geometry batch must be held so a hosted native view lands WITH the frust
    // content it is pinned to. `0` means "no sample" and leaves the native side
    // gate-only (its shipped behaviour). This is the one signal Rust cannot read
    // for itself — `Choreographer.postVsyncCallback` is JVM-only, API 33+.
    private external fun nativeSetFrameTimeline(handle: Long, expectedPresentDeltaNanos: Long)

    /**
     * Whether this build carries the `perf-trace` instrumentation (and the
     * runtime `FRUST_TRACE` switch is on). Read once, on the first native
     * frame, to arm the per-frame crossing timer in [doFrame]; `false` leaves
     * every timer branch a single `Boolean` test.
     */
    private external fun nativePerfTrace(): Boolean

    /**
     * One crossing per frame returning a packed word of which per-frame polls
     * have something to report: bit 0 IME surface changed, bit 1 clipboard
     * write pending, bit 2 paste request pending, bit 3 system-UI generation
     * advanced, bit 4 app brightness flipped (the `FRAME_SYNC_*` constants).
     * [doFrame] makes the [nativeImeState] / [nativeTakeClipboardWrite] /
     * [nativeTakePasteRequest] / [nativeSystemUiState] / [nativeAppIsDark]
     * calls only for the bits set; those natives are unchanged.
     */
    private external fun nativeFrameSync(handle: Long): Long

    // Overlay surfaces (`FRUST_OVERLAYS`): how [FrustViewHost] builds the
    // overlay `SurfaceView`s the native differ announces — 0 none (overlays
    // off, the default), 1 `setZOrderOnTop`, 2 `setZOrderMediaOverlay` (the
    // A/B arm). Process state, no handle.
    private external fun nativeOverlayMode(): Int

    // One overlay `SurfaceView`'s surface lifecycle, keyed by the differ's
    // overlay id: its window (physical px) on create/change, and its teardown
    // — the Rust side drops the overlay's GPU surface before releasing the
    // window, before returning. No handle: the overlay table is process-wide.
    private external fun nativeOverlaySurfaceChanged(
        overlayId: Long,
        surface: Surface,
        width: Int,
        height: Int,
    )
    private external fun nativeOverlaySurfaceDestroyed(overlayId: Long)

    // Hosted surfaces (always on, whatever `FRUST_OVERLAYS` says): one
    // [FrustHostedSurfaceView]'s surface lifecycle, keyed by the hosted id the
    // `hostedSurface` op carried. Its window and size (physical px) with the
    // density the Rust side divides by on create/change; its withdrawal on
    // destroy. No handle: the hosted table is process-wide. All three are
    // hand-written in `jni_glue.rs`.
    private external fun nativeHostedSurfaceChanged(
        surfaceId: Long,
        surface: Surface,
        width: Int,
        height: Int,
        density: Float,
    )
    private external fun nativeHostedSurfaceDestroyed(surfaceId: Long)

    // One touch contact on a hosted view: `action` is [nativeOnTouch]'s 0..3
    // ABI, `x`/`y` physical px local to the hosted view (the Rust side divides
    // by the density and never translates them). Returns the scroll the pass
    // consumed, physical px: `x` in the high 32 bits as `Float` bits, `y` in
    // the low 32.
    private external fun nativeHostedTouch(
        handle: Long,
        surfaceId: Long,
        action: Int,
        pointerId: Int,
        x: Float,
        y: Float,
    ): Long

    // The registered-shortcut set the shell publishes after each paint: its
    // generation (moves only when the set changed) and the line-format
    // snapshot (`frust_shell_common::shortcut_publish`). Read on demand by
    // [registeredShortcuts]; the system helper asks, nothing is pushed.
    private external fun nativeShortcutGeneration(handle: Long): Long
    private external fun nativeShortcutSnapshot(handle: Long): String?

    /** `0` means "no native side yet" — every native call is guarded on this. */
    private var handle: Long = 0

    /**
     * One registered shortcut as published by the shell. [key] is the typed
     * character when [isNamed] is false, else a named-key token (`Enter`,
     * `ArrowLeft`, `F5`, ...); [metaState] is `KeyEvent.META_*_ON` bits.
     * [group] is empty when the hint has none.
     */
    internal class RegisteredShortcut(
        val key: String,
        val isNamed: Boolean,
        val metaState: Int,
        val label: String,
        val group: String,
    )

    /**
     * The generation [shortcutCache] was parsed at; `-1` when nothing is
     * cached (no read yet, or the handle went away: [resetShortcutCache]).
     */
    private var shortcutCacheGeneration: Long = -1L

    /** The set [registeredShortcuts] last parsed, valid for [shortcutCacheGeneration]. */
    private var shortcutCache: List<RegisteredShortcut> = emptyList()

    /**
     * The shell's published shortcut set, parsed. Empty when [handle] is `0`
     * (no native side yet) or the snapshot is null/empty; a malformed line is
     * skipped, never thrown. The parsed list is cached by
     * `nativeShortcutGeneration`: the snapshot is re-read and re-parsed only
     * when the generation moved since the last read.
     */
    internal fun registeredShortcuts(): List<RegisteredShortcut> {
        if (handle == 0L) return emptyList()
        val generation = nativeShortcutGeneration(handle)
        if (generation == shortcutCacheGeneration) return shortcutCache
        val snapshot = nativeShortcutSnapshot(handle) ?: return emptyList()
        val parsed = parseShortcutSnapshot(snapshot)
        shortcutCache = parsed
        shortcutCacheGeneration = generation
        return parsed
    }

    /** Forget the parsed shortcut set; a new handle starts its own generations. */
    private fun resetShortcutCache() {
        shortcutCacheGeneration = -1L
        shortcutCache = emptyList()
    }

    private fun parseShortcutSnapshot(snapshot: String): List<RegisteredShortcut> {
        val out = ArrayList<RegisteredShortcut>()
        for (line in snapshot.split('\n')) {
            if (line.isEmpty()) continue
            val fields = line.split('\t')
            if (fields.size != 5) continue
            val kind = fields[0]
            if (kind != "c" && kind != "n") continue
            val key = unescapeShortcutField(fields[1])
            if (key.isEmpty()) continue
            val bits = fields[2].toIntOrNull() ?: continue
            var meta = 0
            if (bits and 1 != 0) meta = meta or KeyEvent.META_CTRL_ON
            if (bits and 2 != 0) meta = meta or KeyEvent.META_ALT_ON
            if (bits and 4 != 0) meta = meta or KeyEvent.META_SHIFT_ON
            if (bits and 8 != 0) meta = meta or KeyEvent.META_META_ON
            out.add(
                RegisteredShortcut(
                    key,
                    kind == "n",
                    meta,
                    unescapeShortcutField(fields[3]),
                    unescapeShortcutField(fields[4]),
                ),
            )
        }
        return out
    }

    /** Inverse of the snapshot's field escaping (`\\`, `\t`, `\n`, `\r`). */
    private fun unescapeShortcutField(field: String): String {
        if (field.indexOf('\\') < 0) return field
        val sb = StringBuilder(field.length)
        var i = 0
        while (i < field.length) {
            val c = field[i]
            if (c == '\\' && i + 1 < field.length) {
                when (field[i + 1]) {
                    '\\' -> sb.append('\\')
                    't' -> sb.append('\t')
                    'n' -> sb.append('\n')
                    'r' -> sb.append('\r')
                    else -> sb.append(c).append(field[i + 1])
                }
                i += 2
            } else {
                sb.append(c)
                i++
            }
        }
        return sb.toString()
    }

    /**
     * The overlay arrangement (see [nativeOverlayMode]): `0` unless
     * `FRUST_OVERLAYS` is set. Safe to call any time after
     * [loadNativeLibrary] — it reads process state, not the handle.
     */
    internal fun overlayMode(): Int = nativeOverlayMode()

    /**
     * Overlay [overlayId]'s `SurfaceView` delivered [surface] at
     * [width]x[height] physical px — called by [FrustViewHost]'s per-overlay
     * `SurfaceHolder.Callback`.
     */
    internal fun overlaySurfaceChanged(overlayId: Long, surface: Surface, width: Int, height: Int) {
        nativeOverlaySurfaceChanged(overlayId, surface, width, height)
    }

    /**
     * Overlay [overlayId]'s surface is going away (or the overlay is being
     * disposed). Does not wait for the render thread: an idle overlay's GPU
     * surface and window are released when this returns; one that is out for a
     * frame is released after that frame (its present may fail once, logged at
     * debug). Idempotent.
     */
    internal fun overlaySurfaceDestroyed(overlayId: Long) {
        nativeOverlaySurfaceDestroyed(overlayId)
    }

    /**
     * Hosted surface [surfaceId]'s view delivered [surface] at
     * [width]x[height] physical px — called by [FrustHostedSurfaceView]'s
     * own `surfaceCreated`/`surfaceChanged`, which is what sizes the hosted
     * subtree (never this view's or the main window's size). Passes this
     * view's density, the value the main surface lays out by.
     */
    internal fun hostedSurfaceChanged(surfaceId: Long, surface: Surface, width: Int, height: Int) {
        nativeHostedSurfaceChanged(surfaceId, surface, width, height, scaleFactor)
        sentHostedSurfaces[surfaceId] = SentHostedSurface(surface, width, height, scaleFactor)
    }

    /**
     * Hosted surface [surfaceId]'s window is going away (or its view is being
     * disposed): the hosted subtree stops drawing until a window is back.
     * Does not wait for the render thread. Idempotent.
     */
    internal fun hostedSurfaceDestroyed(surfaceId: Long) {
        sentHostedSurfaces.remove(surfaceId)
        nativeHostedSurfaceDestroyed(surfaceId)
    }

    /**
     * One touch contact on hosted surface [surfaceId]'s view (see
     * [nativeHostedTouch]); dropped while there is no native side. Then the
     * IME poll, as after a main-surface contact: the contact may have focused
     * or blurred a field in the hosted subtree, which makes that surface's view
     * the editor ([pollImeAfterDispatch]). [tap] marks the final up of a tap,
     * which re-shows a keyboard Back dismissed, as [onTouchEvent]'s does.
     * Returns [nativeHostedTouch]'s packed consumed scroll, `0` with no native side.
     */
    internal fun hostedTouch(
        surfaceId: Long,
        action: Int,
        pointerId: Int,
        x: Float,
        y: Float,
        tap: Boolean = false,
    ): Long {
        if (handle == 0L) return 0L
        val consumed = nativeHostedTouch(handle, surfaceId, action, pointerId, x, y)
        pollImeAfterDispatch(touchUp = tap)
        return consumed
    }

    /** Whether the Choreographer frame loop should keep re-posting itself. */
    private var running = false

    /**
     * Between `onStart` and `onStop`. Tracked even while [handle] is 0, because
     * a cold start runs `onStart` before [surfaceCreated] creates the handle;
     * [surfaceCreated] replays it through [nativeSyncLifecycle].
     */
    private var activityStarted = false

    /**
     * A deep link delivered (by `MainActivity`) before [nativeInit] has
     * returned a non-zero handle. Cold-start links routinely arrive this
     * early — `MainActivity.onCreate` calls [onDeepLink] right after
     * constructing this view, well before `surfaceCreated` (and therefore
     * `nativeInit`) ever runs. Held here and flushed the moment `handle`
     * becomes non-zero (queue-until-handle-ready).
     */
    private var pendingDeepLink: String? = null

    /**
     * The last IME surface Rust published (from `nativeImeState`). Seeds a freshly
     * created [FrustInputConnection]'s mirror and `EditorInfo.initialSel*`, and
     * lets [pollImeAfterDispatch] detect active-state edges.
     */
    private var lastKnownState: ImeWireState? = null

    /**
     * Whether the soft keyboard is currently requested (edge-detects show/hide).
     * Also answers [onCheckIsTextEditor]: the view is an editor only while this is set.
     */
    private var imeActive = false

    /**
     * The one view the IME edits through: this view, or, while the focused
     * field is inside a hosted surface, that surface's [FrustHostedSurfaceView],
     * which sits in another window (a sheet's dialog) and so is the only view
     * the platform serves there. `null` while that hosted view is placed in no
     * window. Every editor call ([onCheckIsTextEditor], [createInputConnection],
     * the `InputMethodManager` calls in [pollImeAfterDispatch]) goes to this
     * view, so exactly one view answers as an editor at a time. Back to this
     * view whenever no field is active.
     */
    private var imeEditor: View? = this

    /**
     * The last [nativeFocusHolderEpoch] seen by [pollImeAfterDispatch]; null
     * before the first poll and after the surface or handle is torn down. It
     * moves on a field-to-field focus move (which the polled [ImeWireState]
     * alone cannot show when both fields hold the same text, selection, content
     * type and keyboard type) and on a session end, never on a tap inside the
     * focused field.
     */
    private var lastImeFocusHolderEpoch: Long? = null

    /**
     * The live [FrustInputConnection] Gboard is bound to (set in
     * [onCreateInputConnection]). Held so a framework-side edit (a submit
     * clearing the field) can reseed its mirror [Editable] directly, instead of
     * only reacting to IME-originated calls.
     */
    private var activeConnection: FrustInputConnection? = null

    /**
     * Key codes whose down the framework reported [KEY_VERDICT_HANDLED]: the
     * matching up is consumed too, so the platform never sees half a press.
     */
    private val consumedDownKeys = HashSet<Int>()

    /**
     * Key codes whose last down was offered to the framework (any verdict) and
     * whose up has not been offered yet. A cancelled up of one of these is
     * still offered ([offerable]), so the framework releases the key.
     */
    private val offeredDownKeys = HashSet<Int>()

    // The event [onKeyPreIme] last offered and the framework's answer, so the
    // post-IME stage ([onKeyDown]/[onKeyUp]) never offers the same event a
    // second time and still knows whether the tree received it.
    private var preImeEventTime = -1L
    private var preImeKeyCode = -1
    private var preImeAction = -1
    private var preImeRepeatCount = -1
    private var preImeVerdict = KEY_VERDICT_NOT_DELIVERED

    /** The meta state last pushed through [nativeOnKey]. */
    private var lastSentMetaState = 0

    /**
     * The last `WindowInsetsCompat` this view received. Re-applied to
     * [dispatchInsets] whenever a new native handle is created
     * ([surfaceCreated]) so a recreated handle sees the current insets
     * immediately instead of waiting on the next system dispatch (which may
     * not come at all if nothing about the insets actually changed).
     */
    private var lastInsets: WindowInsetsCompat? = null

    /** The last folds and cutouts, in window coordinates (see [pushDisplayFeatures]). */
    private var lastFolds: List<FoldRect> = emptyList()
    private var lastCutouts: List<Rect> = emptyList()

    /** The pack the current handle last received; `null` when none was sent. */
    private var sentDisplayFeatures: FloatArray? = null

    /** Whether the holder's surface is held: [surfaceCreated] up to [surfaceDestroyed]. */
    private var surfaceHeld = false

    /** The density last sent with the main surface; `0` before [nativeInit]. */
    private var sentDensity = 0f

    /** One hosted surface as last sent to the native side. */
    private class SentHostedSurface(
        val surface: Surface,
        val width: Int,
        val height: Int,
        val density: Float,
    )

    /** Live hosted surfaces by id, so a density change can send them again. */
    private val sentHostedSurfaces = HashMap<Long, SentHostedSurface>()

    /**
     * The last system-UI slot generation observed by [pollSystemUiState]
     * (the `frust::set_system_ui_mode` override). Starts at `0`,
     * matching the slot's initial (never-requested) generation, so an app
     * that never calls the API never fires [onSystemUiModeChanged].
     */
    private var lastSystemUiGeneration: Long = 0

    /**
     * The last brightness [updateSystemBarsAppearance] was actually applied
     * with, so [pollAppBrightness] only touches
     * `WindowInsetsControllerCompat` on a real change instead of re-setting
     * the same two booleans every Choreographer tick. `null` until the first
     * call ([surfaceCreated]), matching "nothing applied yet" distinctly from
     * either boolean value.
     */
    private var lastAppliedDark: Boolean? = null

    /**
     * The last status-bar icon colour applied, the status bar's counterpart of
     * [lastAppliedDark]: `true` for light icons, `null` until the first call.
     */
    private var lastAppliedStatusIconsLight: Boolean? = null

    /**
     * Set by `MainActivity` (which owns the `Window` a
     * `WindowInsetsControllerCompat` needs) to receive a decoded
     * [SystemUiMode] whenever [pollSystemUiState] observes a fresh
     * `frust::set_system_ui_mode` call. `null` until the Activity
     * wires it up in `onCreate`; a mode observed before that is dropped —
     * mirrors this file's other startup-race cases (e.g. [pendingDeepLink]),
     * though in practice `onCreate` wires this listener up well before the
     * first Choreographer frame can observe a real generation change.
     */
    var onSystemUiModeChanged: ((SystemUiMode) -> Unit)? = null

    /**
     * The native-view host `MainActivity` wires up in `onCreate` (it owns the
     * [FrameLayout][android.widget.FrameLayout] root the host adds sibling
     * views to). `doFrame` polls `nativePlatformViewCommands` and hands each
     * non-null batch here (platform-views feature). The generated `MainActivity`
     * always wires this up; the nullability is a guard for a custom shell that
     * doesn't (and for the pre-`onCreate` window). Even an app that never hosts
     * a platform view keeps this set — the per-frame poll then just takes the
     * Rust side's null-on-no-change fast path (one cheap JNI call, no parse).
     */
    var platformViewHost: FrustViewHost? = null

    /**
     * Mode B input forwarding: the interactive
     * sibling view that owns the in-flight gesture, decided at touch-DOWN
     * (null = frust owns it). Cleared on UP/CANCEL.
     */
    private var platformViewForwardTarget: View? = null

    /**
     * The platform mouse buttons ([MOUSE_BUTTON_MASK]) whose press went out
     * through [nativeOnMouseButton] and whose release has not yet: the ledger
     * [syncMouseButtons] diffs every button-bearing event against, so each
     * press and release is forwarded exactly once whichever event carries it.
     */
    private var mouseButtonsSent = 0

    /** A mouse-tool contact (`ACTION_DOWN` until `ACTION_UP`/`ACTION_CANCEL`) is in flight. */
    private var mouseContactDown = false

    /**
     * The in-flight mouse contact has reported a button state at least once,
     * so a later button-less event inside it is a real release rather than an
     * injected contact (`adb shell input mouse tap`) that never carries one.
     */
    private var mouseContactHadButtons = false

    /**
     * The latest `expectedPresentationTimeNanos - frameTimeNanos` read off the
     * Choreographer frame timeline (API 33+) — how far ahead of *now* a window
     * frame committed on this tick is expected to reach the screen, which is
     * exactly the landing time a hosted native view's geometry has to match.
     * Pushed into Rust by [sampleFrameTimeline]; `0` until the first sample (and
     * again whenever sampling stops).
     *
     * Written by [frameTimelineCallback] and read by [sampleFrameTimeline], both
     * on the main thread (a `Choreographer` callback is dispatched on the thread
     * that posted it — the same thread [doFrame] runs on), so no synchronization
     * is needed.
     */
    private var expectedPresentDeltaNanos = 0L

    /**
     * One-shot frame-timeline sampler, re-posted by [sampleFrameTimeline] on
     * every frame that hosts a native sibling. `null` below API 33 — where the
     * `Choreographer.VsyncCallback` API does not exist and the scroll-sync tail
     * stays gate-only, which is already strictly better than the ungated
     * behaviour on every measured device.
     */
    private val frameTimelineCallback: Choreographer.VsyncCallback? =
        if (Build.VERSION.SDK_INT >= 33) {
            Choreographer.VsyncCallback { data ->
                expectedPresentDeltaNanos =
                    data.preferredFrameTimeline.expectedPresentationTimeNanos - data.frameTimeNanos
            }
        } else {
            null
        }

    private val imm: InputMethodManager
        get() = context.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager

    /**
     * The system clipboard, resolved per access like [imm] rather than cached:
     * both are system services whose instance is not this view's to own across
     * a configuration change, and both are only touched on user-driven paths
     * (never per frame — [syncClipboard]'s per-frame poll is a JNI call, and it
     * only reaches this property when the framework actually asked for a copy
     * or a paste).
     */
    private val clipboard: ClipboardManager
        get() = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager

    /**
     * Main-thread handle used to hop a URI-backed clipboard resolution's
     * answer back onto the UI thread — see [readClipboardTextAsync]. A
     * dedicated field (rather than an inline `Handler(Looper.getMainLooper())`
     * per call, the way [reduceMotionObserver] constructs its own) since this
     * one is posted to repeatedly over the view's lifetime.
     */
    private val mainHandler = Handler(Looper.getMainLooper())

    /**
     * The single background thread a URI-backed clipboard item's
     * [ClipData.Item.coerceToText] round-trip runs on — never one thread per
     * paste. Lazily created by [clipboardWorker] on first use and torn down by
     * [shutdownClipboardExecutor] at every point a live handle stops being
     * trustworthy ([surfaceDestroyed], [onPause], [onDestroy]), so no thread
     * outlives this view. `null` until the first URI-backed paste is asked
     * for; most apps that never copy a URI-backed clip never create it.
     */
    private var clipboardExecutor: ExecutorService? = null

    /**
     * Bumped by [shutdownClipboardExecutor] every time it runs. A resolution
     * captures the epoch it started under ([readClipboardTextAsync]); if the
     * epoch has moved by the time the answer reaches [mainHandler], the view
     * tore down while the read was in flight and the answer is dropped
     * instead of dispatched, even though [shutdownClipboardExecutor]'s
     * `shutdownNow()` cannot guarantee the underlying `ContentProvider` call
     * actually honours the interrupt.
     */
    private var clipboardResolutionEpoch = 0L

    /**
     * Who a URI-backed clipboard resolution is being run for: the framework
     * focus session that asked for it ([nativeFocusEpoch]) and the
     * `SystemClock.uptimeMillis` point past which that session no longer wants
     * the answer. One record rather than two fields, so re-pointing a
     * resolution at a later ask cannot move the session and leave the deadline
     * behind it.
     */
    private data class PendingPaste(val session: Long, val deadlineUptimeMillis: Long)

    /**
     * The one URI-backed resolution [readClipboardTextAsync] has outstanding,
     * or `null` when the resolver is free.
     *
     * Non-null is also the gate that keeps a second paste from being submitted
     * while the first is still resolving. [clipboardWorker] runs ONE thread, so
     * a second submit would wait in that executor's queue behind a
     * `coerceToText` parked in the clip owner's process — a wait nothing on
     * this side can interrupt — and would therefore be past its own deadline
     * before it ever started. A request raised while this is non-null replaces
     * it instead of submitting, so the single outstanding read answers
     * whoever asked last (`crates/frust-shell-desktop/src/app_handler.rs`'s
     * `read_in_flight`/`paste_session` pair is the same shape on that tier).
     *
     * Written and read on the UI thread, alongside [clipboardExecutor] and
     * [clipboardResolutionEpoch] and by the same methods: every caller of
     * [readClipboardText] runs there (see its doc), the answer clears it from
     * a [mainHandler] post, and [shutdownClipboardExecutor] runs from
     * [surfaceDestroyed]/[onPause]/[onDestroy].
     */
    private var pendingPaste: PendingPaste? = null

    private val scaleFactor: Float
        get() = resources.displayMetrics.density

    /** Whether the platform currently reports a dark appearance preference. */
    private val isDarkMode: Boolean
        get() = (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
            Configuration.UI_MODE_NIGHT_YES

    /**
     * Whether the platform currently reports a reduce-motion preference.
     *
     * Android has no single "reduce motion" switch: the user-facing controls
     * (Settings > Accessibility > *Remove animations*, and Developer options >
     * *Animator duration scale: off*) both land on
     * `Settings.Global.ANIMATOR_DURATION_SCALE`, and a scale of exactly `0`
     * means "no animations" — the same signal the platform's own
     * `ValueAnimator.areAnimatorsEnabled()` consults. Read with a default of
     * `1f` (the untouched-setting value), so a device that has never written
     * the row reports "animate normally" rather than "reduced".
     *
     * Deliberately NOT sourced from `Configuration`/`onConfigurationChanged`:
     * animation scale is not a configuration field, so that callback never
     * fires for it — hence [reduceMotionObserver].
     */
    private val reduceMotionEnabled: Boolean
        get() = Settings.Global.getFloat(
            context.contentResolver,
            Settings.Global.ANIMATOR_DURATION_SCALE,
            1f,
        ) == 0f

    /**
     * Change notification for [reduceMotionEnabled]. Registered on
     * [onResume] and unregistered on [onPause], so a backgrounded app holds no
     * resolver registration; the [onResume] re-read below covers the far more
     * common path — the user leaves the app to flip the setting and comes back
     * — while this observer covers a toggle made with the app still visible
     * (split screen, a quick-settings tile).
     *
     * Constructed against the main `Looper` so `onChange` is dispatched on the
     * same thread every other native call here runs on; the native side is not
     * thread-safe.
     */
    private val reduceMotionObserver = object : ContentObserver(Handler(Looper.getMainLooper())) {
        override fun onChange(selfChange: Boolean) {
            pushReduceMotion()
        }
    }

    /** Whether [reduceMotionObserver] is currently registered (idempotence guard). */
    private var reduceMotionObserverRegistered = false

    /**
     * Push the current [reduceMotionEnabled] value to the native side. A
     * missing handle is a no-op — [surfaceCreated] pushes once the handle
     * exists, mirroring `nativeSetAppearance`'s seeding.
     */
    private fun pushReduceMotion() {
        if (handle == 0L) return
        nativeSetReduceMotion(handle, reduceMotionEnabled)
    }

    /**
     * The effective font scale at body size: 16sp resolved through the display
     * metrics, divided by 16dp. Unlike `Configuration.fontScale` this includes
     * the nonlinear scaling curve applied on newer Android versions.
     */
    private val textScale: Float
        get() {
            val metrics = resources.displayMetrics
            return TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, 16f, metrics) /
                (16f * metrics.density)
        }

    /** Push the current [textScale] to the native side. A missing handle is a no-op. */
    private fun pushTextScale() {
        if (handle == 0L) return
        nativeSetTextScale(handle, textScale)
    }

    private fun registerReduceMotionObserver() {
        if (reduceMotionObserverRegistered) return
        context.contentResolver.registerContentObserver(
            Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE),
            false,
            reduceMotionObserver,
        )
        reduceMotionObserverRegistered = true
    }

    private fun unregisterReduceMotionObserver() {
        if (!reduceMotionObserverRegistered) return
        context.contentResolver.unregisterContentObserver(reduceMotionObserver)
        reduceMotionObserverRegistered = false
    }

    init {
        disableAutoHandwriting(this)
        holder.addCallback(this)
        // Required for a custom editor view to receive IME focus + text input.
        isFocusable = true
        isFocusableInTouchMode = true
        if (translucentSurface) {
            // Mode B (platform-views): an alpha render surface z-ordered on top
            // of the window, so native sibling views hosted in the FrameLayout
            // root BELOW this view show through the regions Frust paints
            // transparent. Paired with `nativeSetSurfaceMode(true)` before
            // `nativeInit` in [surfaceCreated].
            holder.setFormat(PixelFormat.TRANSLUCENT)
            setZOrderOnTop(true)
        }
        // Insets. Fires on attach and on every later system-bar/cutout/IME change.
        // This view is the FrameLayout root's render-surface child; any native
        // sibling views (platform-views feature) are positioned by Frust in
        // absolute paint coordinates and do not consume insets, so the original
        // `windowInsets` is returned unconsumed — every child still sees them.
        ViewCompat.setOnApplyWindowInsetsListener(this) { _, windowInsets ->
            lastInsets = windowInsets
            dispatchInsets(windowInsets)
            windowInsets
        }
    }

    /**
     * Compute and forward the platform window insets to `nativeOnInsetsChanged`
     * (physical px): `viewPadding` is the system-bar +
     * display-cutout occlusion, max-merged per edge (mirrors Flutter's
     * `FlutterView.onApplyWindowInsets`, `FlutterView.java:751-793`);
     * `viewInsets` is the IME area. A missing handle is a no-op — the insets
     * are still cached in [lastInsets] and re-dispatched once one exists (see
     * [surfaceCreated]).
     *
     * Pre-API-30 devices have no native `Type.ime()` insets; `WindowInsetsCompat`
     * falls back to its own best-effort IME detection there — an accepted
     * degradation, not a bug.
     */
    private fun dispatchInsets(windowInsets: WindowInsetsCompat) {
        if (handle == 0L) return
        val systemBars = windowInsets.getInsets(WindowInsetsCompat.Type.systemBars())
        val cutout = windowInsets.getInsets(WindowInsetsCompat.Type.displayCutout())
        val viewPadding = Insets.max(systemBars, cutout)
        val viewInsets = windowInsets.getInsets(WindowInsetsCompat.Type.ime())
        nativeOnInsetsChanged(
            handle,
            viewPadding.left.toFloat(),
            viewPadding.top.toFloat(),
            viewPadding.right.toFloat(),
            viewPadding.bottom.toFloat(),
            viewInsets.left.toFloat(),
            viewInsets.top.toFloat(),
            viewInsets.right.toFloat(),
            viewInsets.bottom.toFloat(),
        )
        lastCutouts = windowInsets.displayCutout?.boundingRects ?: emptyList()
        pushDisplayFeatures()
    }

    /** New folds from [FrustActivity]'s window-layout listener. Main thread only. */
    internal fun onFoldsChanged(folds: List<FoldRect>) {
        lastFolds = folds
        pushDisplayFeatures()
    }

    /**
     * Send the last folds and cutouts when they differ from what the handle
     * has. Both arrive in window coordinates, even when the parent is padded
     * (native app chrome), so they are moved into this view's here.
     */
    private fun pushDisplayFeatures() {
        if (handle == 0L) return
        val origin = IntArray(2)
        getLocationInWindow(origin)
        fun local(rect: Rect) = Rect(rect).apply { offset(-origin[0], -origin[1]) }
        val pack = FrustDisplayFeatures.pack(
            lastFolds.map { it.copy(bounds = local(it.bounds)) },
            lastCutouts.map(::local),
        )
        if (pack.contentEquals(sentDisplayFeatures)) return
        sentDisplayFeatures = pack
        nativeOnDisplayFeatures(handle, pack)
    }

    /** A moved view changes the features' local rects with no new insets or folds. */
    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        super.onLayout(changed, left, top, right, bottom)
        if (changed) pushDisplayFeatures()
    }

    /**
     * Record [density] as sent with the main surface. When it changed, the
     * native logical insets are still at the old scale: send the cached ones
     * again before the next frame, and ask the system for fresh ones.
     */
    private fun noteDensitySent(density: Float) {
        if (density == sentDensity) return
        sentDensity = density
        lastInsets?.let { dispatchInsets(it) }
        ViewCompat.requestApplyInsets(this)
    }

    /** Send again every hosted surface last sent at another density. */
    private fun resendHostedSurfaces() {
        val density = scaleFactor
        for ((surfaceId, sent) in sentHostedSurfaces.toList()) {
            if (sent.density != density && sent.surface.isValid) {
                hostedSurfaceChanged(surfaceId, sent.surface, sent.width, sent.height)
            }
        }
    }

    /**
     * Android back, called by `MainActivity`'s `onBackPressedDispatcher`
     * callback. Wraps `nativeOnBackPress`: `true` means the framework consumed the press
     * (it will pop on the next rebuild); `false` means `MainActivity` should
     * fall through to its default (finish) behavior. A missing handle
     * (native side not up yet) never claims the press.
     */
    fun dispatchBackPress(): Boolean {
        if (handle == 0L) return false
        return nativeOnBackPress(handle)
    }

    /**
     * Status/nav-bar icon contrast: light icons on a dark theme and vice
     * versa (the status bar alone can be overridden by the app's
     * `frust::set_status_bar_style`, read as [statusIconsLight]), the one `WindowInsetsControllerCompat` use that's real in Flutter's embedder
     * (`setSystemUIOverlayStyle` is not deprecated, but Frust uses the
     * AndroidX compat surface instead). `WindowCompat.getInsetsController`
     * (not the deprecated `ViewCompat.getWindowInsetsController(View)`)
     * needs the hosting `Activity`'s `Window` — always available here since
     * `MainActivity` is this view's sole constructor caller (see
     * `dev.frust.FrustSurfaceView`'s class doc).
     *
     * `dark` must be the APP's resolved brightness ([nativeAppIsDark]), not
     * the device's raw [isDarkMode] — the two legitimately disagree once an
     * app-forced `frust::set_app_theme` override is active (FINDINGS #43: the
     * device-sourced call this used to receive produced invisible
     * light-on-light or dark-on-dark icons whenever they did). Called from
     * [surfaceCreated], [onConfigurationChanged], and every frame via
     * [pollAppBrightness] (change-gated by [lastAppliedDark] there).
     *
     * The [surfaceCreated] call must stay ungated (no early-return, no
     * "only if changed" guard): `FrustActivity.enableEdgeToEdge` seeds a
     * device-derived icon appearance first, at activity-create, and this is
     * what makes the app's own resolved brightness win over that guess.
     */
    private fun updateSystemBarsAppearance(
        dark: Boolean,
        statusIconsLight: Boolean = nativeStatusBarIconsAreLight(handle),
    ) {
        lastAppliedDark = dark
        lastAppliedStatusIconsLight = statusIconsLight
        val window = (context as? Activity)?.window ?: return
        WindowCompat.getInsetsController(window, this).apply {
            isAppearanceLightStatusBars = !statusIconsLight
            isAppearanceLightNavigationBars = !dark
        }
    }

    /**
     * Per-frame poll of the app's resolved brightness ([nativeAppIsDark]) and
     * status-bar icon colour ([nativeStatusBarIconsAreLight]), applying
     * [updateSystemBarsAppearance] only on an actual change of either (mirrors
     * [pollSystemUiState]'s generation-gated shape, minus the generation — a
     * cheap direct `Boolean` compare is enough here since the value itself,
     * not a monotonic counter, is what Kotlin polls).
     *
     * This is what reaches a runtime `frust::set_app_theme`/`clear_app_theme`
     * call: unlike the device's `uiMode`, an app theme swap has no
     * `Configuration` event of its own to ride in on, so without this poll
     * the status bar would only catch up at the next unrelated
     * `onConfigurationChanged` (or never, if the device config never
     * changes). Called only while `handle != 0L` (see [doFrame]) — before
     * that, the native side has nothing to report, and the system bars are
     * simply left at the platform default until [surfaceCreated] seeds them.
     */
    private fun pollAppBrightness() {
        val dark = nativeAppIsDark(handle)
        val statusIconsLight = nativeStatusBarIconsAreLight(handle)
        if (dark == lastAppliedDark && statusIconsLight == lastAppliedStatusIconsLight) return
        updateSystemBarsAppearance(dark, statusIconsLight)
    }

    /**
     * Set the frame rate hint on API 30+, requesting the display's maximum
     * refresh rate. This is a HINT only — OEM policy and device capabilities
     * override it. The Choreographer already follows the display's active rate
     * regardless of this hint; this call just signals the platform that our
     * surface can benefit from high-refresh rendering.
     */
    private fun setFrameRateHint(holder: SurfaceHolder) {
        if (Build.VERSION.SDK_INT < 30) return

        val display = display ?: return
        val modes = display.supportedModes.ifEmpty { return }
        val maxRefreshRate = modes.maxOf { it.refreshRate }

        if (Build.VERSION.SDK_INT >= 31) {
            holder.surface.setFrameRate(
                maxRefreshRate,
                Surface.FRAME_RATE_COMPATIBILITY_DEFAULT,
                Surface.CHANGE_FRAME_RATE_ALWAYS
            )
        } else {
            holder.surface.setFrameRate(
                maxRefreshRate,
                Surface.FRAME_RATE_COMPATIBILITY_DEFAULT
            )
        }
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        surfaceHeld = true
        setFrameRateHint(holder)
        if (handle == 0L) {
            if (translucentSurface) {
                // Latch the alpha surface config on the Rust side BEFORE the
                // surface is created — a one-way, pre-init-only opt-in
                // paired with the holder's translucent format configured in
                // [init].
                nativeSetSurfaceMode(true)
            }
            // Initialize plugin platform handles before native init.
            // The application context is stable across activity recreation and is the
            // only context-like parameter plugins need.
            nativeInitPlatform(context.applicationContext)
            resetShortcutCache()
            handle = nativeInit(holder.surface, scaleFactor, context.cacheDir.absolutePath)
            sentDensity = scaleFactor
            if (handle != 0L) {
                nativeSetAppearance(handle, isDarkMode)
                // Seed system-bar icon contrast from the APP's just-resolved
                // brightness, not the device's `isDarkMode` we just fed in —
                // with no override active yet they agree, but sourcing this
                // from the app keeps `surfaceCreated` on the same one true
                // path [pollAppBrightness]/[onConfigurationChanged] use (see
                // [updateSystemBarsAppearance]'s doc).
                updateSystemBarsAppearance(nativeAppIsDark(handle))
                // Seed the reduce-motion accessibility preference beside the
                // appearance: [onResume] already ran (and re-runs on every
                // foreground), but it fires before this handle exists on a cold
                // start, so its push was a no-op.
                pushReduceMotion()
                // Seed the font-size preference the same way.
                pushTextScale()
                // Replay the lifecycle facts the activity hooks dropped while no
                // handle existed. A cold start runs onStart, onResume and window
                // focus before this point, so without it the state stays Detached
                // until the first transition.
                nativeSyncLifecycle(handle, activityStarted, running, hasWindowFocus())
                // Attach the accesskit accessibility adapter to this view.
                // Best-effort: the native side isolates any
                // failure in its own guard, so a missing delegate class or JNI
                // hiccup degrades to "no a11y" rather than blocking startup.
                nativeInitAccessibility(handle, this)
                // Re-dispatch the last known insets: a recreated
                // handle must not stay stale until the next system dispatch,
                // which may never come if nothing about the insets changed.
                lastInsets?.let { dispatchInsets(it) }
                // Folds that arrived before this handle existed.
                pushDisplayFeatures()
                // Flush a deep link that arrived before this handle existed
                // (see `pendingDeepLink`'s doc comment) — a cold-start link
                // must not be silently dropped just because it raced ahead
                // of `nativeInit`.
                pendingDeepLink?.let { url ->
                    pendingDeepLink = null
                    nativeOnDeepLink(handle, url)
                }
                // A hardware keyboard reaches only the focused view.
                ensureViewFocus()
            }
        } else {
            val density = scaleFactor
            nativeOnSurfaceChanged(handle, holder.surface, width, height, density)
            noteDensitySent(density)
        }
    }

    /**
     * Deliver a platform deep link — called by `MainActivity` for both the
     * cold-start link (`onCreate`'s `intent?.data`) and a running-app link
     * (`onNewIntent`) uniformly. Queues until [nativeInit] has returned a
     * handle if the link arrives first (see [pendingDeepLink]); a `null`
     * `url` (no data on the intent) is a no-op.
     */
    fun onDeepLink(url: String?) {
        if (url == null) return
        if (handle == 0L) {
            pendingDeepLink = url
        } else {
            nativeOnDeepLink(handle, url)
        }
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        setFrameRateHint(holder)
        if (handle != 0L) {
            val density = scaleFactor
            nativeOnSurfaceChanged(handle, holder.surface, width, height, density)
            noteDensitySent(density)
        }
    }

    /**
     * The `android:configChanges` manifest entry includes `uiMode`, so a
     * system light/dark toggle reaches here instead of recreating the
     * activity — re-seed the theme's brightness from the fresh configuration.
     *
     * `density` is declared there too, and a density change need not come with
     * a surface callback, so a changed density is sent from here.
     *
     * The reduce-motion preference is a `Settings.Global` row, not a
     * `Configuration` field, so it never reaches this callback — see
     * [reduceMotionObserver].
     */
    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        if (handle != 0L) {
            nativeSetAppearance(handle, isDarkMode)
            // Re-derive system-bar icon contrast from the APP's just-resolved
            // brightness, not `isDarkMode` directly: if an app-forced
            // `frust::set_app_theme` override is active, `nativeSetAppearance`
            // above is a no-op on `theme.brightness` (the override-wins
            // rule — see `frust_shell_common::theme_override`), so re-reading
            // the device here would have flipped the icons to disagree with
            // what the override is actually painting. `nativeAppIsDark`
            // reports the resolved value either way.
            updateSystemBarsAppearance(nativeAppIsDark(handle))
            // The font scale is a `Configuration` field, delivered here because
            // the manifest declares `fontScale` in `android:configChanges`.
            pushTextScale()
            val density = scaleFactor
            if (density != sentDensity && surfaceHeld && holder.surface.isValid) {
                val frame = holder.surfaceFrame
                nativeOnSurfaceChanged(handle, holder.surface, frame.width(), frame.height(), density)
                noteDensitySent(density)
            }
            resendHostedSurfaces()
        }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        surfaceHeld = false
        // Stop (and forget) any in-flight URI-backed clipboard resolution
        // before anything else here: the render surface going away is one of
        // the points nothing should still land a late paste into.
        shutdownClipboardExecutor()
        lastImeFocusHolderEpoch = null
        // The ledger is forgotten here, so a later ACTION_CANCEL for a held
        // contact releases nothing: Rust ends the buttons the tree saw go
        // down itself, inside nativeOnSurfaceDestroyed, before the surface goes.
        forgetMouseButtons()
        if (handle != 0L) {
            nativeOnSurfaceDestroyed(handle)
        }
    }

    // Tap tracking for the keyboard re-show in [pollImeAfterDispatch]: the
    // primary pointer's down position and time, and whether the gesture is
    // still a tap (see [onTouchEvent]).
    private var tapDownX = 0f
    private var tapDownY = 0f
    private var tapDownTime = 0L
    private var gestureIsTap = false

    /**
     * Whether the gesture being dispatched, on this view or a hosted surface's,
     * is a stylus's (either end). Set when it goes down and dropped with its
     * last event, or sooner by a key or an accessibility action
     * ([forgetStylus]), so focus that arrives any other way shows the keyboard.
     */
    private var lastContactStylus = false

    // What the last contact to go down found: the IME state, and the focus
    // holder's generation while a field was active ([stylusTappedEditor]).
    private var stateAtDown: ImeWireState? = null
    private var editorAtDown: Long? = null

    // A stylus stroke that went down in the focused editor and may still start
    // handwriting ([trackHandwriting]), where it went down, and whether that
    // was on the field itself rather than in the margin around it.
    private var handwritingArmed = false
    private var strokeDownX = 0f
    private var strokeDownY = 0f
    private var strokeOnField = false

    /** The view whose current gesture went to handwriting, until its next down ([withholdStroke]). */
    private var handedOverFrom: View? = null

    // The focused editor's rectangle ([usableEditorRect]), and whether it was asked for.
    private var editorRect: FloatArray? = null
    private var editorRectKnown = false

    /**
     * Stylus bookkeeping around the ordinary touch path. The tool is noted
     * before it, because the IME poll inside it reads that, and a stroke that
     * becomes handwriting never reaches it ([withholdStroke]). A down is
     * tracked after it, because the down itself may focus the field. A gesture
     * a native sibling owns is not tracked.
     */
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        noteContactTool(event)
        if (withholdStroke(this, event)) return true
        val handled = super.dispatchTouchEvent(event)
        if (platformViewForwardTarget == null) trackHandwriting(this, event)
        endContact(event)
        return handled
    }

    /**
     * Record the tool of a contact going down ([lastContactStylus]) and what it
     * finds, before the tree sees it. Only a gesture's first pointer is read: a
     * stylus that lands after another pointer is treated as touch.
     */
    internal fun noteContactTool(event: MotionEvent) {
        if (event.actionMasked != MotionEvent.ACTION_DOWN) return
        val tool = event.getToolType(0)
        lastContactStylus =
            tool == MotionEvent.TOOL_TYPE_STYLUS || tool == MotionEvent.TOOL_TYPE_ERASER
        stateAtDown = lastKnownState
        editorAtDown = if (imeActive) lastImeFocusHolderEpoch else null
        handwritingArmed = false
        strokeOnField = false
        editorRectKnown = false
    }

    /** The gesture's last event was dispatched: focus from here on is not the stylus's. */
    internal fun endContact(event: MotionEvent) {
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) forgetStylus()
    }

    /** Input other than the stylus arrived, or its gesture ended ([lastContactStylus]). */
    private fun forgetStylus() {
        lastContactStylus = false
    }

    /**
     * Whether [event] belongs to handwriting and must not reach the tree, asked
     * by [view] before it dispatches.
     *
     * The move that turns an armed stroke into handwriting is withheld however
     * far it jumped, so it can start no selection or sheet drag. The tree's
     * gesture is ended with one cancel through the ordinary path, the session
     * starts, and the rest of the gesture, the platform's own cancel included,
     * is swallowed until [view]'s next down. If the keyboard app then starts no
     * session the stroke is lost: availability was checked just before.
     */
    internal fun withholdStroke(view: View, event: MotionEvent): Boolean {
        if (handedOverFrom === view) {
            if (event.actionMasked != MotionEvent.ACTION_DOWN) return true
            handedOverFrom = null
        }
        if (Build.VERSION.SDK_INT < 34 || !startsHandwriting(view, event)) return false
        val cancel = MotionEvent.obtain(event).apply { action = MotionEvent.ACTION_CANCEL }
        view.dispatchTouchEvent(cancel)
        cancel.recycle()
        handedOverFrom = view
        imm.startStylusHandwriting(view)
        return true
    }

    /**
     * Whether [event] turns the armed stroke into handwriting: its first move
     * past the touch slop, before the long-press timeout (a later one drags a
     * selection), unless the stroke already selected text (a double tap), which
     * the keyboard would replace.
     */
    private fun startsHandwriting(view: View, event: MotionEvent): Boolean {
        if (!handwritingArmed || event.actionMasked != MotionEvent.ACTION_MOVE) return false
        val slop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
        val dx = event.x - strokeDownX
        val dy = event.y - strokeDownY
        if (dx * dx + dy * dy <= slop * slop) return false
        handwritingArmed = false
        val held = event.eventTime - event.downTime >= ViewConfiguration.getLongPressTimeout()
        return !held && !strokeSelectedText() && canHandwrite(view)
    }

    /** Whether text is selected that was not when the contact went down. */
    private fun strokeSelectedText(): Boolean {
        val now = lastKnownState ?: return false
        val before = stateAtDown
        return now.selBase != now.selExt &&
            (before == null || before.selBase != now.selBase || before.selExt != now.selExt)
    }

    /**
     * Follow [view]'s touch stream ([event] in its own coordinates) after the
     * tree saw the event: a stylus down inside the editor arms the stroke
     * ([startsHandwriting]), and anything but a move, a second pointer
     * included, disarms it.
     */
    internal fun trackHandwriting(view: View, event: MotionEvent) {
        if (Build.VERSION.SDK_INT < 34) return
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                strokeDownX = event.x
                strokeDownY = event.y
                handwritingArmed = canHandwrite(view) && strokeStartsInEditor(view)
                strokeOnField = handwritingArmed && strokeStartsOnField()
                // Writing in a field is not a scroll of whatever holds the view.
                if (handwritingArmed) view.parent?.requestDisallowInterceptTouchEvent(true)
            }
            MotionEvent.ACTION_MOVE -> {}
            else -> handwritingArmed = false
        }
    }

    /** Whether a stroke on [view] could be handwriting: [view] is the editor and a stylus writes in it. */
    private fun canHandwrite(view: View): Boolean =
        handle != 0L && isImeEditor(view) && stylusWritesIn(lastKnownState)

    /**
     * Whether the field [state] describes takes its text from the stylus whose
     * gesture is being dispatched, so the soft keyboard stays down for it. Only
     * when handwriting is really possible: with no handwriting in the keyboard
     * app, or a custom editor that publishes no focused rectangle, the keyboard
     * is the only way in.
     */
    private fun stylusWritesIn(state: ImeWireState?): Boolean =
        lastContactStylus && state != null && allowsHandwriting(state) &&
            isHandwritingAvailable() && usableEditorRect() != null

    /**
     * Whether the field itself allows handwriting: never a secret one (Android
     * offers none there), nor a read-only or disabled one, which suppresses the
     * soft keyboard.
     */
    private fun allowsHandwriting(state: ImeWireState): Boolean =
        state.active && !state.suppressSoftKeyboard && !state.hints.secret

    /** Asked before every start: the user can switch keyboards at any time. */
    private fun isHandwritingAvailable(): Boolean =
        Build.VERSION.SDK_INT >= 34 && imm.isStylusHandwritingAvailable()

    /**
     * Whether a stylus tap ending now asks for the keyboard: it went down on
     * the field, which was the editor already ([focusHolder] stood still). The
     * tap that activates a field leaves the keyboard down.
     */
    private fun stylusTappedEditor(focusHolder: Long): Boolean =
        strokeOnField && editorAtDown == focusHolder

    /**
     * The focused editor's rectangle, or `null` when there is none to write in.
     * The query collects the semantics tree, so the answer is kept until the
     * next contact goes down or the editor changes ([pollImeAfterDispatch]).
     */
    private fun usableEditorRect(): FloatArray? {
        if (handle == 0L) return null
        if (!editorRectKnown) {
            editorRectKnown = true
            editorRect = nativeImeEditorRect(handle)
                ?.takeIf { it.size >= 4 && it[2] > 0f && it[3] > 0f }
        }
        return editorRect
    }

    /**
     * Whether the stroke went down in the focused editor's handwriting bounds:
     * its rectangle grown as `EditText`'s is, within [view].
     */
    private fun strokeStartsInEditor(view: View): Boolean {
        val rect = usableEditorRect() ?: return false
        val growX = HANDWRITING_BOUNDS_X_DP * scaleFactor
        val growY = HANDWRITING_BOUNDS_Y_DP * scaleFactor
        val left = maxOf(rect[0] - growX, 0f)
        val top = maxOf(rect[1] - growY, 0f)
        val right = minOf(rect[0] + rect[2] + growX, view.width.toFloat())
        val bottom = minOf(rect[1] + rect[3] + growY, view.height.toFloat())
        return strokeDownX >= left && strokeDownX < right && strokeDownY >= top && strokeDownY < bottom
    }

    /** Whether the stroke went down on the field itself, so a tap beside it is not a tap on it. */
    private fun strokeStartsOnField(): Boolean {
        val rect = usableEditorRect() ?: return false
        return strokeDownX >= rect[0] && strokeDownX < rect[0] + rect[2] &&
            strokeDownY >= rect[1] && strokeDownY < rect[1] + rect[3]
    }

    override fun getAccessibilityNodeProvider(): AccessibilityNodeProvider? =
        super.getAccessibilityNodeProvider()?.let { notingActions(it) }

    /**
     * [provider], the accessibility adapter's, with each action it performs
     * noted as input that is not the stylus's: focus it moves shows the keyboard.
     */
    internal fun notingActions(provider: AccessibilityNodeProvider): AccessibilityNodeProvider =
        object : AccessibilityNodeProvider() {
            override fun createAccessibilityNodeInfo(virtualViewId: Int): AccessibilityNodeInfo? =
                provider.createAccessibilityNodeInfo(virtualViewId)

            override fun findFocus(focusType: Int): AccessibilityNodeInfo? = provider.findFocus(focusType)

            override fun performAction(virtualViewId: Int, action: Int, arguments: Bundle?): Boolean {
                forgetStylus()
                return provider.performAction(virtualViewId, action, arguments)
            }
        }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (handle == 0L) {
            return false
        }
        // Mode B input forwarding: touch-DOWN decides
        // ownership for the WHOLE gesture — a down inside an interactive
        // slot's rect (outside its z-shields) hands this and every subsequent
        // event of the gesture to the native sibling; frust never sees any of
        // it. No mid-gesture handoff in v1.
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            platformViewForwardTarget = platformViewHost?.interactiveTargetAt(event.x, event.y)
        }
        val forwardTarget = platformViewForwardTarget
        if (forwardTarget == null) {
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    tapDownX = event.x
                    tapDownY = event.y
                    tapDownTime = event.eventTime
                    gestureIsTap = true
                }
                MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_CANCEL -> gestureIsTap = false
                MotionEvent.ACTION_MOVE -> if (gestureIsTap) {
                    val slop = ViewConfiguration.get(context).scaledTouchSlop
                    for (i in 0 until event.pointerCount) {
                        val dx = event.getX(i) - tapDownX
                        val dy = event.getY(i) - tapDownY
                        if (dx * dx + dy * dy > slop.toFloat() * slop) {
                            gestureIsTap = false
                            break
                        }
                    }
                }
            }
        }
        if (forwardTarget != null) {
            val copy = MotionEvent.obtain(event)
            // Sibling views are positioned via translationX/Y in the shared
            // FrameLayout root, which this surface view fills at (0,0) — so
            // window-space and surface-space coincide, and the child's local
            // space is a pure translation.
            copy.offsetLocation(-forwardTarget.translationX, -forwardTarget.translationY)
            forwardTarget.dispatchTouchEvent(copy)
            copy.recycle()
            if (event.actionMasked == MotionEvent.ACTION_UP ||
                event.actionMasked == MotionEvent.ACTION_CANCEL
            ) {
                platformViewForwardTarget = null
            }
            return true
        }
        // A mouse is not a finger: its contact goes to the mouse entries, never
        // down the touch path below. It honours the platform-view bypass above
        // (a mouse click over an interactive native slot still reaches the
        // native sibling, as a finger tap does) and shares the tap tracking
        // above, which [dispatchMouseContact] reads for the keyboard re-show.
        if (isMouseContact(event)) {
            return dispatchMouseContact(event)
        }
        // FLAG_CANCELED marks a rejected (palm) lift. It is an inlined constant
        // that nothing sets below API 33, so no SDK_INT guard is needed.
        val liftCanceled = (event.flags and MotionEvent.FLAG_CANCELED) != 0
        // Map Android's masked action to our fixed 0..3 ABI (see `nativeOnTouch`)
        // and forward every active contact, not just the primary one:
        // ACTION_DOWN/ACTION_POINTER_DOWN and ACTION_UP/ACTION_POINTER_UP each
        // carry exactly one changed pointer (`event.actionIndex`); ACTION_MOVE
        // reports every currently-down pointer in the one `MotionEvent`, so it
        // is forwarded as one [forwardContact] call per pointer; ACTION_CANCEL
        // ends every pointer still down, forwarded the same way.
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                if (event.actionMasked == MotionEvent.ACTION_DOWN) {
                    ensureViewFocus()
                }
                // A modifier held on an attached keyboard reaches the tree
                // before the contact does, so a Shift- or Ctrl-click reads it.
                if (event.metaState != lastSentMetaState) {
                    lastSentMetaState = event.metaState
                    nativeOnKey(handle, KEY_ACTION_MODIFIERS, 0, 0, 0, event.metaState, 0)
                }
                forwardContact(event, 0, event.actionIndex)
            }
            MotionEvent.ACTION_MOVE -> {
                for (i in 0 until event.pointerCount) {
                    forwardContact(event, 1, i)
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                forwardContact(event, if (liftCanceled) 3 else 2, event.actionIndex)
            }
            MotionEvent.ACTION_CANCEL -> {
                for (i in 0 until event.pointerCount) {
                    forwardContact(event, 3, i)
                }
            }
            else -> return false
        }
        // The tree may have taken/dropped focus in response to this contact; poll
        // the IME surface and show/hide the keyboard accordingly. Polling after
        // the dispatch keeps the JNI ABI one-directional (no native up-calls).
        // Only the final pointer Up of a TAP may re-show a keyboard the user
        // dismissed: the gesture never moved farther than the touch slop from
        // its down position, never had a second pointer, was not cancelled, and
        // lasted less than the long-press timeout. A scroll, drag, long press
        // or multi-touch gesture never does.
        val isTap = event.actionMasked == MotionEvent.ACTION_UP &&
            !liftCanceled &&
            gestureIsTap &&
            event.eventTime - tapDownTime < ViewConfiguration.getLongPressTimeout()
        if (event.actionMasked == MotionEvent.ACTION_UP) gestureIsTap = false
        pollImeAfterDispatch(touchUp = isTap)
        return true
    }

    /**
     * Send pointer [index] of [event] to the tree with touch [action] code and
     * the tool it reports; only a pen or eraser reports pressure and angles.
     */
    private fun forwardContact(event: MotionEvent, action: Int, index: Int) {
        val tool = when (event.getToolType(index)) {
            MotionEvent.TOOL_TYPE_STYLUS -> CONTACT_TOOL_PEN
            MotionEvent.TOOL_TYPE_ERASER -> CONTACT_TOOL_ERASER
            else -> CONTACT_TOOL_FINGER
        }
        val pen = tool != CONTACT_TOOL_FINGER
        nativeOnContact(
            handle,
            action,
            event.getPointerId(index),
            event.getX(index),
            event.getY(index),
            tool,
            if (pen) event.getPressure(index).coerceIn(0f, 1f) else CONTACT_NO_PRESSURE,
            if (pen) event.getAxisValue(MotionEvent.AXIS_TILT, index) else Float.NaN,
            if (pen) event.getAxisValue(MotionEvent.AXIS_ORIENTATION, index) else Float.NaN,
        )
    }

    /**
     * Mouse and trackpad hover, routed here rather than in `onHoverEvent`.
     *
     * The accessibility adapter installs a `View.OnHoverListener` on this view
     * (`dev.accesskit.android.Delegate`, see [nativeInitAccessibility]), and
     * `View.dispatchHoverEvent` offers every hover to that listener before
     * `onHoverEvent`: had the listener consumed a mouse hover while
     * accessibility is on, an `onHoverEvent` override would never see it.
     * `dispatchGenericMotionEvent` runs before both (the parent hands hover
     * events to a child through it), so a mouse hover always reaches frust
     * here, accessibility on or off.
     *
     * Only a mouse or trackpad pointer ([isMousePointer]) is taken. Touch
     * exploration's hovers come from the touchscreen with a finger tool type,
     * and a stylus hovers with its own tool type; both fall through to `super`
     * untouched and reach the accessibility listener exactly as before. A
     * mouse hover is forwarded and then still dispatched through `super`, so
     * the listener and the view's own hover state see it as they did before
     * this override existed; it is reported handled either way.
     *
     * A hover exit while a button is down is the platform ending the hover
     * stream because a press began (the contact itself follows as
     * `ACTION_DOWN` in [onTouchEvent]), not the pointer leaving: it does not
     * end the frust hover.
     */
    override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
        if (handle != 0L && isMousePointer(event)) {
            when (event.actionMasked) {
                MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE -> {
                    nativeOnMouseHover(handle, event.x, event.y)
                    super.dispatchGenericMotionEvent(event)
                    return true
                }
                MotionEvent.ACTION_HOVER_EXIT -> {
                    if (event.buttonState and MOUSE_BUTTON_MASK == 0) {
                        nativeOnMouseLeft(handle)
                    }
                    super.dispatchGenericMotionEvent(event)
                    return true
                }
            }
        }
        return super.dispatchGenericMotionEvent(event)
    }

    /**
     * Mouse wheel and trackpad scroll (`ACTION_SCROLL`), and the button
     * press/release actions a mouse sends beside its contact.
     *
     * A scroll is converted to physical px with the platform's scaled scroll
     * factors, the same ones a native `ScrollView`/`HorizontalScrollView`
     * applies, and to frust's sign: `AXIS_VSCROLL` is positive for a wheel
     * moved up (toward the content's start), so it is negated, and a
     * wheel-down grows the scroll offset as it does in a native list;
     * `AXIS_HSCROLL` is positive toward the right, already frust's sense. A
     * scroll over an interactive native slot goes to that slot, like a click.
     * With Ctrl held it is a zoom instead: the vertical axis goes unconverted
     * to [nativeOnMouseZoom] and nothing scrolls.
     *
     * `ACTION_BUTTON_PRESS`/`ACTION_BUTTON_RELEASE` carry a press or release
     * that changes no contact (a second button pressed while one is held, or
     * any button released before the last): [syncMouseButtons] forwards the
     * change unless the contact's own event already did.
     */
    override fun onGenericMotionEvent(event: MotionEvent): Boolean {
        if (handle == 0L) {
            return super.onGenericMotionEvent(event)
        }
        when (event.actionMasked) {
            MotionEvent.ACTION_SCROLL -> if (isMousePointer(event)) {
                dispatchMouseScroll(event)
                return true
            }
            MotionEvent.ACTION_BUTTON_PRESS, MotionEvent.ACTION_BUTTON_RELEASE -> if (isMouseContact(event)) {
                val target = platformViewForwardTarget
                if (target != null) {
                    forwardGenericToPlatformView(target, event)
                    return true
                }
                if (event.actionMasked == MotionEvent.ACTION_BUTTON_PRESS) {
                    forwardMouseModifiers(event)
                }
                val released = syncMouseButtons(event)
                pollImeAfterDispatch(touchUp = isMouseClick(event, released))
                return true
            }
        }
        return super.onGenericMotionEvent(event)
    }

    /**
     * Whether a generic [event] comes from a mouse or a trackpad driving the
     * pointer: a mouse tool type, or the mouse source (a trackpad reports
     * itself as the mouse source, possibly with a finger tool type). Never a
     * stylus, and never the touchscreen, which is where touch exploration's
     * finger hovers come from.
     */
    private fun isMousePointer(event: MotionEvent): Boolean {
        val tool = event.getToolType(0)
        if (tool == MotionEvent.TOOL_TYPE_MOUSE) return true
        if (tool == MotionEvent.TOOL_TYPE_STYLUS || tool == MotionEvent.TOOL_TYPE_ERASER) return false
        return event.isFromSource(InputDevice.SOURCE_MOUSE)
    }

    /**
     * Whether a contact [event] (or a button press/release) is a mouse's: the
     * mouse tool type only. A trackpad's finger-tool contacts (a tap-to-click,
     * a two-finger swipe delivered as touches) keep the touch path, where they
     * tap and scroll as a finger does, and their button actions are left to the
     * platform so nothing is forwarded twice.
     */
    private fun isMouseContact(event: MotionEvent): Boolean =
        event.getToolType(event.actionIndex) == MotionEvent.TOOL_TYPE_MOUSE

    /**
     * One mouse-tool event from [onTouchEvent]'s stream: a move with a button
     * held goes to [nativeOnMouseHover] (a drag on the Rust side), and every
     * event's button change goes to [nativeOnMouseButton] via
     * [syncMouseButtons].
     *
     * A press keeps the work the touch path does for a contact: `ACTION_DOWN`
     * gives this view key focus ([ensureViewFocus]) and pushes a changed
     * modifier state first ([forwardMouseModifiers]) so a Shift- or Ctrl-click
     * reads it, and every dispatch ends with [pollImeAfterDispatch], so a
     * click that focuses or leaves a text field shows or hides the keyboard. A
     * primary click (released within the touch slop and before the long-press
     * timeout) re-shows a dismissed keyboard as a finger tap does.
     *
     * `ACTION_CANCEL` sends [MOUSE_PHASE_CANCEL] for every button still held,
     * never an up: the tree's capture ends on either (`RenderRoot` releases it
     * on `Up` or `Cancel`), but only a cancel keeps the press from clicking,
     * and [isMouseClick] never counts it for the keyboard re-show.
     */
    private fun dispatchMouseContact(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                mouseContactDown = true
                mouseContactHadButtons = false
                ensureViewFocus()
                forwardMouseModifiers(event)
            }
            MotionEvent.ACTION_MOVE -> nativeOnMouseHover(handle, event.x, event.y)
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {}
            else -> return false
        }
        val released = syncMouseButtons(event)
        val click = isMouseClick(event, released)
        if (event.actionMasked == MotionEvent.ACTION_UP || event.actionMasked == MotionEvent.ACTION_CANCEL) {
            mouseContactDown = false
            gestureIsTap = false
        }
        pollImeAfterDispatch(touchUp = click)
        return true
    }

    /**
     * Forward the difference between the buttons [event] reports held and
     * [mouseButtonsSent]: each newly released button as an up (a cancel when
     * [event] is `ACTION_CANCEL`), then each newly pressed one as a down, at
     * the event position. Returns the platform buttons released.
     *
     * `ACTION_UP` and `ACTION_CANCEL` hold nothing. An injected contact that
     * never reports a button state holds the primary button from its down to
     * its up. Outside a contact nothing new is pressed, only releases go out.
     */
    private fun syncMouseButtons(event: MotionEvent): Int {
        val reported = event.buttonState and MOUSE_BUTTON_MASK
        if (reported != 0) mouseContactHadButtons = true
        var held = when {
            event.actionMasked == MotionEvent.ACTION_UP ||
                event.actionMasked == MotionEvent.ACTION_CANCEL -> 0
            reported == 0 && mouseContactDown && !mouseContactHadButtons -> MotionEvent.BUTTON_PRIMARY
            else -> reported
        }
        if (!mouseContactDown) held = held and mouseButtonsSent
        val released = mouseButtonsSent and held.inv()
        val pressed = held and mouseButtonsSent.inv()
        val releasePhase =
            if (event.actionMasked == MotionEvent.ACTION_CANCEL) MOUSE_PHASE_CANCEL else MOUSE_PHASE_UP
        for (button in MOUSE_BUTTONS) {
            if (released and button != 0) {
                nativeOnMouseButton(handle, releasePhase, mouseButtonCode(button), event.x, event.y)
            }
        }
        for (button in MOUSE_BUTTONS) {
            if (pressed and button != 0) {
                nativeOnMouseButton(handle, MOUSE_PHASE_DOWN, mouseButtonCode(button), event.x, event.y)
            }
        }
        mouseButtonsSent = held
        return released
    }

    /**
     * Forget the mouse-button ledger ([mouseButtonsSent], [mouseContactDown],
     * [mouseContactHadButtons]) where the surface or the handle goes away, as
     * [lastImeFocusHolderEpoch] is: a contact the platform never ended must
     * not leave the next contact's first diff releasing a button it never
     * pressed.
     */
    private fun forgetMouseButtons() {
        mouseButtonsSent = 0
        mouseContactDown = false
        mouseContactHadButtons = false
    }

    /**
     * Whether [released] ends a primary click: the primary button came up
     * inside a contact that stayed within the touch slop and lasted less than
     * the long-press timeout (the tap tracking [onTouchEvent] keeps), and the
     * contact was not cancelled.
     */
    private fun isMouseClick(event: MotionEvent, released: Int): Boolean =
        event.actionMasked != MotionEvent.ACTION_CANCEL &&
            released and MotionEvent.BUTTON_PRIMARY != 0 &&
            gestureIsTap &&
            event.eventTime - tapDownTime < ViewConfiguration.getLongPressTimeout()

    /**
     * Push [event]'s modifier state ahead of a mouse press or scroll when it
     * changed, the same `KEY_ACTION_MODIFIERS` push the touch path makes ahead
     * of a contact.
     */
    private fun forwardMouseModifiers(event: MotionEvent) {
        if (event.metaState != lastSentMetaState) {
            lastSentMetaState = event.metaState
            nativeOnKey(handle, KEY_ACTION_MODIFIERS, 0, 0, 0, event.metaState, 0)
        }
    }

    /** One `ACTION_SCROLL` from a mouse or trackpad; see [onGenericMotionEvent]. */
    private fun dispatchMouseScroll(event: MotionEvent) {
        val target = platformViewHost?.interactiveTargetAt(event.x, event.y)
        if (target != null) {
            forwardGenericToPlatformView(target, event)
            return
        }
        if (event.metaState and KeyEvent.META_CTRL_ON != 0) {
            val steps = event.getAxisValue(MotionEvent.AXIS_VSCROLL)
            if (steps == 0f) return
            forwardMouseModifiers(event)
            nativeOnMouseZoom(handle, event.x, event.y, steps)
            return
        }
        val config = ViewConfiguration.get(context)
        val dx = event.getAxisValue(MotionEvent.AXIS_HSCROLL) * config.scaledHorizontalScrollFactor
        val dy = -event.getAxisValue(MotionEvent.AXIS_VSCROLL) * config.scaledVerticalScrollFactor
        if (dx == 0f && dy == 0f) return
        forwardMouseModifiers(event)
        nativeOnMouseScroll(handle, event.x, event.y, dx, dy)
    }

    /**
     * Hand a generic pointer event to an interactive native slot, in the
     * slot's local space (the same pure translation [onTouchEvent]'s bypass
     * applies).
     */
    private fun forwardGenericToPlatformView(target: View, event: MotionEvent) {
        val copy = MotionEvent.obtain(event)
        copy.offsetLocation(-target.translationX, -target.translationY)
        target.dispatchGenericMotionEvent(copy)
        copy.recycle()
    }

    /**
     * The post-IME stage of a key down.
     *
     * [onKeyPreIme] offers every [offerable] press to the framework first, so
     * a press it offered is not offered again here: the tree declined it and
     * the IME passed it through. Its pre-IME verdict is reused. A press that
     * never had a pre-IME stage (a key an IME posts through
     * [FrustInputConnection.sendKeyEvent]) is offered here instead. Exactly
     * one stage offers each event.
     *
     * A press the tree handled is consumed (its up too) and reaches no
     * fallback. While a field is focused the two unhandled verdicts differ:
     *
     * - [KEY_VERDICT_DELIVERED], a widget saw the press and declined it: an
     *   Enter, bare or modified, is consumed ([declinedEnterInField]); the
     *   field already had it, so no editor action follows.
     * - [KEY_VERDICT_LEFT], the field left the press to the platform (during
     *   a composition) and the keyboard app passed it through: an Enter ends
     *   the composition and is offered to the tree again, a bare Escape is
     *   consumed so it never becomes Back ([leftKeyInField]).
     *
     * Any other press takes at most one platform fallback
     * ([declinedKeyFallback]), only while a field is focused. Anything else,
     * any press with no field focused included, falls through to the default
     * handling.
     */
    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (handle == 0L || !offerable(event)) {
            return super.onKeyDown(keyCode, event)
        }
        val verdict = if (offeredPreIme(event)) preImeVerdict else offerKey(event)
        if (verdict == KEY_VERDICT_HANDLED || declinedEnterInField(keyCode, verdict)) {
            consumedDownKeys.add(keyCode)
            traceKey("post-ime", "core", event, verdict)
            return true
        }
        val leftRoute = leftKeyInField(keyCode, event, verdict)
        if (leftRoute != null) {
            consumedDownKeys.add(keyCode)
            traceKey("post-ime", leftRoute, event, verdict)
            return true
        }
        // The platform sees this down, so it must see its up too.
        consumedDownKeys.remove(keyCode)
        val route = declinedKeyFallback(keyCode, event)
        if (route != null) {
            traceKey("post-ime", route, event, verdict)
            return true
        }
        traceKey("post-ime", "super", event, verdict)
        return super.onKeyDown(keyCode, event)
    }

    /** Whether [keyCode] is Enter or numpad Enter. */
    private fun isEnterKey(keyCode: Int): Boolean =
        keyCode == KeyEvent.KEYCODE_ENTER || keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER

    /**
     * Whether a key is Enter or numpad Enter, with or without modifiers, that
     * the tree received and declined ([KEY_VERDICT_DELIVERED]) while a field
     * is focused. Such a press is consumed and nothing else acts on it: the
     * field already had this Enter, and the editor action would hand it a
     * second one.
     */
    private fun declinedEnterInField(keyCode: Int, verdict: Int): Boolean =
        imeActive && verdict == KEY_VERDICT_DELIVERED && isEnterKey(keyCode)

    /**
     * The platform's handling of a down the focused field left to it
     * ([KEY_VERDICT_LEFT]) and the keyboard app passed through, only while a
     * field is focused ([imeActive]):
     *
     * - Enter or numpad Enter, bare or modified: the keyboard app's composing
     *   text is finished ([FrustInputConnection.finishComposingForKey]), then
     *   the same key event is offered to the tree again ([offerKey]), with
     *   its modifiers. The field, no longer composing, handles that Enter as
     *   it would outside a composition: it submits or inserts a newline. The
     *   press is consumed whatever the second offer answers.
     * - A bare Escape: nothing acts, and the press is consumed so it never
     *   becomes Back.
     *
     * Returns the trace route when it consumed the press, `null` for any
     * other press, which goes on to [declinedKeyFallback].
     */
    private fun leftKeyInField(keyCode: Int, event: KeyEvent, verdict: Int): String? {
        if (!imeActive || verdict != KEY_VERDICT_LEFT) {
            return null
        }
        if (isEnterKey(keyCode)) {
            activeConnection?.finishComposingForKey()
            offerKey(event)
            return "left-enter"
        }
        if (keyCode == KeyEvent.KEYCODE_ESCAPE && event.hasNoModifiers()) {
            return "left-escape"
        }
        return null
    }

    /**
     * The platform's handling of a down the tree declined or the field left
     * to it, in this order and only while a field is focused ([imeActive]):
     *
     * 1. Ctrl+C/X/V/A runs the matching edit command ([dispatchEditCommand]).
     *    A soft keyboard never sends these chords; a physical keyboard and an
     *    injected key do.
     * 2. Anything else is typed or deleted by [hardwareTextFallback].
     *
     * Enter never gets here while a field is focused ([declinedEnterInField],
     * [leftKeyInField]), so this fallback never runs the editor action. With
     * no field focused nothing could answer an edit command, so nothing acts
     * and the press stays the host's. Returns the trace route when a fallback
     * acted, `null` when none did.
     */
    private fun declinedKeyFallback(keyCode: Int, event: KeyEvent): String? {
        if (!imeActive) {
            return null
        }
        if (event.isCtrlPressed) {
            val command = when (keyCode) {
                KeyEvent.KEYCODE_C -> EDIT_COMMAND_COPY
                KeyEvent.KEYCODE_X -> EDIT_COMMAND_CUT
                KeyEvent.KEYCODE_V -> EDIT_COMMAND_PASTE
                KeyEvent.KEYCODE_A -> EDIT_COMMAND_SELECT_ALL
                else -> null
            }
            if (command != null) {
                dispatchEditCommand(command)
                return "fallback-edit"
            }
        }
        return hardwareTextFallback(keyCode, event)
    }

    /**
     * The release half of [onKeyDown]. [onKeyPreIme] offers an up like a
     * down, so this offers only an up that had no pre-IME stage, and consumes
     * it exactly when its down was consumed. A cancelled up is offered only
     * when its down was ([offerable]), on the same terms.
     */
    override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean {
        if (handle != 0L && offerable(event) && !offeredPreIme(event)) {
            val verdict = offerKey(event)
            if (consumedDownKeys.remove(keyCode)) {
                traceKey("post-ime", "core", event, verdict)
                return true
            }
            traceKey("post-ime", "super", event, verdict)
        }
        return super.onKeyUp(keyCode, event)
    }

    /**
     * The first stage of every key: while a native handle exists, every
     * [offerable] press is offered to the framework before the IME sees it,
     * with or without a focused field. A down the tree handled is consumed,
     * so the IME never sees it, and so is the up of a consumed down. Anything
     * else, a press declined ([KEY_VERDICT_DELIVERED]) or left to the platform
     * ([KEY_VERDICT_LEFT]) alike, goes to the IME through `super`, so the
     * keyboard app gets it first; if the IME passes it through, [onKeyDown]
     * applies the platform rules for its verdict without offering it again.
     * The event and its verdict are recorded for [offeredPreIme].
     */
    override fun onKeyPreIme(keyCode: Int, event: KeyEvent): Boolean {
        if (handle == 0L || !offerable(event)) {
            return super.onKeyPreIme(keyCode, event)
        }
        preImeEventTime = event.eventTime
        preImeKeyCode = event.keyCode
        preImeAction = event.action
        preImeRepeatCount = event.repeatCount
        val verdict = offerKey(event)
        preImeVerdict = verdict
        val consumed = if (event.action == KeyEvent.ACTION_DOWN) {
            if (verdict == KEY_VERDICT_HANDLED) {
                consumedDownKeys.add(keyCode)
            } else {
                consumedDownKeys.remove(keyCode)
            }
            verdict == KEY_VERDICT_HANDLED
        } else {
            consumedDownKeys.remove(keyCode)
        }
        if (consumed) {
            traceKey("pre-ime", "core", event, verdict)
            return true
        }
        traceKey("pre-ime", "super", event, verdict)
        return super.onKeyPreIme(keyCode, event)
    }

    /** Key focus left this view or its window: release every held key. */
    override fun onFocusChanged(gainFocus: Boolean, direction: Int, previouslyFocusedRect: Rect?) {
        super.onFocusChanged(gainFocus, direction, previouslyFocusedRect)
        if (!gainFocus) {
            cancelHeldKeys()
        }
    }

    /**
     * Whether [event] may be offered to the framework at all: a plain down or
     * up, not a system, gamepad or [neverIntercepted] key, and not cancelled.
     * The one cancelled event offered is the up of a key whose down was
     * ([offeredDownKeys]), so the framework still releases it.
     */
    private fun offerable(event: KeyEvent): Boolean =
        (event.action == KeyEvent.ACTION_DOWN || event.action == KeyEvent.ACTION_UP) &&
            !event.isSystem &&
            (!event.isCanceled || cancelledReleaseOfOfferedDown(event)) &&
            !KeyEvent.isGamepadButton(event.keyCode) &&
            !neverIntercepted(event.keyCode)

    /** Whether [event] is a cancelled up of a key whose down was offered. */
    private fun cancelledReleaseOfOfferedDown(event: KeyEvent): Boolean =
        event.action == KeyEvent.ACTION_UP && event.keyCode in offeredDownKeys

    /** Whether [event] is the one [onKeyPreIme] last offered. */
    private fun offeredPreIme(event: KeyEvent): Boolean =
        event.eventTime == preImeEventTime &&
            event.keyCode == preImeKeyCode &&
            event.action == preImeAction &&
            event.repeatCount == preImeRepeatCount

    /**
     * Hand one key to [nativeOnKey] and reconcile the IME surface the key may
     * have moved (a Tab into a field, a shortcut that focuses one). The base
     * character is the key's with Ctrl, Meta and Alt lifted, so `Ctrl+C` reads
     * as `c`; a dead key carries no character.
     */
    private fun offerKey(event: KeyEvent): Int {
        forgetStylus()
        val action = if (event.action == KeyEvent.ACTION_DOWN) KEY_ACTION_DOWN else KEY_ACTION_UP
        if (action == KEY_ACTION_DOWN) {
            offeredDownKeys.add(event.keyCode)
        } else {
            offeredDownKeys.remove(event.keyCode)
        }
        val chordMask = KeyEvent.META_CTRL_MASK or KeyEvent.META_META_MASK or KeyEvent.META_ALT_MASK
        val unicodeChar = plainCodePoint(event.unicodeChar)
        val baseChar = plainCodePoint(event.getUnicodeChar(event.metaState and chordMask.inv()))
        lastSentMetaState = event.metaState
        val verdict = nativeOnKey(
            handle,
            action,
            event.keyCode,
            unicodeChar,
            baseChar,
            event.metaState,
            event.repeatCount,
        )
        pollImeAfterDispatch()
        return verdict
    }

    /**
     * Type or delete a post-IME key the framework declined while a field is
     * focused, on the live connection's mirror: Backspace/Forward-delete edit
     * at the selection, a printable character without Ctrl or Meta is
     * committed. Returns the trace route when it acted, `null` when it did not.
     */
    private fun hardwareTextFallback(keyCode: Int, event: KeyEvent): String? {
        val connection = activeConnection ?: return null
        if (keyCode == KeyEvent.KEYCODE_DEL || keyCode == KeyEvent.KEYCODE_FORWARD_DEL) {
            connection.deleteAtSelection(
                keyCode == KeyEvent.KEYCODE_FORWARD_DEL,
                endComposition = true,
            )
            return "fallback-delete"
        }
        val unicodeChar = plainCodePoint(event.unicodeChar)
        if (unicodeChar >= 0x20 && !event.isCtrlPressed && !event.isMetaPressed) {
            connection.commitHardwareText(String(Character.toChars(unicodeChar)))
            return "fallback-commit"
        }
        return null
    }

    /** Give this view key focus when nothing in its window holds it. */
    private fun ensureViewFocus() {
        if (rootView.findFocus() == null) {
            requestFocus()
        }
    }

    /** Release every held key and modifier on the framework side. */
    private fun cancelHeldKeys() {
        clearKeyBookkeeping()
        if (handle != 0L) {
            nativeOnKey(handle, KEY_ACTION_CANCEL, 0, 0, 0, 0, 0)
        }
    }

    /**
     * Forget this view's own key state: the consumed and offered downs, the
     * pre-IME marker and the meta state last sent. The framework side is released
     * separately ([cancelHeldKeys], or `nativeOnPause`/`nativeOnStop`, which
     * cancel in Rust).
     */
    private fun clearKeyBookkeeping() {
        consumedDownKeys.clear()
        offeredDownKeys.clear()
        preImeEventTime = -1L
        preImeKeyCode = -1
        preImeAction = -1
        preImeRepeatCount = -1
        preImeVerdict = KEY_VERDICT_NOT_DELIVERED
        lastSentMetaState = 0
    }

    /** One `frust-keys` trace line: stage, route and verdict, never the character. */
    private fun traceKey(stage: String, route: String, event: KeyEvent, verdict: Int) {
        if (!Log.isLoggable(KEY_TAG, Log.DEBUG)) return
        val key = if (event.isPrintingKey) "printing" else KeyEvent.keyCodeToString(event.keyCode)
        val action = if (event.action == KeyEvent.ACTION_DOWN) "down" else "up"
        val answer = when (verdict) {
            KEY_VERDICT_HANDLED -> "handled"
            KEY_VERDICT_DELIVERED -> "delivered"
            KEY_VERDICT_LEFT -> "left"
            KEY_VERDICT_NOT_OFFERED -> "not-offered"
            else -> "not-delivered"
        }
        Log.d(
            KEY_TAG,
            "stage=$stage route=$route action=$action key=$key repeat=${event.repeatCount} verdict=$answer",
        )
    }

    /**
     * Send one decoded clipboard/selection verb to the focused editable and
     * reconcile the IME mirror in the same pass — the shared body behind both
     * host-driven routes ([onKeyDown]'s hardware chords and
     * [FrustInputConnection.performContextMenuAction]'s IME menu actions).
     *
     * A paste reads the clipboard here, on the JVM side that owns it, and is
     * simply not sent when the read yields nothing ([readClipboardText]
     * documents when that happens) — including the case where the clip is
     * URI-backed and [readClipboardText] has instead handed the item to
     * [readClipboardTextAsync], which dispatches on its own once (and if) the
     * text arrives. The press is still reported consumed by the callers in
     * that case: the user asked a focused field to paste, and letting the
     * chord fall through to the platform afterwards would be a second,
     * unrelated interpretation of the same press.
     *
     * The synchronous [pollImeAfterDispatch] is the same two-step shape
     * [FrustInputConnection.performEditorAction] uses: the verb changed the
     * field's text or selection *during this event pass*, and without the poll
     * the mirror [Editable] would keep the pre-edit state until some other IME
     * callback happened to push it back to Rust.
     */
    private fun dispatchEditCommand(command: Int) {
        if (command == EDIT_COMMAND_PASTE) {
            val text = readClipboardText()
            if (text.isNullOrEmpty()) {
                return
            }
            nativeEditCommand(handle, command, text)
        } else {
            nativeEditCommand(handle, command, null)
        }
        pollImeAfterDispatch()
    }

    /**
     * The view is a text editor only while a frust field is active ([imeActive]). An idle
     * surface that reported as an editor made Android auto-show the keyboard on every
     * window-focus gain, because the surface holds view focus for hardware keys.
     */
    override fun onCheckIsTextEditor(): Boolean = imeActive && imeEditor === this

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection? =
        createInputConnection(this, outAttrs)

    /**
     * Whether [view] (this view or a hosted surface's view) is the editor
     * right now: a frust field is active and [view] is [imeEditor]. Answers
     * each one's `onCheckIsTextEditor`.
     */
    internal fun isImeEditor(view: View): Boolean = imeActive && imeEditor === view

    /**
     * The input connection for [target], this view or a hosted surface's
     * view: a fresh [FrustInputConnection] against the same IME state when
     * [target] is the editor ([isImeEditor]), `null` otherwise, so a view that
     * is not the editor never takes the IME's text. With no active field there
     * is no editor and no connection: the platform asks here whatever
     * `onCheckIsTextEditor` answers, and a keyboard app holding a connection
     * may open its keyboard for a hardware key.
     */
    internal fun createInputConnection(target: View, outAttrs: EditorInfo): InputConnection? {
        if (!isImeEditor(target)) return null
        val state = lastKnownState
        val hints = state?.hints ?: ImeWireHints.DEFAULT
        applyImeHints(outAttrs, hints)
        applyImeKeyboardType(outAttrs, hints, state?.keyboardType ?: KEYBOARD_TYPE_TEXT)
        outAttrs.initialSelStart = state?.selBase ?: -1
        outAttrs.initialSelEnd = state?.selExt ?: -1
        if (Build.VERSION.SDK_INT >= 35) {
            outAttrs.setStylusHandwritingEnabled(state != null && allowsHandwriting(state))
        }
        return FrustInputConnection(target).also {
            it.seed(state)
            activeConnection = it
        }
    }

    /**
     * The view the IME should edit through for a state naming [hostedSurface]
     * ([NO_HOSTED_SURFACE] for a field on this surface): this view, or that
     * surface's view while it is placed in a window, else `null`.
     */
    private fun editorFor(hostedSurface: Long): View? {
        if (hostedSurface == NO_HOSTED_SURFACE) return this
        val hosted = platformViewHost?.hostedSurfaceView(hostedSurface) ?: return null
        return if (hosted.isAttachedToWindow) hosted else null
    }

    /** The window token of [imeEditor]'s window (this view's when there is none). */
    private fun editorWindowToken(): IBinder? = (imeEditor ?: this).windowToken

    /** Restart input on [imeEditor], if there is one. */
    private fun restartEditor() {
        imeEditor?.let { imm.restartInput(it) }
    }

    /**
     * The focused field moved to another surface while the session stayed
     * active (a field on this surface, then one in a sheet, or the reverse),
     * or the hosted view it lives in was placed or removed: make [editor] the
     * editor. The previous editor stops answering as one and its input is
     * restarted, so the platform drops its connection, and the live
     * connection is dropped with its composition: one editor at a time, and
     * no text from the previous field reaches the new one. Then [editor]
     * takes focus in its own window and starts a fresh session, showing the
     * keyboard unless the field suppresses it or a stylus writes in it. A
     * `null` [editor] (its view is in no window) leaves no editor until it is
     * placed again.
     */
    private fun handOffEditor(editor: View?, state: ImeWireState) {
        val previous = imeEditor
        imeEditor = editor
        activeConnection?.dropComposition()
        activeConnection = null
        if (previous != null && previous.isAttachedToWindow) {
            imm.restartInput(previous)
        }
        if (editor == null) return
        editor.requestFocus()
        imm.restartInput(editor)
        if (state.suppressSoftKeyboard) {
            imm.hideSoftInputFromWindow(editor.windowToken, 0)
        } else if (!stylusWritesIn(state)) {
            imm.showSoftInput(editor, 0)
        }
    }

    /**
     * A hosted surface's view was attached to or detached from a window (a
     * sheet placing or releasing it): re-run the IME poll on the next loop
     * turn, so the editor follows the view ([handOffEditor]).
     */
    internal fun hostedViewWindowChanged() {
        if (handle == 0L) return
        post { pollImeAfterDispatch() }
    }

    /**
     * A hosted surface's [view] gained or lost its window's focus. A loss
     * releases every held key, as this view's own window does
     * ([onActivityWindowFocusChanged]). A gain while [view] is the editor shows
     * the keyboard again, unless the field suppresses it or a stylus writes in
     * it: a field focused before its sheet's window took focus asked while the
     * view was not served.
     */
    internal fun hostedWindowFocusChanged(view: View, hasFocus: Boolean) {
        if (!hasFocus) {
            cancelHeldKeys()
            return
        }
        val state = lastKnownState
        if (isImeEditor(view) && state?.suppressSoftKeyboard == false && !stylusWritesIn(state)) {
            view.post { if (isImeEditor(view)) imm.showSoftInput(view, 0) }
        }
    }

    /** A hosted surface's view lost key focus: release every held key, as [onFocusChanged] does. */
    internal fun hostedKeyFocusLost() {
        cancelHeldKeys()
    }

    /**
     * Map the wire hint flags onto the `EditorInfo`/`InputType` configuration.
     *
     * `secret` switches to secure entry (`TYPE_TEXT_VARIATION_PASSWORD`) and
     * always implies `TYPE_TEXT_FLAG_NO_SUGGESTIONS` and
     * `IME_FLAG_NO_PERSONALIZED_LEARNING`: typing into a secret field must not
     * surface the composed text in the suggestion strip, nor let the IME commit
     * it to its learned-word dictionary. `!suggestions` sets
     * `TYPE_TEXT_FLAG_NO_SUGGESTIONS` (which also switches off autocorrect) and
     * `!learning` sets `IME_FLAG_NO_PERSONALIZED_LEARNING`, each without
     * masking entry.
     *
     * `autocorrect` and `autocapitalize` add no flag: the plain text field has
     * never set `TYPE_TEXT_FLAG_AUTO_CORRECT` or `TYPE_TEXT_FLAG_CAP_SENTENCES`,
     * so their only Android effect is the one `suggestions` already carries.
     * `smartPunctuation` has no Android effect. `emptyBackspace` only keeps
     * the byte-exact entry surface free of the extract UI
     * (`IME_FLAG_NO_EXTRACT_UI`), as the raw-entry configuration always was.
     *
     * `passwordAutofill` changes nothing here: a secret field keeps the
     * password input type and both flags above either way, because this
     * surface publishes no autofill structure (no `onProvideAutofillStructure`
     * node for the field), so the autofill framework has no password field to
     * offer to fill or save. The flag is parsed for symmetry with iOS and for
     * a future autofill structure.
     *
     * Deliberately does **not** add `TYPE_TEXT_VARIATION_VISIBLE_PASSWORD`: it
     * can disable swipe typing on some IMEs, and zero-composing was verified
     * without it.
     *
     * [createInputConnection] builds no connection while no field is active;
     * [ImeWireHints.DEFAULT] is only its fallback for a state not yet read.
     */
    private fun applyImeHints(outAttrs: EditorInfo, hints: ImeWireHints) {
        var inputType = InputType.TYPE_CLASS_TEXT
        var imeOptions = EditorInfo.IME_ACTION_DONE
        if (hints.secret) {
            inputType = inputType or InputType.TYPE_TEXT_VARIATION_PASSWORD
        }
        if (hints.secret || !hints.suggestions) {
            inputType = inputType or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        }
        if (hints.secret || !hints.learning) {
            imeOptions = imeOptions or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
        }
        if (hints.emptyBackspace) {
            imeOptions = imeOptions or EditorInfo.IME_FLAG_NO_EXTRACT_UI
        }
        outAttrs.inputType = inputType
        outAttrs.imeOptions = imeOptions
    }

    /**
     * Map the wire `"keyboardType"` string onto `EditorInfo.inputType`, after
     * [applyImeHints] has set the hint baseline. Only `inputType` is
     * rewritten; `imeOptions` stay as the hints set them.
     *
     * A secret numeric field gets `TYPE_NUMBER_VARIATION_PASSWORD`, and a
     * secret phone field falls back to the numeric password class, so the
     * keypad never offers suggestions. A secret email/url field keeps the
     * password text input type unchanged. Text-class flags are never OR-ed
     * into number or phone classes.
     */
    private fun applyImeKeyboardType(
        outAttrs: EditorInfo,
        hints: ImeWireHints,
        keyboardType: String,
    ) {
        val secret = hints.secret
        val numberClass = InputType.TYPE_CLASS_NUMBER
        val numberBase =
            if (secret) numberClass or InputType.TYPE_NUMBER_VARIATION_PASSWORD else numberClass
        val noSuggestions =
            if (!secret && !hints.suggestions) {
                InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            } else {
                0
            }
        when (keyboardType) {
            KEYBOARD_TYPE_NUMBER -> outAttrs.inputType = numberBase
            KEYBOARD_TYPE_SIGNED_NUMBER ->
                outAttrs.inputType = numberBase or InputType.TYPE_NUMBER_FLAG_SIGNED
            KEYBOARD_TYPE_DECIMAL ->
                outAttrs.inputType = numberBase or InputType.TYPE_NUMBER_FLAG_DECIMAL
            KEYBOARD_TYPE_SIGNED_DECIMAL ->
                outAttrs.inputType =
                    numberBase or InputType.TYPE_NUMBER_FLAG_SIGNED or
                        InputType.TYPE_NUMBER_FLAG_DECIMAL
            KEYBOARD_TYPE_PHONE ->
                outAttrs.inputType = if (secret) numberBase else InputType.TYPE_CLASS_PHONE
            KEYBOARD_TYPE_EMAIL ->
                if (!secret) {
                    outAttrs.inputType =
                        InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS or
                            noSuggestions
                }
            KEYBOARD_TYPE_URL ->
                if (!secret) {
                    outAttrs.inputType =
                        InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI or
                            noSuggestions
                }
            else -> Unit // "text" or unknown: the hint baseline stands.
        }
    }

    /**
     * After every native dispatch, reconcile the soft keyboard with the focused
     * widget's IME surface: newly-active ⇒ take focus + restart input (and
     * show the keyboard, unless [ImeWireState.suppressSoftKeyboard] says the
     * field wants no on-screen keyboard); newly-inactive ⇒ hide it, then end
     * the editor's input session, so the keyboard app keeps no connection it
     * could reopen the keyboard for.
     *
     * A **steady-active** field whose [ImeWireState.hints] changed since
     * the last poll (e.g. a field that starts with every assistance flag on and
     * turns `secret` while still focused, without ever losing/regaining focus)
     * also forces [InputMethodManager.restartInput]: `EditorInfo`/`InputType`
     * are fixed at [onCreateInputConnection] time and Android never re-queries
     * them on an already-bound `InputConnection`, so without this restart a
     * field that becomes secret *after* the IME already connected would keep
     * leaking into the suggestion strip under the stale, non-secure
     * `EditorInfo` (the exact gap this task closes — see `onCreateInputConnection`'s
     * doc for how the fresh `EditorInfo` is derived).
     *
     * A **steady-active** field whose [ImeWireState.suppressSoftKeyboard]
     * flipped on since the last poll (an editable field went read-only, or
     * focus moved onto a suppressed field without an intervening inactive
     * edge) hides a keyboard that is already up — the `InputConnection` itself
     * is untouched, since nothing about which field is focused changed.
     *
     * When [touchUp] is true (the pointer Up that ends a tap: no movement beyond
     * the touch slop, no second pointer, no cancel, shorter than the long-press
     * timeout; see [onTouchEvent]) and
     * the field is steady-active and does not suppress the soft keyboard, the
     * keyboard is shown again with [InputMethodManager.showSoftInput]. Back hides
     * the keyboard without changing Rust's active state, so no edge would
     * otherwise re-show it. This is a no-op when the keyboard is already up, and
     * it never calls `restartInput`, which would drop an active composition.
     *
     * A field a stylus activates takes its text by handwriting where that is
     * possible ([stylusWritesIn]), so the keyboard stays down for it; the next
     * tap on the field, by finger or stylus ([stylusTappedEditor]), shows it. A
     * keyboard already up is left alone.
     *
     * The polled IME state carries no field or caret rectangle, so the tap is
     * not hit-tested against the focused field: a tap elsewhere on the surface,
     * on content that does not take focus, also re-shows the keyboard.
     */
    private fun pollImeAfterDispatch(touchUp: Boolean = false) {
        if (handle == 0L) return
        val state = parseImeState(nativeImeState(handle)) ?: return
        val previous = lastKnownState
        lastKnownState = state
        val hintsChanged = previous != null && previous.hints != state.hints
        val keyboardTypeChanged = previous != null && previous.keyboardType != state.keyboardType
        val suppressSoftKeyboardChanged =
            previous != null && previous.suppressSoftKeyboard != state.suppressSoftKeyboard
        val focusHolderEpoch = nativeFocusHolderEpoch(handle)
        val focusMoved =
            lastImeFocusHolderEpoch != null && lastImeFocusHolderEpoch != focusHolderEpoch
        lastImeFocusHolderEpoch = focusHolderEpoch
        // The view the IME edits through: this one, or the view of the hosted
        // surface the focused field is in (`"hostedSurface"`), which sits in
        // another window that holds the input focus (a sheet's dialog).
        val editor = if (state.active) editorFor(state.hostedSurface) else this
        if (!imeActive || focusMoved || suppressSoftKeyboardChanged || editor !== imeEditor) {
            editorRectKnown = false
        }
        if (state.active && !imeActive) {
            // Order is load-bearing: onCheckIsTextEditor() reads both.
            imeActive = true
            imeEditor = editor
            if (editor != null) {
                editor.requestFocus()
                // Rebuild the InputConnection so its mirror starts from `state` —
                // needed unconditionally: the connection is what carries copy
                // (performContextMenuAction, hardware Ctrl+C), and a read-only
                // field is still focusable and copyable even with no keyboard.
                imm.restartInput(editor)
                if (!state.suppressSoftKeyboard && !stylusWritesIn(state)) {
                    imm.showSoftInput(editor, 0)
                }
                // else: the field asked for the input surface without a keyboard
                // — there is nothing to type into a read-only field, so leave the
                // soft keyboard down while the connection above stays live.
            }
        } else if (!state.active && imeActive) {
            imeActive = false
            val endedEditor = imeEditor
            val token = editorWindowToken()
            imeEditor = this
            activeConnection = null
            imm.hideSoftInputFromWindow(token, 0)
            // Hiding leaves the keyboard app connected to the field that is
            // gone, and it may reopen the keyboard for the next hardware key.
            // No view is the editor now, so the restart ends that connection
            // (createInputConnection answers null).
            if (endedEditor != null && endedEditor.isAttachedToWindow) {
                imm.restartInput(endedEditor)
            }
        } else if (state.active && imeActive && editor !== imeEditor) {
            // The field moved to or from a hosted surface's view (see
            // handOffEditor); a move inside one surface keeps its editor.
            handOffEditor(editor, state)
        } else if (state.active && imeActive && focusMoved) {
            // Focus moved between two active fields (no show/hide edge). The
            // text, selection and types may all match, so `reconcileTo` can
            // see nothing to do while the composing region and the keyboard's
            // composition still belong to the previous field. Drop the
            // composition, forget the dedup snapshot, and start a fresh IME
            // session; the restart also takes a changed content or keyboard
            // type, since `onCreateInputConnection` builds a fresh `EditorInfo`.
            // The holder generation stands still for a tap inside the focused
            // field, so a caret tap never lands here. Never show here; a field
            // that suppresses the soft keyboard still hides it, as the suppress
            // branch below does for the same field.
            activeConnection?.dropComposition()
            restartEditor()
            if (state.suppressSoftKeyboard) {
                imm.hideSoftInputFromWindow(editorWindowToken(), 0)
            }
        } else if (state.active && (hintsChanged || keyboardTypeChanged)) {
            // Same field, no show/hide edge, but the hint flags
            // (or the keyboard-type hint) changed under it — force a fresh EditorInfo/InputType (see this
            // function's doc). `restartInput` re-invokes
            // `onCreateInputConnection`, which reseeds the mirror from the
            // already-updated `lastKnownState`, so no separate `reconcileTo`
            // call is needed on this path.
            restartEditor()
        } else if (state.active && suppressSoftKeyboardChanged && state.suppressSoftKeyboard) {
            // The focused field itself didn't change (no show/hide edge, no
            // hint change) but it just became suppressed while the
            // keyboard was already showing — e.g. an editable field went
            // read-only under the same focus. The connection carries copy and
            // stays exactly as it is; only the keyboard needs to go away.
            imm.hideSoftInputFromWindow(editorWindowToken(), 0)
        } else if (state.active) {
            // Steady active (no show/hide edge, same hints, same
            // suppression): reconcile the live mirror to the focused field's
            // published state — a caret moved by a tap, or a whole-field text
            // change from a field switch or a submit-clear. `reconcileTo`
            // compares against the LIVE editable (not the racing
            // `lastKnownState`), so a pre-advanced snapshot can't hide a
            // change.
            activeConnection?.reconcileTo(state)
            if (touchUp && !state.suppressSoftKeyboard &&
                (!stylusWritesIn(state) || stylusTappedEditor(focusHolderEpoch))
            ) {
                imeEditor?.let { imm.showSoftInput(it, 0) }
            }
        }
    }

    /**
     * Drain the framework's two clipboard slots and act on them — the JVM half
     * of the clipboard channel, called once per frame from [doFrame] directly
     * after the post-dispatch IME reconcile.
     *
     * Both slots are one-shot edges on the Rust side. `nativeFrameSync`
     * drains them to learn that one is pending and holds the value until the
     * matching `nativeTake*` call here hands it over, so a frame whose [sync]
     * bit is clear has nothing to drop and makes no crossing. `ClipboardManager`
     * itself is only touched when a drain actually reports something.
     *
     * The paste direction is deliberately a *second* dispatch rather than a
     * return value: the framework asks ([nativeTakePasteRequest]), this side
     * reads the clipboard, and the text goes back in through
     * [nativeEditCommand]. A read that yields nothing — an empty clipboard, or
     * the Android 10+ focus gate in [readClipboardText] — simply dispatches
     * nothing, which is why the request does not have to be remembered
     * anywhere: it is answered or it is dropped, and the framework's own
     * request slot is already clear either way.
     *
     * **No ActionMode and no GestureDetector anywhere in this view**: the
     * selection toolbar over a selection is drawn by the framework
     * (`frust_core::SelectionToolbarPolicy::Framework`, the default), which is
     * what publishes the copy/paste intent this method drains. Do not add a
     * native `ActionMode.Callback` or a `GestureDetector` long-press here —
     * they would present a *second*, competing toolbar over the framework's own
     * and steal the gesture that raises it.
     */
    private fun syncClipboard(sync: Long) {
        if (sync and FRAME_SYNC_CLIPBOARD_WRITE != 0L) {
            nativeTakeClipboardWrite(handle)?.let { writeClipboardText(it) }
        }
        if (sync and FRAME_SYNC_PASTE_REQUEST != 0L && nativeTakePasteRequest(handle)) {
            // The same body the hardware Ctrl+V and the IME's own paste action
            // take: read here, dispatch only when there is something to insert,
            // then reconcile the mirror in this pass.
            dispatchEditCommand(EDIT_COMMAND_PASTE)
        }
    }

    /**
     * Put `text` on the system clipboard as a plain-text clip.
     *
     * Best-effort by design: `setPrimaryClip` is a binder call into another
     * process, and a failing one (a clip too large for the transaction buffer,
     * a clipboard service killed under memory pressure, an OEM policy refusing
     * the write) must not take down the Choreographer callback this runs on.
     * The failure is logged without the text — a copied password is exactly as
     * sensitive as a pasted one.
     *
     * The clip is labelled `"text"` and written as plain text: this side never
     * has styled content to preserve, since the framework hands over a plain
     * `String`. On Android 13+ the system itself shows a "copied" confirmation
     * for this write — nothing here suppresses or duplicates it.
     */
    private fun writeClipboardText(text: String) {
        try {
            clipboard.setPrimaryClip(ClipData.newPlainText("text", text))
        } catch (e: RuntimeException) {
            Log.w(TAG, "clipboard write failed", e)
        }
    }

    /**
     * Read the system clipboard's primary clip as plain text, or null when
     * there is nothing usable to paste **this pass**.
     *
     * Three platform behaviours this deliberately lives with:
     *
     * * **The focus gate (Android 10+).** `getPrimaryClip` returns null unless
     *   the calling app currently has input focus. A paste attempted while the
     *   window is not focused legitimately yields nothing; it is not an error
     *   state to report to the user, and a null return is indistinguishable
     *   here from an empty clipboard on purpose.
     * * **The read toast (Android 12+).** The system shows a
     *   "<app> pasted from <app>" toast the first time an app reads *another*
     *   app's clip through `getPrimaryClip`. That is by design and not worth
     *   engineering around: this method is only ever reached from a
     *   user-initiated paste. `hasPrimaryClip` (and `getPrimaryClipDescription`)
     *   do NOT raise it, which is why the emptiness gate runs first: the cheap
     *   check costs the user nothing, and only the real read — which happens
     *   solely because a paste was asked for — ever crosses that line.
     * * **A refused read.** A `SecurityException` (a device policy or profile
     *   restriction) is caught rather than propagated: the paste simply does
     *   not happen, and the frame loop survives.
     *
     * A URI-backed clip (a photo, file, or contact copied from another app)
     * still pastes as its human-readable text rather than silently refusing —
     * but resolving that text is `ClipData.Item.coerceToText`'s synchronous
     * `ContentResolver` round-trip into the CLIP OWNER's own process, which can
     * block for as long as that app's `ContentProvider` takes to answer, or
     * hang outright against a frozen/ANRed source app. Every caller of this
     * method runs on the UI thread (the hardware `Ctrl+V` chord, the IME's own
     * paste action, and the per-frame paste-request drain), so this method
     * itself must never be the one to make that call:
     *
     * * When the item already carries a `CharSequence` — `item.text`, the
     *   overwhelmingly common case, including every clip this view itself
     *   writes ([writeClipboardText] always uses `ClipData.newPlainText`) —
     *   it is returned directly, synchronously, in this same pass. A paste
     *   that can answer now has to land now: [dispatchEditCommand]'s
     *   synchronous [pollImeAfterDispatch] afterwards is what keeps the mirror
     *   `Editable` in step, and that only runs for a same-pass answer.
     * * When the item has no text and no `Uri` either (HTML-only, or an
     *   `Intent`-only clip), `coerceToText` degrades to `Html.fromHtml` or
     *   `Intent.toUri` — no `ContentResolver` call — so it stays synchronous
     *   here too.
     * * Only when the item has no text and does have a `Uri` is the
     *   potentially-blocking half reached, and it is handed off to
     *   [readClipboardTextAsync] to run off this thread instead. This method
     *   returns null for that pass; [readClipboardTextAsync] dispatches the
     *   paste itself once (and if) the text arrives — see its doc.
     */
    private fun readClipboardText(): String? {
        return try {
            if (!clipboard.hasPrimaryClip()) {
                return null
            }
            val clip = clipboard.primaryClip
            if (clip == null || clip.itemCount == 0) {
                return null
            }
            val item = clip.getItemAt(0) ?: return null
            val text = item.text
            if (text != null) {
                return text.toString()
            }
            if (item.uri == null) {
                // No direct text and nothing to resolve through a
                // `ContentResolver`: whatever `coerceToText` produces (HTML,
                // an `Intent`'s URI, or `""`) is cheap and synchronous.
                return item.coerceToText(context)?.toString()
            }
            // URI-backed with no direct text: `coerceToText` may block on a
            // `ContentResolver` round-trip into another app's process — never
            // call it here. Hand the item to the background resolver and
            // answer nothing for this pass.
            readClipboardTextAsync(item)
            null
        } catch (e: SecurityException) {
            Log.w(TAG, "clipboard read refused", e)
            null
        } catch (e: RuntimeException) {
            Log.w(TAG, "clipboard read failed", e)
            null
        }
    }

    /**
     * Resolve a URI-backed clip item's text off the UI thread and dispatch
     * the paste once (and if) it arrives — the half of [readClipboardText]
     * that can block, moved off the thread every caller of this method runs
     * on (see that doc comment for why).
     *
     * Runs `item.coerceToText(context)` on [clipboardWorker]'s single
     * background thread — never one thread per paste — then hops back to the
     * UI thread via [mainHandler] to actually dispatch.
     *
     * ONE RESOLUTION IS OUTSTANDING AT A TIME, and an ask raised while one is
     * still running meets [pendingPaste], which is both the record of who is
     * being answered and the gate on submitting. That thread is the reason:
     * a second submit would sit in the executor's queue behind a
     * `coerceToText` parked in the clip owner's process, so it could not
     * start — and so could not answer inside its own deadline — until that
     * provider returned. Such an ask instead re-points the outstanding read at
     * itself, replacing the session to answer and re-stamping the deadline
     * from its own press.
     *
     * Re-pointing, rather than keeping the first asker on record, is the only
     * choice that can deliver anything when the two asks differ. They differ
     * only by the focus session having moved between them — both read it from
     * the same [nativeFocusEpoch] — and the arrival check below requires the
     * recorded session to be the live one, so an answer still addressed to the
     * earlier ask could no longer land anywhere, while the session that just
     * asked would be left with nothing. When the two share a session,
     * re-pointing moves only the deadline. It cannot misdeliver either: every
     * value written is a session that asked for a paste, and the arrival check
     * still has to find it live.
     *
     * What re-pointing does cost is that the later ask is answered with the
     * item the outstanding read captured, so a clip replaced during the wait
     * pastes the one that was on the clipboard when the first press asked.
     *
     * On arrival the answer must still belong where it was asked for, and
     * FOUR things are checked, because the framework routes
     * `EditCommand::Paste` down whatever focus path is live at dispatch time
     * and the command itself carries no identity:
     *
     * * [clipboardResolutionEpoch] is unmoved — the view did not tear down
     *   ([shutdownClipboardExecutor] is its only writer).
     * * `handle` is still live.
     * * The framework's focus session is still the one on record as having
     *   asked ([nativeFocusEpoch]). This is the one that stops a resolved
     *   paste landing in a DIFFERENT field: [imeActive] is a single view-wide
     *   flag that only toggles on the active/inactive edge, so a move from one
     *   field to another never clears it and cannot be used for this.
     * * The text is non-empty.
     *
     * Any of those failing DROPS the paste silently: a paste landing in a
     * field the user has since moved away from is worse than one that never
     * lands. A paste dropped here can be asked for again — [pendingPaste] is
     * released before these checks run, and the read it pointed at has
     * returned by then, so the next ask submits a read of its own.
     *
     * The session check is an identity, not a proxy, and that decides what it
     * does NOT drop. Editing, moving the caret, or having the field reflowed
     * or resized under you while the provider is still answering all leave the
     * session where it was, so the paste still lands — in the field that asked
     * for it, at whatever the caret has since become, which is where a paste
     * belongs. What moves the session is a focus claim the framework honoured
     * or a session release: switching fields, dismissing the keyboard, tapping
     * away — and a re-press inside the same field, which claims again and is
     * therefore treated as a new session (conservative in the safe direction).
     * A re-press that is itself another paste re-points this resolution at the
     * session it just created, so what that conservatism actually discards is
     * a pending paste overtaken by a re-claim that asks for nothing to replace
     * it. A touch scroll is a press first, so it is judged as one: it
     * re-claims if it started in a field and blurs if it started on nothing
     * focusable.
     *
     * The wait is also BOUNDED. `coerceToText` returns when the clip's owning
     * app decides to answer — or never — so a deadline is stamped at request
     * time, re-stamped by a later ask folding in, and an answer arriving past
     * the one then on record is dropped. `shutdownNow()` cannot interrupt a
     * thread already blocked inside another process's `ContentProvider`, so
     * the deadline and the epoch are what actually stop a late answer from
     * being delivered, and the gate is what stops the next ask from queueing
     * behind the thread still parked in that call.
     *
     * What none of that buys is a read that starts over while the first is
     * still parked: there is one resolver thread, and it is unreachable until
     * the provider returns or a teardown ([shutdownClipboardExecutor])
     * discards it. Until then, asking again is answered by the read already
     * out rather than by one of its own.
     *
     * When it does land, it calls the exact same
     * `nativeEditCommand`/[pollImeAfterDispatch] pair the synchronous fast
     * path in [dispatchEditCommand] uses.
     */
    private fun readClipboardTextAsync(item: ClipData.Item) {
        val epoch = clipboardResolutionEpoch
        // Snapshot the session this paste was asked for, and the point past
        // which its answer is no longer wanted. Both are read here, on the UI
        // thread, while the asking press is still the current truth.
        val requestedInSession = if (handle != 0L) nativeFocusEpoch(handle) else 0L
        val deadlineUptimeMillis = SystemClock.uptimeMillis() + CLIPBOARD_RESOLUTION_TIMEOUT_MS
        // `0` means one thing only — no live native handle — because no live
        // session is ever numbered `0` (see [nativeFocusEpoch]). So this is an
        // ordinary "nothing to paste into" bail rather than a sentinel repair,
        // and the arrival comparison below reads a dead handle's `0` as "not
        // the session that asked" on its own terms, with nothing here to
        // arrange it.
        if (requestedInSession == 0L) {
            return
        }
        // Record this ask BEFORE the gate is consulted: an ask that folds into
        // a resolution already under way is still an ask, and still names the
        // session to answer and the point past which it stops wanting one.
        val outstanding = pendingPaste != null
        pendingPaste = PendingPaste(requestedInSession, deadlineUptimeMillis)
        if (outstanding) {
            Log.d(
                TAG,
                "a clipboard resolution is already outstanding; folding this paste request " +
                    "into it rather than queueing behind it",
            )
            return
        }
        try {
            clipboardWorker().execute {
                val text = try {
                    item.coerceToText(context)?.toString()
                } catch (e: SecurityException) {
                    Log.w(TAG, "clipboard read refused", e)
                    null
                } catch (e: RuntimeException) {
                    Log.w(TAG, "clipboard read failed", e)
                    null
                }
                mainHandler.post {
                    // Checked before the record is touched: a moved epoch means
                    // a teardown already discarded this resolver AND the record
                    // it was working for, so anything in [pendingPaste] now
                    // belongs to a later ask on a newer resolver — not this
                    // answer's to read, and not this answer's to clear.
                    if (epoch != clipboardResolutionEpoch) {
                        return@post
                    }
                    // Taking the record frees the resolver for the next ask,
                    // and is done before the checks below because those decide
                    // whether the ANSWER is still wanted, not whether the read
                    // is still running: `coerceToText` returned before this
                    // post was made. A record already taken leaves nothing to
                    // answer.
                    val pending = pendingPaste ?: return@post
                    pendingPaste = null
                    if (handle == 0L || text.isNullOrEmpty()) {
                        return@post
                    }
                    if (SystemClock.uptimeMillis() > pending.deadlineUptimeMillis) {
                        Log.w(TAG, "clipboard read answered too late; dropping the paste")
                        return@post
                    }
                    // The session must be the one that asked. `imeActive` cannot
                    // answer this: it is view-wide and does not toggle when focus
                    // moves from one field to another.
                    if (nativeFocusEpoch(handle) != pending.session) {
                        return@post
                    }
                    nativeEditCommand(handle, EDIT_COMMAND_PASTE, text)
                    pollImeAfterDispatch()
                }
            }
        } catch (e: RejectedExecutionException) {
            // The executor was torn down between the epoch snapshot above and
            // this submit (the view is tearing down right now) — the
            // resolution simply does not happen. Release the record this call
            // just wrote: no read is outstanding for it, and a record left
            // behind would fold every later ask into a resolution that was
            // never submitted.
            pendingPaste = null
            Log.w(TAG, "clipboard read dropped: view is tearing down", e)
        }
    }

    /**
     * Lazily create (or reuse) the single background thread [readClipboardTextAsync]
     * runs on. Never spawned per paste: the same executor answers every
     * URI-backed paste for as long as the view stays resumed, and
     * [shutdownClipboardExecutor] tears it down (and this getter re-creates
     * it on the next ask) at every point a live handle stops being
     * trustworthy.
     *
     * One thread is enough because [pendingPaste] gates the submit: at most
     * one resolution is handed to this executor at a time, so its queue holds
     * a task only while the one before it is on its way out, never while one
     * is parked inside `coerceToText`. Re-creating rather than reusing a
     * shut-down executor is what keeps that true across a teardown — the
     * thread parked in a provider call belongs to the executor
     * [shutdownClipboardExecutor] dropped, and cannot be handed the next ask.
     */
    private fun clipboardWorker(): ExecutorService {
        var executor = clipboardExecutor
        if (executor == null || executor.isShutdown) {
            executor = Executors.newSingleThreadExecutor { runnable ->
                Thread(runnable, "frust-clipboard").apply { isDaemon = true }
            }
            clipboardExecutor = executor
        }
        return executor
    }

    /**
     * Stop the background clipboard-coercion thread (if one was ever created)
     * and bump [clipboardResolutionEpoch] so a resolution that finished on
     * that thread just as the view tore down is dropped on arrival instead of
     * dispatching into a view nobody should still be pasting into. Idempotent
     * — safe to call from every teardown path ([surfaceDestroyed], [onPause],
     * [onDestroy]) whether or not a resolution was ever started.
     *
     * `shutdownNow()` rather than `shutdown()`: the one task this executor can
     * be running is blocked inside another app's `ContentProvider` query
     * ([readClipboardTextAsync]), which a graceful `shutdown()` would wait
     * out — exactly the UI-thread stall this whole split exists to avoid,
     * only now on a thread nothing is joining. `shutdownNow()` interrupts it
     * and returns immediately; the epoch bump is what actually stops a late
     * answer from being delivered even on a provider call that does not
     * honour the interrupt.
     *
     * [pendingPaste] is released for the same reason and in the same breath:
     * the resolution it records is no longer one this view is waiting for, and
     * a record left behind would fold every later ask into a resolution whose
     * answer the epoch bump has already condemned — a paste dead for the rest
     * of this view's life, silently, since the answer that would otherwise
     * release the record returns early on the epoch check.
     */
    private fun shutdownClipboardExecutor() {
        clipboardResolutionEpoch++
        pendingPaste = null
        clipboardExecutor?.shutdownNow()
        clipboardExecutor = null
    }

    /**
     * Per-frame poll of the process-wide system-UI override slot
     * (`frust::set_system_ui_mode`) — decodes
     * `nativeSystemUiState`'s packed `(generation, mode)` `u64` and hands a
     * decoded [SystemUiMode] to [onSystemUiModeChanged] only when the
     * generation has advanced since the last poll (mirrors
     * [pollImeAfterDispatch]'s per-frame shape: a cheap JNI long read, the
     * proven idiom in this exact callback). Generation `0` (never called)
     * applies nothing — platform defaults stand until the app calls the API.
     */
    private fun pollSystemUiState() {
        val encoded = nativeSystemUiState(handle)
        val generation = encoded ushr 8
        if (generation == lastSystemUiGeneration) return
        lastSystemUiGeneration = generation
        if (generation == 0L) return
        onSystemUiModeChanged?.invoke(decodeSystemUiMode(encoded and 0xFFL))
    }

    /**
     * Parse `nativeImeState`'s JSON, or `null` when it is absent or malformed.
     * The hint flags parse fail-closed (see [wireFlag]): an unclassified state
     * must become stricter, never looser.
     */
    private fun parseImeState(json: String?): ImeWireState? {
        if (json == null) return null
        return try {
            val obj = JSONObject(json)
            ImeWireState(
                active = obj.optBoolean("active", false),
                text = obj.optString("text", ""),
                selBase = obj.optInt("selBase", -1),
                selExt = obj.optInt("selExt", -1),
                compBase = obj.optInt("compBase", -1),
                compExt = obj.optInt("compExt", -1),
                // Fail closed, as the Swift bridge does: a missing or
                // non-boolean `secret` reads as true and every other missing
                // flag as false, so an unclassified state lands stricter.
                hints = ImeWireHints(
                    secret = wireFlag(obj, "secret", missing = true),
                    autocorrect = wireFlag(obj, "autocorrect", missing = false),
                    suggestions = wireFlag(obj, "suggestions", missing = false),
                    learning = wireFlag(obj, "learning", missing = false),
                    smartPunctuation = wireFlag(obj, "smartPunctuation", missing = false),
                    autocapitalize = wireFlag(obj, "autocapitalize", missing = false),
                    emptyBackspace = wireFlag(obj, "emptyBackspace", missing = false),
                    passwordAutofill = wireFlag(obj, "passwordAutofill", missing = false),
                ),
                suppressSoftKeyboard = obj.optBoolean("suppressSoftKeyboard", false),
                keyboardType = obj.optString("keyboardType", KEYBOARD_TYPE_TEXT),
                hostedSurface = obj.optLong("hostedSurface", NO_HOSTED_SURFACE),
            )
        } catch (e: JSONException) {
            null
        }
    }

    /**
     * One hint flag off the IME-state JSON: the value when it is a real JSON
     * boolean, [missing] otherwise (absent, null, a string or a number), with
     * no `optBoolean` string coercion.
     */
    private fun wireFlag(obj: JSONObject, name: String, missing: Boolean): Boolean =
        obj.opt(name) as? Boolean ?: missing

    /**
     * The eight keyboard-behaviour booleans `nativeImeState` carries.
     * [DEFAULT] is `frust_core::event::ImeHints::DEFAULT` (assistance on, not
     * secret, no empty-field Backspace), used only before any state has
     * arrived, when no field is focused. A parsed state never falls back to
     * it: [parseImeState] reads a missing flag fail-closed, so an unclassified
     * state becomes stricter, never looser.
     */
    private data class ImeWireHints(
        val secret: Boolean,
        val autocorrect: Boolean,
        val suggestions: Boolean,
        val learning: Boolean,
        val smartPunctuation: Boolean,
        val autocapitalize: Boolean,
        val emptyBackspace: Boolean,
        val passwordAutofill: Boolean,
    ) {
        companion object {
            val DEFAULT = ImeWireHints(
                secret = false,
                autocorrect = true,
                suggestions = true,
                learning = true,
                smartPunctuation = true,
                autocapitalize = true,
                emptyBackspace = false,
                passwordAutofill = true,
            )
        }
    }

    /** A plain snapshot of the editing state exchanged with the Rust seam. */
    private data class ImeWireState(
        val active: Boolean,
        val text: String,
        val selBase: Int,
        val selExt: Int,
        val compBase: Int,
        val compExt: Int,
        /**
         * The wire hint flags `nativeImeState` encodes from
         * `frust_core::event::ImeHints`. Drives [applyImeHints]'s
         * `EditorInfo`/`InputType` mapping and [pollImeAfterDispatch]'s
         * hints-change restart.
         */
        val hints: ImeWireHints,
        /**
         * The wire `"suppressSoftKeyboard"` flag `nativeImeState` encodes from
         * `frust_core::event::ImeState::suppress_soft_keyboard`. A read-only
         * field that is still focusable and copyable sets this so
         * [pollImeAfterDispatch] keeps the `InputConnection` alive (copy needs
         * it) without ever calling `showSoftInput` — there is nothing for the
         * user to type into such a field.
         */
        val suppressSoftKeyboard: Boolean,
        /**
         * The wire `"keyboardType"` string `nativeImeState` encodes from
         * `frust_core::event::KeyboardType`. Drives [applyImeKeyboardType]'s
         * `inputType` mapping and [pollImeAfterDispatch]'s restart when it
         * changes under a focused field.
         */
        val keyboardType: String,
        /**
         * The wire `"hostedSurface"` number: the hosted surface the focused
         * field is inside, [NO_HOSTED_SURFACE] for a field on this surface (the
         * key is absent then). Picks [imeEditor] in [pollImeAfterDispatch].
         */
        val hostedSurface: Long = NO_HOSTED_SURFACE,
    )

    /** Armed on the first native frame from [nativePerfTrace]; gates the poll timers. */
    private var perfJni = false
    private var perfJniProbed = false
    private var perfTicks = 0
    private var perfSyncNanos = 0L
    private var perfPollNanos = 0L
    private var perfTimerNanos = 0L

    override fun doFrame(frameTimeNanos: Long) {
        if (!running) {
            return
        }
        // `onResume` starts this loop before the surface exists, so the first
        // frames run with `handle == 0` (the native side isn't created until
        // `surfaceCreated`). Keep re-posting regardless — only skip the native
        // frame call itself while there's no handle — otherwise the loop would
        // terminate before `surfaceCreated` ever ran and nothing would render.
        // Once the surface is lost the handle stays valid and the native frame
        // is a cheap no-op, so re-posting is always correct while `running`.
        if (handle != 0L) {
            if (!perfJniProbed) {
                perfJniProbed = true
                perfJni = nativePerfTrace()
                if (perfJni) {
                    val a = System.nanoTime()
                    val b = System.nanoTime()
                    perfTimerNanos = b - a
                }
            }
            // Platform-view scroll sync: hand the native side
            // this tick's frame-timeline sample BEFORE `nativeOnFrame`, which is
            // where the scroll-sync tail advances. Inert (one `Long` field
            // compare) unless a native sibling is actually on screen.
            sampleFrameTimeline()
            // A `false` return is a FATAL, unrecoverable render-thread failure
            // (first-surface install could not succeed) — stop the loop rather
            // than drive doomed frames against a permanent black screen. This is
            // the Android counterpart to iOS's `initFailed` displayLink
            // invalidation; a new branch beside the `handle == 0L` guard above.
            if (!nativeOnFrame(handle, frameTimeNanos)) {
                running = false
                return
            }
            if (perfJni) {
                runTimedPolls()
            } else {
                runPolls()
            }
        }
        Choreographer.getInstance().postFrameCallback(this)
    }

    private fun runPolls() {
        val sync = nativeFrameSync(handle)
        pollsDue(sync)
    }

    /**
     * The per-frame polls, each made only when [sync] (the word `nativeFrameSync`
     * returned for this tick) says it has something to report. Order is the
     * order the polls always ran in: the IME reconcile first so a paste
     * dispatched by the clipboard drain still sees the mirror it settled.
     */
    private fun pollsDue(sync: Long) {
        // Per-frame IME reconcile: pick up caret moves, field switches, and
        // submit-clears that no InputConnection callback originated.
        // `pollImeAfterDispatch` reconciles the live mirror to the focused
        // field's published state; a no-op when they already match, so normal
        // typing never triggers a spurious restart. The native side reports
        // the bit when the published state moved or an IME-side input arrived.
        if (sync and FRAME_SYNC_IME_CHANGED != 0L) {
            pollImeAfterDispatch()
        }
        // Clipboard drain: the framework's copy/paste intent is a one-shot
        // edge held natively until these calls take it, so a frame that skips
        // them for a clear bit loses nothing.
        if (sync and (FRAME_SYNC_CLIPBOARD_WRITE or FRAME_SYNC_PASTE_REQUEST) != 0L) {
            syncClipboard(sync)
        }
        // System-UI override and app brightness: applied only on an actual
        // change, which is exactly what the bits report (a runtime
        // `frust::set_app_theme`/`clear_app_theme` flips the brightness bit, and
        // so does a `frust::set_status_bar_style` that changes the icons).
        if (sync and FRAME_SYNC_SYSTEM_UI_CHANGED != 0L) {
            pollSystemUiState()
        }
        if (sync and FRAME_SYNC_DARK_CHANGED != 0L) {
            pollAppBrightness()
        }
        // Platform-view command poll: not gated by the sync word. Its native
        // peek acknowledges the previous batch and records the poll for the
        // scroll-sync tail, so it keeps its own per-frame call; a null return
        // keeps a no-change frame allocation-free.
        platformViewHost?.let { host ->
            val commands = nativePlatformViewCommands(handle, host.ackedGeneration)
            if (commands != null) {
                host.applyCommands(commands)
            }
        }
    }

    /**
     * [runPolls] with the sync crossing and the polls timed, for the
     * `frust-perf jni` line: one line per [PERF_JNI_WINDOW] ticks carrying
     * the mean per-frame cost in microseconds. Only reached when [perfJni]
     * armed it.
     */
    private fun runTimedPolls() {
        val t0 = System.nanoTime()
        val sync = nativeFrameSync(handle)
        val t1 = System.nanoTime()
        pollsDue(sync)
        val t2 = System.nanoTime()
        perfSyncNanos += t1 - t0
        perfPollNanos += t2 - t1
        perfTicks++
        if (perfTicks >= PERF_JNI_WINDOW) {
            val n = perfTicks * 1000L
            Log.i(
                "frust",
                "frust-perf jni ticks=$perfTicks sum_us=${(perfSyncNanos + perfPollNanos) / n} " +
                    "sync_us=${perfSyncNanos / n} polls_us=${perfPollNanos / n} " +
                    "timer_overhead_ns=$perfTimerNanos",
            )
            perfSyncNanos = 0L
            perfPollNanos = 0L
            perfTicks = 0
        }
    }

    /**
     * Push this tick's frame-timeline sample to the native scroll-sync tail and
     * arm the next one.
     *
     * Sampling is **scoped to frames that actually host a native sibling**: the
     * tail exists only to align a hosted view's geometry with the Frust content
     * behind it, so an app with no platform view — the overwhelming majority —
     * posts no vsync callback and makes no extra JNI call beyond the single
     * `0`-valued push that stands the tail down when the last slot goes away.
     *
     * Below API 33 ([frameTimelineCallback] `== null`) there is no timeline to
     * read and the native side stays gate-only, which measured strictly ahead
     * of the ungated behaviour on every device tested.
     */
    private fun sampleFrameTimeline() {
        val sampling = frameTimelineCallback != null && platformViewHost?.hasHostedViews == true
        if (!sampling) {
            // Stand the tail down exactly once when sampling stops (the last
            // hosted view was disposed, or this app never had one): a stale
            // delta must not keep deriving a hold for geometry nobody is
            // showing.
            if (expectedPresentDeltaNanos != 0L) {
                expectedPresentDeltaNanos = 0L
                nativeSetFrameTimeline(handle, 0L)
            }
            return
        }
        nativeSetFrameTimeline(handle, expectedPresentDeltaNanos)
        if (Build.VERSION.SDK_INT >= 33) {
            Choreographer.getInstance().postVsyncCallback(frameTimelineCallback!!)
        }
    }

    /** Called by `FrustActivity.onStart` — feeds the lifecycle state machine. */
    fun onStart() {
        activityStarted = true
        if (handle != 0L) {
            nativeOnStart(handle)
        }
    }

    /** Called by `FrustActivity.onStop` — feeds the lifecycle state machine. */
    fun onStop() {
        activityStarted = false
        // `nativeOnStop` releases every held key on the framework side.
        clearKeyBookkeeping()
        if (handle != 0L) {
            nativeOnStop(handle)
        }
    }

    /** Called by `FrustActivity.onTrimMemory`/`onLowMemory` — reports memory pressure. */
    fun onTrimMemory(level: Int) {
        if (handle != 0L) {
            nativeOnTrimMemory(handle, level)
        }
    }

    /**
     * Called by `FrustActivity.onWindowFocusChanged` — feeds the lifecycle
     * state machine, takes key focus when the window gains it and nothing else
     * holds it, and releases every held key when the window loses it.
     */
    fun onActivityWindowFocusChanged(hasFocus: Boolean) {
        if (handle != 0L) {
            nativeOnWindowFocusChanged(handle, hasFocus)
        }
        if (hasFocus) {
            ensureViewFocus()
        } else {
            cancelHeldKeys()
        }
    }

    /** Called by `MainActivity.onResume` — starts the Choreographer loop. */
    fun onResume() {
        running = true
        if (handle != 0L) {
            // Focus may have been gained before the handle existed; sync it first
            // (it does not push until the activity is started).
            nativeOnWindowFocusChanged(handle, hasWindowFocus())
            nativeOnResume(handle)
        }
        // Reduce motion: re-read on every foreground and (re)arm the observer.
        // The setting lives in Settings/Developer options, so the user is
        // necessarily out of this app while flipping it — this re-read, not the
        // observer, is the path that normally catches the change.
        registerReduceMotionObserver()
        pushReduceMotion()
        pushTextScale()
        Choreographer.getInstance().postFrameCallback(this)
    }

    /** Called by `MainActivity.onPause` — stops the Choreographer loop. */
    fun onPause() {
        running = false
        Choreographer.getInstance().removeFrameCallback(this)
        // Hold no resolver registration while backgrounded; [onResume] re-arms
        // it and re-reads the value that may have changed in between.
        unregisterReduceMotionObserver()
        // Same reasoning: hold no clipboard-coercion thread while backgrounded.
        // A fresh one is created lazily ([clipboardWorker]) the next time a
        // URI-backed paste is actually asked for after [onResume].
        shutdownClipboardExecutor()
        // `nativeOnPause` releases every held key on the framework side.
        clearKeyBookkeeping()
        if (handle != 0L) {
            nativeOnPause(handle)
        }
    }

    /** Called by `MainActivity.onDestroy` — releases the native handle. */
    fun onDestroy() {
        // Belt-and-suspenders: [onPause] normally precedes destruction, but a
        // ContentObserver outliving its view would keep calling into a dead
        // handle.
        unregisterReduceMotionObserver()
        // Same belt-and-suspenders reasoning: no clipboard-coercion thread may
        // outlive this view.
        shutdownClipboardExecutor()
        lastImeFocusHolderEpoch = null
        forgetMouseButtons()
        if (handle != 0L) {
            nativeOnDestroy(handle)
            handle = 0
        }
        lastFolds = emptyList()
        lastCutouts = emptyList()
        sentDisplayFeatures = null
        resetShortcutCache()
    }

    /**
     * A [BaseInputConnection] subclass over a mirror [Editable] (the Flutter
     * `InputConnectionAdaptor` model). `super` performs the composition mechanics
     * against [editable]; each override then [sync]s the whole editing state into
     * Rust and reconciles the state Rust returns back into the mirror + `IMM`.
     *
     * `fullEditor = true` so `BaseInputConnection` edits our own [getEditable]
     * rather than dispatching key events to the (non-existent) view text machinery.
     */
    private inner class FrustInputConnection(
        /** The view this connection edits through: this view or a hosted surface's ([imeEditor]). */
        private val target: View,
    ) : BaseInputConnection(target, true) {

        private val editable = SpannableStringBuilder()

        /** Nesting depth of `beginBatchEdit`/`endBatchEdit`; sync once at depth 0. */
        private var batchDepth = 0

        /**
         * The last state we pushed to Rust. Breaks the state-sync loop
         * (IMM update → IME reacts → apply → update …) by short-circuiting a
         * [sync] whose editable snapshot is unchanged (Flutter's batch-edit
         * final-state model).
         */
        private var lastPushed: ImeWireState? = null

        /** Key codes whose IME down [commitImeKey] typed; their release is consumed. */
        private val imeKeyDowns = HashSet<Int>()

        override fun getEditable(): Editable = editable

        /** Initialise the mirror from a Rust-published state (fresh connection). */
        fun seed(state: ImeWireState?) {
            editable.clear()
            lastPushed = null
            if (state == null) return
            editable.append(state.text)
            val len = editable.length
            val selStart = state.selBase.coerceIn(0, len)
            val selEnd = state.selExt.coerceIn(0, len)
            if (state.selBase >= 0 && state.selExt >= 0) {
                Selection.setSelection(editable, selStart, selEnd)
            }
        }

        /**
         * Forget the composing region on the live editable and the push
         * dedup snapshot, without a sync: the focused field changed under
         * this connection and the composition belonged to the previous one.
         */
        fun dropComposition() {
            removeComposingSpans(editable)
            lastPushed = null
        }

        /**
         * Reconcile the mirror to a Rust-published state the IME did not
         * originate: a tap that moved the caret (selection-only), or a whole-field
         * text change from a field switch / submit-clear. Compares against the
         * LIVE editable (not `lastKnownState`) so a pre-advanced snapshot cannot
         * hide a divergence. Selection-only changes move the IMM cursor without a
         * `restartInput` (which would drop any active composition).
         */
        fun reconcileTo(state: ImeWireState) {
            val curText = editable.toString()
            val curStart = Selection.getSelectionStart(editable)
            val curEnd = Selection.getSelectionEnd(editable)
            if (curText != state.text) {
                seed(state)
                imm.updateSelection(target, state.selBase, state.selExt, state.compBase, state.compExt)
                imm.restartInput(target)
            } else if (curStart != state.selBase || curEnd != state.selExt) {
                val len = editable.length
                if (state.selBase in 0..len && state.selExt in 0..len) {
                    Selection.setSelection(editable, state.selBase, state.selExt)
                }
                imm.updateSelection(target, state.selBase, state.selExt, state.compBase, state.compExt)
                // A later identical `sync()` must not short-circuit on a stale snapshot.
                lastPushed = null
            }
        }

        override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
            val handled = super.commitText(text, newCursorPosition)
            sync()
            return handled
        }

        override fun setComposingText(text: CharSequence?, newCursorPosition: Int): Boolean {
            val handled = super.setComposingText(text, newCursorPosition)
            sync()
            return handled
        }

        override fun setComposingRegion(start: Int, end: Int): Boolean {
            val handled = super.setComposingRegion(start, end)
            sync()
            return handled
        }

        override fun finishComposingText(): Boolean {
            val handled = super.finishComposingText()
            sync()
            return handled
        }

        /**
         * End the keyboard app's composition for a hardware key it passed
         * through ([leftKeyInField]): [finishComposingText], then push the
         * mirror even inside an open batch edit, as [reportSoftBackspace]
         * does, so the field knows its composition ended before the key
         * reaches it. The push tells the keyboard app it ended too.
         */
        fun finishComposingForKey() {
            finishComposingText()
            pushMirror()
        }

        override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
            val nothingToDelete = beforeLength > 0 && afterLength == 0 && caretAtStart()
            val handled = super.deleteSurroundingText(beforeLength, afterLength)
            sync()
            if (nothingToDelete) {
                reportSoftBackspace()
            }
            return handled
        }

        override fun deleteSurroundingTextInCodePoints(
            beforeLength: Int,
            afterLength: Int,
        ): Boolean {
            val nothingToDelete = beforeLength > 0 && afterLength == 0 && caretAtStart()
            val handled = super.deleteSurroundingTextInCodePoints(beforeLength, afterLength)
            sync()
            if (nothingToDelete) {
                reportSoftBackspace()
            }
            return handled
        }

        override fun setSelection(start: Int, end: Int): Boolean {
            val handled = super.setSelection(start, end)
            sync()
            return handled
        }

        override fun sendKeyEvent(event: KeyEvent): Boolean {
            // `BaseInputConnection.sendKeyEvent` does NOT edit the mirror for
            // KEYCODE_DEL/FORWARD_DEL — it only dispatches the key to the view.
            // Many soft keyboards (e.g. Gboard) deliver backspace this way rather
            // than via `deleteSurroundingText`, so perform the edit on the mirror
            // ourselves (at its current selection), then let `sync()` push it.
            if (event.action == KeyEvent.ACTION_DOWN &&
                (event.keyCode == KeyEvent.KEYCODE_DEL ||
                    event.keyCode == KeyEvent.KEYCODE_FORWARD_DEL)
            ) {
                val nothingToDelete = event.keyCode == KeyEvent.KEYCODE_DEL && caretAtStart()
                deleteAtSelection(event.keyCode == KeyEvent.KEYCODE_FORWARD_DEL)
                if (nothingToDelete) {
                    reportSoftBackspace()
                }
                return true
            }
            // The release of a soft delete: its down was consumed above, so the
            // up must not reach the view as a lone hardware release.
            if (event.action == KeyEvent.ACTION_UP &&
                (event.keyCode == KeyEvent.KEYCODE_DEL ||
                    event.keyCode == KeyEvent.KEYCODE_FORWARD_DEL)
            ) {
                return true
            }
            if (commitImeKey(event)) {
                return true
            }
            // Other keys (hardware ENTER/etc.): let `super` dispatch, then sync.
            val handled = super.sendKeyEvent(event)
            if (event.action == KeyEvent.ACTION_DOWN) {
                sync()
            }
            return handled
        }

        /**
         * Type a printable key the IME sent as a key event (LatinIME's number
         * pad sends digits this way) straight into this connection's mirror,
         * and consume its release. Returns whether the event was taken.
         *
         * `super.sendKeyEvent` only posts the key to the view, so it would
         * reach [onKeyDown] later, often while the IME's batch edit is still
         * open: the text fallback's commit then waits in the mirror for the
         * IME's `endBatchEdit`, and a poll in between sees the mirror ahead of
         * the field, reseeds it (dropping the character) and restarts input.
         * Committing here keeps the edit inside the IME's batch, synced at its
         * end. The key never reaches the view, so it is inserted exactly once.
         * Keys that do not come through the IME (a hardware keyboard, an
         * injected key) still take [onKeyDown] and its text fallback.
         *
         * Taken: a down with no Ctrl, Alt or Meta whose character is printable
         * and not a dead key, other than Enter (offered to the tree), while
         * this is the live connection. Like [commitHardwareText], it ends a
         * composition the IME holds first.
         */
        private fun commitImeKey(event: KeyEvent): Boolean {
            if (event.action == KeyEvent.ACTION_UP) {
                return imeKeyDowns.remove(event.keyCode)
            }
            if (event.action != KeyEvent.ACTION_DOWN ||
                handle == 0L ||
                activeConnection !== this ||
                event.keyCode == KeyEvent.KEYCODE_ENTER ||
                event.keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER ||
                event.isCtrlPressed ||
                event.isAltPressed ||
                event.isMetaPressed
            ) {
                return false
            }
            val unicodeChar = plainCodePoint(event.unicodeChar)
            if (unicodeChar < 0x20 || unicodeChar == 0x7f) {
                return false
            }
            imeKeyDowns.add(event.keyCode)
            removeComposingSpans(editable)
            super.commitText(String(Character.toChars(unicodeChar)), 1)
            sync()
            traceKey("ime", "ime-key-commit", event, KEY_VERDICT_NOT_OFFERED)
            return true
        }

        /**
         * Whether the mirror has no selection, its caret is at 0 and it holds
         * no non-empty composing span. A delete with a composing region at the
         * caret edits that composition, so it is never reported as a Backspace
         * with nothing to delete (the iOS rule: no marked text). A zero-length
         * or stale span (start set, end not past it) holds nothing to edit and
         * does not suppress the report.
         */
        private fun caretAtStart(): Boolean {
            val compStart = getComposingSpanStart(editable)
            val compEnd = getComposingSpanEnd(editable)
            val composing = compStart >= 0 && compEnd > compStart
            return Selection.getSelectionStart(editable) == 0 &&
                Selection.getSelectionEnd(editable) == 0 &&
                !composing
        }

        /**
         * Tell Rust a soft Backspace had nothing to delete; it delivers the
         * press and release itself. Called once per soft backspace, never for
         * forward delete or a physical keyboard.
         */
        private fun reportSoftBackspace() {
            if (handle != 0L) {
                // Order: the IME's earlier edits, then the key, then the
                // reconcile. Inside an IME batch edit (LatinIME and Gboard wrap
                // KEYCODE_DEL in one) `sync()` has held back whatever the IME
                // did earlier in the batch, such as the `finishComposingText()`
                // LatinIME sends before the key. Push that pending mirror now,
                // bypassing the batch gate, so the key reaches a field that
                // already knows its composition ended. `pushMirror` dedups
                // against `lastPushed`, so an already-synced mirror sends nothing.
                pushMirror()
                nativeOnSoftBackspace(handle)
                // The key ran to completion inside that call, and its handler
                // may have moved focus or changed the field. Reconcile the
                // mirror to what Rust now publishes, as every other dispatch
                // does, then record the reconciled mirror as already pushed.
                // The `sync()` in `endBatchEdit` runs after this report, and
                // `lastPushed` is null on a fresh connection and after a
                // selection-only reconcile: without the record that sync would
                // push the pre-key mirror through the focus-routed
                // `nativeImeApply` and overwrite the field that now has focus.
                // No pre-key mirror is ever pushed after the key: the only push
                // here precedes it. A later edit by the IME changes the
                // snapshot and still pushes.
                pollImeAfterDispatch()
                lastPushed = mirrorSnapshot()
            }
        }

        /**
         * Delete the mirror's selection, or with none the character before the
         * caret ([forward]: after it), then [sync]. Shared by [sendKeyEvent]'s
         * delete keys and [onKeyDown]'s hardware fallback.
         *
         * [endComposition] is set by the hardware fallback: the IME passed that
         * key through without editing, so a composing span it holds does not
         * describe this edit and is dropped first. The IME's own delete keeps
         * its span.
         */
        fun deleteAtSelection(forward: Boolean, endComposition: Boolean = false) {
            if (endComposition) {
                removeComposingSpans(editable)
            }
            val selStart = Selection.getSelectionStart(editable)
            val selEnd = Selection.getSelectionEnd(editable)
            val lo = minOf(selStart, selEnd)
            val hi = maxOf(selStart, selEnd)
            if (lo != hi) {
                editable.delete(lo, hi)
            } else if (!forward && lo > 0) {
                editable.delete(lo - 1, lo)
            } else if (forward && lo < editable.length) {
                editable.delete(lo, lo + 1)
            }
            sync()
        }

        /**
         * Commit [text] a hardware key typed that the IME let through, at the
         * mirror's selection, then [sync] it to the focused field.
         *
         * The key never went through the IME, so any composing region the IME
         * holds (LatinIME sets one around the word under the caret after a
         * selection update) does not describe this edit, and `commitText`
         * would replace it. End the composition on the mirror first; [sync]
         * then reports no candidates range to the IME, which ends its own.
         */
        fun commitHardwareText(text: String) {
            removeComposingSpans(editable)
            super.commitText(text, 1)
            sync()
        }

        /**
         * Answer the IME's own clipboard affordances — the paste/copy/cut/
         * select-all actions a soft keyboard raises (Gboard's clipboard chip,
         * a keyboard's own edit strip, an accessibility service) — by decoding
         * the `android.R.id.*` action into a framework edit command.
         *
         * This is the route that matters on Android: an IME sends
         * `performContextMenuAction` rather than typing the clipboard's
         * contents, and `BaseInputConnection`'s default implementation only
         * knows how to act on a real `TextView`, so without this override the
         * action would reach the mirror [Editable] and never the framework's
         * field.
         *
         * `pasteAsPlainText` is answered identically to `paste`: this side
         * coerces every clip to plain text on the way in
         * ([readClipboardText]), so the framework has no styled paste to strip.
         * Anything else (`startSelectingText`, `switchInputMethod`, a future
         * action) falls through to `super`, which keeps the mirror's own
         * behaviour rather than silently claiming an action we do not perform.
         */
        override fun performContextMenuAction(id: Int): Boolean {
            if (handle == 0L) {
                return super.performContextMenuAction(id)
            }
            val command = when (id) {
                android.R.id.paste, android.R.id.pasteAsPlainText -> EDIT_COMMAND_PASTE
                android.R.id.copy -> EDIT_COMMAND_COPY
                android.R.id.cut -> EDIT_COMMAND_CUT
                android.R.id.selectAll -> EDIT_COMMAND_SELECT_ALL
                else -> return super.performContextMenuAction(id)
            }
            dispatchEditCommand(command)
            return true
        }

        override fun beginBatchEdit(): Boolean {
            batchDepth++
            return super.beginBatchEdit()
        }

        override fun endBatchEdit(): Boolean {
            val handled = super.endBatchEdit()
            if (batchDepth > 0) {
                batchDepth--
            }
            if (batchDepth == 0) {
                sync()
            }
            return handled
        }

        /**
         * Forward an editor action (Gboard's Done key /
         * `EditorInfo.imeOptions = IME_ACTION_DONE`) to Rust as a submit, then
         * reconcile the mirror synchronously. Only the soft keyboard takes
         * this path; a hardware Enter goes to the tree as a key instead.
         *
         * The synchronous [pollImeAfterDispatch] call catches a focused widget
         * that republishes its IME surface *during this very event pass*
         * (`EventCtx::publish_ime_state`, "refreshed on every event" per
         * `RenderRoot::ime_state`'s doc) — the common case and the fix for the
         * gap this method used to leave open. Without it, the mirror [Editable]
         * kept the pre-submit text until some *other* IME callback happened to
         * fire and push it back to Rust (`sync()`) against an already-cleared
         * app-side baseline — a stale full-line resend of whatever was just
         * submitted, including a password.
         *
         * A *controlled* field's clear-on-submit is instead a signal write whose
         * new value only reaches the widget's own editable buffer (and therefore
         * its next `publish_ime_state`) on the *next rebuild* — the synchronous
         * poll above can still observe stale text in that case. That gap is
         * closed by `nativeImeAction`'s dirty mark: it makes the next
         * `nativeFrameSync` report the IME bit once even if the published state
         * did not move, and [doFrame]'s bit-0 gate then runs the poll on
         * whichever frame the rebuild lands.
         */
        override fun performEditorAction(actionCode: Int): Boolean {
            if (handle != 0L) {
                nativeImeAction(handle, actionCode)
                pollImeAfterDispatch()
            }
            return true
        }

        /**
         * The mirror's whole editing state, as [sync]'s dedup snapshot (and the
         * value [reportSoftBackspace] records as already pushed).
         *
         * `hints`/`suppressSoftKeyboard`/`keyboardType` are irrelevant to
         * this snapshot — it never compares against `lastKnownState`, only
         * against a prior snapshot — so fixed placeholders are correct here.
         */
        private fun mirrorSnapshot(): ImeWireState =
            ImeWireState(
                true,
                editable.toString(),
                Selection.getSelectionStart(editable),
                Selection.getSelectionEnd(editable),
                getComposingSpanStart(editable),
                getComposingSpanEnd(editable),
                ImeWireHints.DEFAULT,
                false,
                KEYBOARD_TYPE_TEXT,
            )

        /**
         * Push the whole mirror editing state to Rust, then reconcile the state
         * Rust returns back into the mirror and the `IMM`.
         *
         * No-op inside a batch edit (synced once at depth 0); otherwise
         * [pushMirror] does the push.
         */
        private fun sync() {
            if (batchDepth > 0 || handle == 0L) return
            pushMirror()
        }

        /**
         * [sync]'s push without its batch-depth gate. [sync] is the normal
         * caller; [reportSoftBackspace] alone calls it inside an open batch, to
         * deliver the IME's pending edits before the key.
         *
         * No-op when the state is unchanged since the last push (loop guard).
         * Otherwise it always calls `imm.updateSelection` — skipping it breaks
         * composition/prediction — and `imm.restartInput` when Rust replaced the
         * text wholesale.
         */
        private fun pushMirror() {
            if (handle == 0L) return
            // A superseded connection must never push. `restartInput` (a field
            // switch, a hint change, a wholesale reseed) makes this
            // instance stale the moment `onCreateInputConnection` installs its
            // successor, but the input manager still delivers one last
            // `finishComposingText()` to the PREVIOUS connection from inside
            // that restart — its own bypass of the inactive-connection check.
            // By then focus has already moved in Rust, and `nativeImeApply` is
            // focus-routed with no session identity, so this mirror's text
            // (the field the user just LEFT) would be written into the field
            // that now holds focus. Observed on a Pixel 5 with Gboard: type into
            // a password field, tap another field, re-tap the password field,
            // tap the other field again — its content became the password.
            // `super` has already applied the edit to this instance's own
            // mirror above the callers, which is harmless; only the push is
            // withheld. The live connection's own `sync()` is unaffected.
            if (activeConnection !== this) return

            val snapshot = mirrorSnapshot()
            if (snapshot == lastPushed) return
            lastPushed = snapshot

            val text = snapshot.text
            nativeImeApply(
                handle,
                text,
                snapshot.selBase,
                snapshot.selExt,
                snapshot.compBase,
                snapshot.compExt,
            )

            val state = parseImeState(nativeImeState(handle)) ?: return
            lastKnownState = state

            val wholesale = state.text != text
            if (wholesale) {
                // Rust replaced the text: rebuild the mirror to match.
                editable.replace(0, editable.length, state.text)
                // A later identical `sync()` must not short-circuit on a stale snapshot.
                lastPushed = null
            }
            val len = editable.length
            if (state.selBase in 0..len && state.selExt in 0..len) {
                Selection.setSelection(editable, state.selBase, state.selExt)
            }
            // Sync the IMM on every (state-changing) sync — `updateSelection`'s
            // last two args are the *candidates* (composing) range, not named
            // composing params (a common miscoding).
            imm.updateSelection(
                target,
                state.selBase,
                state.selExt,
                state.compBase,
                state.compExt,
            )
            if (wholesale) {
                imm.restartInput(target)
            }
        }
    }
}
