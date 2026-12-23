package dev.frust

import android.content.Context
import android.content.pm.PackageManager

/**
 * The app's Rust library, for code that runs without a [FrustActivity]: a
 * `BroadcastReceiver`, a `Service` or a messaging service starting the process
 * with no UI. Such a component calls [ensureLoaded] and then its own `external`
 * functions; an Activity needs none of this.
 *
 * The Rust it reaches runs with **no frust runtime**: no signals, no executors,
 * no UI (see the `frust-plugin` crate docs).
 */
object FrustNativeLibrary {
    /**
     * Read by the library's `JNI_OnLoad` under this name: `true` when a
     * component is what loads it, so the GPU and font warm-up waits for an
     * Activity ([warmUpIfDeferred]). Do not rename on one side only.
     */
    @Volatile
    private var deferWarmUp = false

    /**
     * Load the app's Rust library and install the platform handles from
     * [context]'s application context, so that `frust_plugin::android`'s
     * accessors and `frust_paths` work. Safe from any thread and any component,
     * and idempotent, also alongside an Activity starting before, during or
     * after the call. Call it from a component's own callbacks (`onReceive`,
     * `onCreate`, `onMessageReceived`), not from `attachBaseContext`.
     *
     * The library name comes from the `dev.frust.nativeLibrary` `<meta-data>`
     * entry, which is required when a component starts the process without an
     * Activity: an override of [FrustActivity.nativeLibraryName] covers only the
     * Activity.
     *
     * @throws IllegalStateException without that entry
     * @throws UnsatisfiedLinkError when the library cannot be loaded
     */
    @JvmStatic
    fun ensureLoaded(context: Context) {
        val appContext =
            checkNotNull(context.applicationContext) {
                "Frust: no application Context yet; call ensureLoaded from a component callback."
            }
        if (!FrustSurfaceView.isNativeLibraryLoaded) {
            deferWarmUp = true
            FrustSurfaceView.loadNativeLibrary(manifestLibraryName(appContext))
        }
        nativeInitPlatform(appContext)
    }

    /**
     * Start the warm-up a component's load left out. [FrustActivity] calls it
     * right after loading; on every other launch it reads one flag.
     */
    internal fun warmUpIfDeferred() {
        if (deferWarmUp) {
            nativeWarmUp()
        }
    }

    /**
     * The `dev.frust.nativeLibrary` `<meta-data>` value of the app's
     * `AndroidManifest.xml` (written by `frust create`). A missing entry is a
     * hard, named error rather than the opaque `UnsatisfiedLinkError` a wrong
     * guess would produce later.
     */
    internal fun manifestLibraryName(context: Context): String {
        @Suppress("DEPRECATION") // The ApplicationInfoFlags overload is API 33+; minSdk is 24.
        val appInfo =
            context.packageManager.getApplicationInfo(context.packageName, PackageManager.GET_META_DATA)
        val key = FrustActivity.NATIVE_LIBRARY_META_DATA
        val name = appInfo.metaData?.getString(key)
        check(!name.isNullOrEmpty()) {
            "Frust: no <meta-data android:name=\"$key\" " +
                "android:value=\"<your-crate-name>\"/> inside <application> in " +
                "AndroidManifest.xml. `frust create` writes it; add it back. It is " +
                "required when a component starts the process without an Activity; " +
                "overriding FrustActivity.nativeLibraryName covers only the Activity."
        }
        return name
    }

    // Both bound by `frust-shell-android`'s hand-written exports.
    @JvmStatic
    private external fun nativeInitPlatform(context: Context)

    @JvmStatic
    private external fun nativeWarmUp()
}
