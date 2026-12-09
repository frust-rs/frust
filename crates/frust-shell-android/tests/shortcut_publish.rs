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
    assert!(body.contains("entry.group.ifEmpty { appLabel }"));
}
