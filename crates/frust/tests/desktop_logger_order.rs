//! Desktop logger install order.
//!
//! The desktop logger is installed by the facade before the root component's
//! `setup` and `init` run, so `log::*` calls made there reach the stderr
//! logger. This binary is its own process because `log::set_logger` is
//! process-global. Desktop targets only: Android and iOS install their own
//! loggers before the app is built.
//!
//! Two checks: the installed logger accepts info records (observable, no
//! window), and the entry point's body installs the logger before `setup` and
//! `init` (source order, since opening a window is not possible headless).
//! The source check fails if the early call is removed.

#![cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]

use std::fs;
use std::path::Path;

#[test]
fn installed_logger_accepts_info_records() {
    frust::__install_desktop_logger();
    assert!(
        frust_shell_desktop::__logger_accepts_info(),
        "no Info-accepting logger is installed; FRUST_LOG may be set above info"
    );
}

/// Body of the function whose signature starts with `signature`: from the
/// signature to the first closing brace at column zero.
fn fn_body<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("signature `{signature}` not found in src/lib.rs"));
    let rest = &source[start..];
    let end = rest
        .find("\n}\n")
        .unwrap_or_else(|| panic!("no closing brace for `{signature}`"));
    &rest[..end]
}

#[test]
fn entry_point_installs_logger_before_setup_and_init() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs");
    let source = fs::read_to_string(&path).expect("read src/lib.rs");

    let body = fn_body(&source, "pub fn run_with_setup_and_config<");
    let install = body
        .find("__install_desktop_logger()")
        .expect("run_with_setup_and_config must install the desktop logger");
    let runtime = body
        .find("ReactiveRuntime::init")
        .expect("run_with_setup_and_config must init the runtime");
    let root_init = body
        .find("root.init()")
        .expect("run_with_setup_and_config must run root.init()");
    assert!(
        install < runtime && install < root_init,
        "the logger install must precede the runtime init and root.init()"
    );

    let desktop_body = fn_body(&source, "fn run_desktop_configured<");
    let desktop_install = desktop_body
        .find("__install_desktop_logger()")
        .expect("run_desktop_configured must install the desktop logger");
    let toolbar = desktop_body
        .find("__install_default_selection_toolbar()")
        .expect("run_desktop_configured must install the toolbar");
    assert!(
        desktop_install < toolbar,
        "run_desktop_configured must install the logger before the shell starts"
    );
}
