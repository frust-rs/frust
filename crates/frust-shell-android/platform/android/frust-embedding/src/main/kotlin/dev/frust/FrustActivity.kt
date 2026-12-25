package dev.frust

import android.content.ComponentCallbacks2
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.view.KeyEvent
import android.view.KeyboardShortcutGroup
import android.view.KeyboardShortcutInfo
import android.view.Menu
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.FrameLayout
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.content.ContextCompat
import androidx.core.util.Consumer
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.window.java.layout.WindowInfoTrackerCallbackAdapter
import androidx.window.layout.WindowInfoTracker
import androidx.window.layout.WindowLayoutInfo

/**
 * The Frust Android host activity — everything a
 * generated app's `MainActivity` used to carry inline, now framework-owned.
 * A generated `MainActivity` is `class MainActivity : FrustActivity()` and
 * nothing else; an app that needs more overrides one of the extension points
 * below rather than re-implementing the wiring.
 *
 * Hosts the Frust render surface inside a [FrameLayout] root — the surface
 * fills the root, and [FrustViewHost] adds any native sibling views
 * (platform-views feature) above or below it — and forwards the lifecycle
 * callbacks the Choreographer render loop needs. An app with no platform views
 * has an inert host (a single render-surface child, no native siblings) and
 * behaves exactly as before.
 *
 * **Extension points:** [nativeLibraryName], [translucentSurface],
 * [surfaceView], and [applySystemUiMode]. Every lifecycle override below is
 * `open` (Kotlin overrides are open unless marked `final` — do not mark any of
 * them `final`); a subclass overriding one MUST call through to `super`, since
 * this class owns the surface's lifecycle forwards.
 *
 * `ComponentActivity` (not plain `Activity`) is the base class purely for
 * [getOnBackPressedDispatcher] — see the back-press callback below; nothing
 * else about the activity's lifecycle behavior changes.
 *
 * Edge-to-edge: this activity owns it, not the manifest theme. [onCreate]
 * calls `androidx.activity.enableEdgeToEdge` right after `super.onCreate`,
 * then — on API < 35, where the platform does not yet force edge-to-edge —
 * adds `FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS` and clears the API 29+
 * status/nav-bar contrast scrim, so transparent bars and real window insets
 * arrive regardless of which theme the manifest names. The generated
 * manifest theme should be `@android:style/Theme.Material.NoActionBar`; a
 * still-legacy theme (missing `windowDrawsSystemBarBackgrounds`) keeps
 * working — the flag above covers it — but [onCreate] logs a warning naming
 * the manifest attribute to change. Either way the system bars stay
 * **visible** (`SystemUiMode.edgeToEdge` semantics — this is not a
 * bar-hiding fullscreen mode; [applySystemUiMode]'s arms are unchanged).
 * `FrustSurfaceView`'s `OnApplyWindowInsetsListener` reports the
 * resulting system-bar/cutout/IME occlusion back into the framework via
 * `nativeOnInsetsChanged`. `windowSoftInputMode="adjustResize"` (manifest)
 * is intentionally inert once edge-to-edge is on — the IME arrives as an
 * inset push instead of a window resize, matching Flutter's model.
 *
 * Deep links: cold-start delivery forwards `intent?.data` from
 * [onCreate]; a running instance receives a link via [onNewIntent] instead
 * (the app's manifest entry declares `android:launchMode="singleTop"`
 * precisely so a warm relaunch reuses this instance rather than creating a
 * new one). Both funnel into [FrustSurfaceView.onDeepLink], which queues
 * the link until the native handle exists if it arrives first (cold-start
 * routinely races ahead of `nativeInit`, since that only runs once the
 * `SurfaceHolder` callback fires).
 *
 * Back: a single always-enabled
 * `onBackPressedDispatcher` callback offers every press to the framework
 * first ([FrustSurfaceView.dispatchBackPress], wrapping `nativeOnBackPress`).
 * When the framework didn't consume it (no navigator, or already at the root
 * — matches Flutter's `bubble` case), the callback disables itself and
 * re-dispatches so the next-priority callback in the chain runs —
 * `ComponentActivity`'s own default handler, which finishes the activity —
 * then re-enables itself for the next press.
 *
 * System UI / SystemChrome (Flutter `SystemChrome.setEnabledSystemUIMode`
 * parity): this Activity owns the `Window` a `WindowInsetsControllerCompat` needs, so
 * [FrustSurfaceView] (which owns `doFrame` and therefore the per-frame poll)
 * hands a decoded mode to [applySystemUiMode] via
 * [FrustSurfaceView.onSystemUiModeChanged], wired up in [onCreate].
 */
