//! Source-scan contract for the iOS shortcut-publish exports, because no cargo
//! gate compiles the C header or the iOS-only `app` module. Pins the two
//! `frust_shortcut_*` exports in the `ios_app!` macro, their header
//! declarations, the glue bodies, the `frust_string_free` doc and the
//! post-paint feed.

const LIB: &str = include_str!("../src/lib.rs");
const GLUE: &str = include_str!("../src/ffi_glue.rs");
const HEADER: &str =
    include_str!("../platform/ios/FrustEmbedding/Sources/CFrustFFI/include/frust_ffi.h");
const FRAME: &str = include_str!("../src/app/frame.rs");
const APP: &str = include_str!("../src/app/mod.rs");

fn squash(source: &str) -> String {
    source.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn exports_exist_in_the_macro_and_header() {
    let lib = squash(LIB);
    assert!(lib.contains(
        "pub unsafe extern \"C\" fn frust_shortcut_generation( handle: *mut ::core::ffi::c_void, ) -> u64"
    ));
    assert!(lib.contains(
        "pub unsafe extern \"C\" fn frust_shortcut_snapshot( handle: *mut ::core::ffi::c_void, ) -> *mut ::core::ffi::c_char"
    ));
    assert!(lib.contains("$crate::ffi_glue::shortcut_generation(handle)"));
    assert!(lib.contains("$crate::ffi_glue::shortcut_snapshot(handle)"));
    let header = squash(HEADER);
    assert!(header.contains("uint64_t frust_shortcut_generation(void *handle);"));
    assert!(header.contains("char *frust_shortcut_snapshot(void *handle);"));
}

#[test]
fn string_free_doc_lists_the_snapshot() {
    let lib = squash(LIB);
    let at = lib.find("/// `frust_string_free`: release").expect("doc");
    assert!(lib[at..at + 400].contains("`frust_shortcut_snapshot`"));
    assert!(lib.contains("`frust_selection_toolbar_json`, `frust_shortcut_snapshot`,"));
}

#[test]
fn glue_bodies_and_feed() {
    let glue = squash(GLUE);
    assert!(glue.contains("pub unsafe fn shortcut_generation(handle: *mut c_void) -> u64"));
    assert!(glue.contains("pub unsafe fn shortcut_snapshot(handle: *mut c_void) -> *mut c_char"));
    assert!(glue.contains("app.shortcut_snapshot()"));
    let frame = squash(FRAME);
    let paint = frame.find("self.app.paint(").expect("paint");
    let publish = frame
        .find("self.shortcuts.publish(self.app.shortcut_hints())")
        .expect("publish");
    assert!(publish > paint);
    assert!(squash(APP).contains("shortcuts: frust_shell_common::ShortcutPublisher"));
}
