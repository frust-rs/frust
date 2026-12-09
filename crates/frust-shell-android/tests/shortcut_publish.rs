//! Shortcut-publish contract, checked on the host: the `jni_glue` module is
//! Android-only and the JNI exports are hand-written, so this pins on the
//! source each export's home and signature, and that the handle feeds its
//! publisher from the post-paint hint pull.

const GLUE: &str = include_str!("../src/jni_glue.rs");
const APP: &str = include_str!("../src/app.rs");
const FRAME: &str = include_str!("../src/app/frame.rs");
const LIB: &str = include_str!("../src/lib.rs");
const ACTIVITY: &str =
    include_str!("../platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustActivity.kt");
const SURFACE: &str = include_str!(
    "../platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustSurfaceView.kt"
);

fn squash(source: &str) -> String {
    source.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn exports_are_hand_written_in_jni_glue() {
    let glue = squash(GLUE);
    for (name, ret) in [
        ("nativeShortcutGeneration", "jlong"),
        ("nativeShortcutSnapshot", "jstring"),
    ] {
        let sig = format!(
            "#[unsafe(no_mangle)] pub extern \"system\" fn Java_dev_frust_FrustSurfaceView_{name}<'local>("
        );
        assert!(glue.contains(&sig), "{name} export missing in jni_glue.rs");
        assert!(
            !LIB.contains(name),
            "{name} must not be in the android_app! macro"
        );
        let start = glue.find(&sig).unwrap();
        assert!(
            glue[start..start + 400].contains(&format!("-> {ret}")),
            "{name} return type"
        );
    }
}

#[test]
fn handle_feeds_publisher_after_paint() {
    assert!(squash(APP).contains("shortcuts: frust_shell_common::ShortcutPublisher"));
    let frame = squash(FRAME);
    let paint = frame.find("self.app.paint(").expect("paint call");
    let publish = frame
        .find("self.shortcuts.publish(self.app.shortcut_hints())")
        .expect("publish after paint");
    assert!(publish > paint);
    assert!(APP.contains("pub fn shortcut_generation(&self) -> u64"));
    assert!(APP.contains("pub fn shortcut_snapshot(&self) -> String"));
}

#[test]
fn surface_view_declares_externals_and_guards_handle() {
    let surface = squash(SURFACE);
    assert!(surface.contains("private external fun nativeShortcutGeneration(handle: Long): Long"));
    assert!(surface.contains("private external fun nativeShortcutSnapshot(handle: Long): String?"));
    let accessor = surface
        .find("internal fun registeredShortcuts(): List<RegisteredShortcut> {")
        .expect("registeredShortcuts accessor");
    let guard = surface[accessor..]
        .find("if (handle == 0L) return emptyList()")
        .expect("handle == 0 guard");
    let call = surface[accessor..]
        .find("nativeShortcutSnapshot(handle)")
        .expect("snapshot call");
    assert!(guard < call, "handle guard must precede the native call");
}

#[test]
fn surface_view_caches_the_parsed_set_by_generation() {
    let surface = squash(SURFACE);
    let accessor = surface
        .find("internal fun registeredShortcuts(): List<RegisteredShortcut> {")
        .expect("registeredShortcuts accessor");
    let body = &surface[accessor..];
    let generation = body
        .find("val generation = nativeShortcutGeneration(handle)")
        .expect("reads the generation");
    let hit = body
        .find("if (generation == shortcutCacheGeneration) return shortcutCache")
        .expect("returns the cache on an unchanged generation");
    let snapshot = body
        .find("nativeShortcutSnapshot(handle)")
        .expect("snapshot call");
    let store = body
        .find("shortcutCacheGeneration = generation")
        .expect("stores the generation");
    assert!(generation < hit && hit < snapshot && snapshot < store);
    assert!(surface.contains("private var shortcutCacheGeneration: Long = -1L"));
    assert!(
        !surface.contains("fun shortcutGeneration()"),
        "no unused generation accessor"
    );
    let reset = surface
        .find("private fun resetShortcutCache() {")
        .expect("reset helper");
    assert!(surface[reset..].contains("shortcutCacheGeneration = -1L shortcutCache = emptyList()"));
    let destroy = surface.find("fun onDestroy() {").expect("onDestroy");
    let destroyed = surface[destroy..]
        .find("handle = 0")
        .expect("onDestroy drops the handle");
    let after = &surface[destroy + destroyed..];
    assert!(
        after[..after.find("private inner class").unwrap_or(after.len())]
            .contains("resetShortcutCache()"),
        "the cache is reset where the handle goes away"
    );
    let init = surface.find("handle = nativeInit(").expect("nativeInit");
    assert!(
        surface[..init].ends_with("resetShortcutCache() "),
        "a new handle starts from an empty cache"
    );
}

#[test]
fn parser_skips_malformed_lines() {
    let surface = squash(SURFACE);
    for needle in [
        "if (fields.size != 5) continue",
        "if (kind != \"c\" && kind != \"n\") continue",
        "fields[2].toIntOrNull() ?: continue",
        "if (key.isEmpty()) continue",
    ] {
        assert!(surface.contains(needle), "parser must skip: {needle}");
    }
    for bit in [
        "META_CTRL_ON",
        "META_ALT_ON",
        "META_SHIFT_ON",
        "META_META_ON",
    ] {
        assert!(surface.contains(bit), "{bit} mapping");
    }
}

#[test]
fn activity_override_calls_super_and_tolerates_missing_surface() {
    let activity = squash(ACTIVITY);
    let start = activity
        .find("override fun onProvideKeyboardShortcuts(")
        .expect("onProvideKeyboardShortcuts override");
    let body = &activity[start..];
    let sup = body
        .find("super.onProvideKeyboardShortcuts(data, menu, deviceId)")
        .expect("calls super");
    let init = body
        .find("if (!::surfaceView.isInitialized) return")
        .expect("lateinit guard");
    assert!(sup < init, "super first, then the lateinit guard");
    assert!(body.contains("surfaceView.registeredShortcuts()"));
    assert!(body.contains("KeyboardShortcutGroup(name, items)"));
    assert!(body.contains("KeyboardShortcutInfo(entry.label, keyCode, entry.metaState)"));
    assert!(body.contains("namedKeyCode(entry.key) ?: continue"));
    let single = body
        .find("if (entry.key.length != 1 || entry.key[0].isSurrogate()) continue")
        .expect("a character entry needs exactly one non-surrogate UTF-16 unit");
    let info = body
        .find("KeyboardShortcutInfo(entry.label, entry.key[0], entry.metaState)")
        .expect("character entry");
    assert!(single < info, "the length check guards the char entry");
    assert!(body.contains("entry.group.ifEmpty { appLabel }"));
}