open class FrustActivity : ComponentActivity() {
    /**
     * The hosted render surface, created in [onCreate]. Available to a
     * subclass from `super.onCreate(...)` onwards; reading it earlier throws
     * `UninitializedPropertyAccessException`.
     */
    protected lateinit var surfaceView: FrustSurfaceView
        private set

    /**
     * The `System.loadLibrary` base name of the app's Rust library (i.e.
     * `libfoo.so` is `"foo"`), loaded once in [onCreate] before the surface is
     * constructed.
     *
     * Defaults to the `dev.frust.nativeLibrary` `<meta-data>` value the
     * scaffold writes into the app's `AndroidManifest.xml`; override it to
     * name the library some other way. Read lazily (a `get()`, not a
     * constructor-time value) so the override runs against a live `Context`.
     */
    open val nativeLibraryName: String
        get() = FrustNativeLibrary.manifestLibraryName(this)

    /**
     * Host opt-in for a **translucent** (Mode B) render surface — see
     * [FrustSurfaceView.translucentSurface] for the full contract. Override to
     * `true` in an app that composites Frust content over native sibling
     * views; the embedding's own JNI glue then declares the mode to the Rust
     * shell (`declare_host_translucent_surface`) — app Rust cannot. The
     * default `false` keeps the opaque (Mode A) surface.
     */
    open val translucentSurface: Boolean
        get() = false

    /**
     * The surface mode this launch actually uses: [translucentSurface],
     * unless a **debuggable** build was launched with the boolean intent
     * extra [TRANSLUCENT_SURFACE_EXTRA], which wins — so a device gate can
     * run one APK in both modes
     * (`adb shell am start -n <pkg>/.MainActivity --ez dev.frust.translucentSurface false`).
     * The mode is latched process-wide on the native side at the first
     * surface, so force-stop the app before relaunching it in the other mode.
     * A release build never reads the extra.
     */
    private fun resolvedTranslucentSurface(): Boolean {
        val debuggable = (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) != 0
        val extras = intent?.extras
        if (debuggable && extras != null && extras.containsKey(TRANSLUCENT_SURFACE_EXTRA)) {
            val forced = extras.getBoolean(TRANSLUCENT_SURFACE_EXTRA, translucentSurface)
            Log.i("frust", "Frust: surface mode forced by $TRANSLUCENT_SURFACE_EXTRA=$forced")
            return forced
        }
        return translucentSurface
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // This activity owns edge-to-edge rather than leaning on the
        // manifest theme: transparent status/nav-bar styles, matching the
        // opaque-by-default look every existing app already has.
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.auto(Color.TRANSPARENT, Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.auto(Color.TRANSPARENT, Color.TRANSPARENT),
        )
        if (Build.VERSION.SDK_INT < 35) {
            // This is exactly what a theme's windowDrawsSystemBarBackgrounds=true
            // does inside PhoneWindow — a no-op on API 35+, where edge-to-edge is
            // platform-enforced and the flag no longer exists to opt out of.
            @Suppress("DEPRECATION")
            window.addFlags(WindowManager.LayoutParams.FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS)
        }
        if (Build.VERSION.SDK_INT >= 29) {
            // No translucent scrim behind 3-button navigation or the status bar —
            // the app paints under the bar itself.
            window.isNavigationBarContrastEnforced = false
            // Deprecated in API 35: the platform forces a transparent status bar
            // unconditionally there, so enforcing contrast on it stopped meaning
            // anything. Still needed pre-35, where this call is what removes the
            // scrim.
            @Suppress("DEPRECATION")
            window.isStatusBarContrastEnforced = false
        }
        warnIfLegacyTheme()
        // Perf instrumentation: a single fixed
        // marker at activity-create entry, under the same "frust" logcat
        // tag the Rust side's `frust-perf startup ...`/`frust-perf
        // frame ...` lines use, so the Kotlin-side gap (process start ->
        // surfaceCreated -> native init) is measurable from the same
        // logcat stream. No other behavior change.
        Log.i("frust", "frust-perf activity-create")
        // The embedding is app-name-agnostic, so the native library is loaded
        // here (Flutter's `FlutterJNI.loadLibrary(context)` shape) instead of
        // from a static initializer inside FrustSurfaceView — strictly before
        // the view, whose construction can reach a native method.
        FrustSurfaceView.loadNativeLibrary(nativeLibraryName)
        // Only after a component loaded the library with no Activity: that
        // load left the GPU and font warm-up to this one.
        FrustNativeLibrary.warmUpIfDeferred()
        surfaceView = FrustSurfaceView(this, resolvedTranslucentSurface())
        surfaceView.onSystemUiModeChanged = ::applySystemUiMode
        // FrameLayout root: the render surface fills it, and FrustViewHost adds
        // native sibling views (platform-views feature) above (opaque/Mode A) or
        // below (translucent/Mode B) it. Inert when the app hosts no platform
        // views — a single render-surface child, identical to the old
        // `setContentView(surfaceView)` behavior.
        val root = FrameLayout(this)
        root.addView(
            surfaceView,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            ),
        )
        surfaceView.platformViewHost = FrustViewHost(this, root, surfaceView)
        setContentView(root)
        surfaceView.onDeepLink(intent?.data?.toString())

