//! Shortcut-publish contract, checked on the host: the `jni_glue` module is
//! Android-only and the JNI exports are hand-written, so this pins on the
//! source each export's home and signature, and that the handle feeds its
//! publisher from the post-paint hint pull.

const GLUE: &str = include_str!("../src/jni_glue.rs");
const APP: &str = include_str!("../src/app.rs");
const FRAME: &str = include_str!("../src/app/frame.rs");
const LIB: &str = include_str!("../src/lib.rs");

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