        onBackPressedDispatcher.addCallback(
            this,
            object : OnBackPressedCallback(true) {
                override fun handleOnBackPressed() {
                    if (!surfaceView.dispatchBackPress()) {
                        isEnabled = false
                        onBackPressedDispatcher.onBackPressed()
                        isEnabled = true
                    }
                }
            },
        )
    }

    /**
     * Legacy-theme tripwire, called once per activity creation from
     * [onCreate]. `windowDrawsSystemBarBackgrounds` is what a theme sets to
     * get transparent system bars pre-API-35; [onCreate]'s
     * `FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS` already covers a manifest that
     * still lacks it, so this never changes behavior — it only names the fix
     * so a still-scaffolded app can drop the workaround.
     */
    private fun warnIfLegacyTheme() {
        val attrs = theme.obtainStyledAttributes(intArrayOf(android.R.attr.windowDrawsSystemBarBackgrounds))
        val drawsSystemBarBackgrounds = attrs.getBoolean(0, false)
        attrs.recycle()
        if (!drawsSystemBarBackgrounds) {
            Log.w(
                "frust",
                "Frust: AndroidManifest.xml still names a legacy theme (missing " +
                    "windowDrawsSystemBarBackgrounds) — change the android:theme attribute on " +
                    "both the <application> and <activity> elements to " +
                    "\"@android:style/Theme.Material.NoActionBar\". Edge-to-edge already " +
                    "works either way; see $EDGE_TO_EDGE_MIGRATION_DOC.",
            )
        }
    }

    /**
     * Apply a decoded [FrustSurfaceView.SystemUiMode] via
     * `WindowInsetsControllerCompat`, Flutter `SystemChrome.setEnabledSystemUIMode`
     * parity. Mirrors [FrustSurfaceView]'s own `updateSystemBarsAppearance`
     * (same `WindowCompat.getInsetsController` call, driving bar visibility
     * here instead of icon contrast there).
     *
     * `LeanBack` has no `WindowInsetsControllerCompat` tap-to-reveal
     * equivalent — like `Immersive`, it maps to
     * [WindowInsetsControllerCompat.BEHAVIOR_DEFAULT] (any edge swipe
     * reveals the bars); only `ImmersiveSticky` gets the transient-swipe
     * behavior. See `frust_shell_common::system_ui`'s module docs for the
     * full platform-parity notes, including the Android 16/API
     * 36+ forced-edge-to-edge caveat this Activity cannot work around.
     */
    protected open fun applySystemUiMode(mode: FrustSurfaceView.SystemUiMode) {
        val controller = WindowCompat.getInsetsController(window, surfaceView)
        when (mode) {
            is FrustSurfaceView.SystemUiMode.EdgeToEdge -> {
                controller.show(WindowInsetsCompat.Type.systemBars())
            }
            is FrustSurfaceView.SystemUiMode.Immersive -> {
                controller.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_DEFAULT
                controller.hide(WindowInsetsCompat.Type.systemBars())
            }
            is FrustSurfaceView.SystemUiMode.ImmersiveSticky -> {
                controller.systemBarsBehavior =
                    WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                controller.hide(WindowInsetsCompat.Type.systemBars())
            }
            is FrustSurfaceView.SystemUiMode.LeanBack -> {
                controller.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_DEFAULT
                controller.hide(WindowInsetsCompat.Type.systemBars())
            }
            is FrustSurfaceView.SystemUiMode.Manual -> {
                if (mode.top) {
                    controller.show(WindowInsetsCompat.Type.statusBars())
                } else {
                    controller.hide(WindowInsetsCompat.Type.statusBars())
                }
                if (mode.bottom) {
                    controller.show(WindowInsetsCompat.Type.navigationBars())
                } else {
                    controller.hide(WindowInsetsCompat.Type.navigationBars())
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        surfaceView.onDeepLink(intent.data?.toString())
    }

    override fun onStart() {
        super.onStart()
        surfaceView.onStart()
        startWindowLayoutInfo()
    }

    /** Set while [windowLayoutInfoListener] is registered: [onStart] up to [onStop]. */
    private var windowLayoutInfo: WindowInfoTrackerCallbackAdapter? = null

    private val windowLayoutInfoListener =
        Consumer<WindowLayoutInfo> { info ->
            surfaceView.onFoldsChanged(FrustDisplayFeatures.folds(info))
        }

    /** Listen for folds and hinges; the current ones are delivered first. */
    private fun startWindowLayoutInfo() {
        if (windowLayoutInfo != null) return
        val tracker = WindowInfoTrackerCallbackAdapter(WindowInfoTracker.getOrCreate(this))
        tracker.addWindowLayoutInfoListener(
            this,
            ContextCompat.getMainExecutor(this),
            windowLayoutInfoListener,
        )
        windowLayoutInfo = tracker
    }

    private fun stopWindowLayoutInfo() {
        windowLayoutInfo?.removeWindowLayoutInfoListener(windowLayoutInfoListener)
        windowLayoutInfo = null
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        surfaceView.onTrimMemory(level)
    }

    @Suppress("DEPRECATION")
    override fun onLowMemory() {
        super.onLowMemory()
        // TRIM_MEMORY_COMPLETE: the most severe level.
        surfaceView.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_COMPLETE)
    }

    override fun onStop() {
        stopWindowLayoutInfo()
        surfaceView.onStop()
        super.onStop()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        surfaceView.onActivityWindowFocusChanged(hasFocus)
    }

    override fun onResume() {
        super.onResume()
        surfaceView.onResume()
    }

    override fun onPause() {
        surfaceView.onPause()
        super.onPause()
    }

    override fun onDestroy() {
        stopWindowLayoutInfo()
        surfaceView.onDestroy()
        super.onDestroy()
    }

    /**
     * Lists the app's registered shortcuts in the system keyboard-shortcut
     * helper (Meta+/), one group per published group name in first-seen order;
     * ungrouped entries go under the app label. Asked on demand, nothing is
     * pushed. Adds nothing beyond `super` while [surfaceView] is not yet
     * created or no native side exists.
     */
    override fun onProvideKeyboardShortcuts(
        data: MutableList<KeyboardShortcutGroup>,
        menu: Menu?,
        deviceId: Int,
    ) {
        super.onProvideKeyboardShortcuts(data, menu, deviceId)
        if (!::surfaceView.isInitialized) return
        val appLabel = applicationInfo.loadLabel(packageManager).toString()
        val groups = LinkedHashMap<String, MutableList<KeyboardShortcutInfo>>()
        for (entry in surfaceView.registeredShortcuts()) {
            val info = if (entry.isNamed) {
                val keyCode = namedKeyCode(entry.key) ?: continue
                KeyboardShortcutInfo(entry.label, keyCode, entry.metaState)
            } else {
                // `KeyboardShortcutInfo` takes one `char`: a key that is not
                // exactly one non-surrogate UTF-16 unit has no entry.
                if (entry.key.length != 1 || entry.key[0].isSurrogate()) continue
                KeyboardShortcutInfo(entry.label, entry.key[0], entry.metaState)
            }
            val name = entry.group.ifEmpty { appLabel }
            groups.getOrPut(name) { ArrayList() }.add(info)
        }
        for ((name, items) in groups) {
            data.add(KeyboardShortcutGroup(name, items))
        }
    }

    /** The `KeyEvent` keycode of a published named-key token, `null` when none. */
    private fun namedKeyCode(token: String): Int? {
        if (token.length in 2..3 && token[0] == 'F') {
            val n = token.substring(1).toIntOrNull()
            if (n != null && n in 1..12) return KeyEvent.KEYCODE_F1 + (n - 1)
            return null
        }
        return when (token) {
            "Enter" -> KeyEvent.KEYCODE_ENTER
            "Backspace" -> KeyEvent.KEYCODE_DEL
            "Delete" -> KeyEvent.KEYCODE_FORWARD_DEL
            "ArrowLeft" -> KeyEvent.KEYCODE_DPAD_LEFT
            "ArrowRight" -> KeyEvent.KEYCODE_DPAD_RIGHT
            "ArrowUp" -> KeyEvent.KEYCODE_DPAD_UP
            "ArrowDown" -> KeyEvent.KEYCODE_DPAD_DOWN
            "Home" -> KeyEvent.KEYCODE_MOVE_HOME
            "End" -> KeyEvent.KEYCODE_MOVE_END
            "PageUp" -> KeyEvent.KEYCODE_PAGE_UP
            "PageDown" -> KeyEvent.KEYCODE_PAGE_DOWN
            "Escape" -> KeyEvent.KEYCODE_ESCAPE
            "Tab" -> KeyEvent.KEYCODE_TAB
            "Insert" -> KeyEvent.KEYCODE_INSERT
            else -> null
        }
    }

    companion object {
        /**
         * The `<meta-data>` key carrying the app's native library name — LAW,
         * like the JNI export names: `frust create` writes it into the
         * generated `AndroidManifest.xml` and
         * [FrustNativeLibrary.manifestLibraryName] reads it back. Do not rename on one side only.
         */
        const val NATIVE_LIBRARY_META_DATA = "dev.frust.nativeLibrary"

        /**
         * The debuggable-build intent extra that overrides
         * [translucentSurface] for one launch (see
         * [resolvedTranslucentSurface]) — `true` forces Mode B, `false`
         * Mode A.
         */
        const val TRANSLUCENT_SURFACE_EXTRA = "dev.frust.translucentSurface"

        /**
         * Where the migration recipe for a legacy-theme app lives. Named in
         * [warnIfLegacyTheme]'s log message; keep it in step with the heading
         * that recipe actually carries — mirrors frust-drive's
         * `MIGRATION_RECIPE_DOC` pattern
         * (`crates/frust-drive/src/android_build/artifacts.rs`).
         */
        const val EDGE_TO_EDGE_MIGRATION_DOC =
            "docs/SHELLS_DEVELOPMENT.md, \"Migrating an already-scaffolded app to edge-to-edge\""
    }
}
