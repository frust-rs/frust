//! Source-scan contract for the iOS hardware-key path, because no cargo gate
//! compiles Swift or the C header. Pins the `frust_key` signature, that only
//! the view controller handles presses, that every override still reaches
//! `super`, the places that release held keys, that the Rust caller resolves a
//! key without reading what is focused, and that a text-input echo of a
//! delivered press is dropped, bounded in time and never recorded for a key
//! command's press.

use std::fs;
use std::path::Path;

const SOURCES: &str = "platform/ios/FrustEmbedding/Sources";

fn read(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

fn swift(file: &str) -> String {
    code(&read(&format!("{SOURCES}/FrustEmbedding/{file}")))
}

/// `src` without its comment lines.
fn code(src: &str) -> String {
    src.lines()
        .filter(|line| {
            let line = line.trim_start();
            !(line.starts_with("//") || line.starts_with("/*") || line.starts_with('*'))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn squash(src: &str) -> String {
    src.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The brace-matched body following the first occurrence of `signature`.
fn body<'a>(src: &'a str, signature: &str) -> &'a str {
    let start = src
        .find(signature)
        .unwrap_or_else(|| panic!("`{signature}` not found"));
    let open = start + src[start..].find('{').expect("opening brace");
    let mut depth = 0usize;
    for (i, c) in src[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &src[open..open + i + 1];
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced braces after `{signature}`");
}

fn assert_has(haystack: &str, needle: &str, why: &str) {
    assert!(haystack.contains(needle), "{why}: missing `{needle}`");
}

#[test]
fn header_declares_frust_key_with_the_pinned_signature() {
    let header = squash(&code(&read(&format!(
        "{SOURCES}/CFrustFFI/include/frust_ffi.h"
    ))));
    assert_has(
        &header,
        "uint8_t frust_key(void *handle, uint8_t phase, uint32_t usage, uint32_t modifier_flags, \
         const char *characters, const char *characters_ignoring_modifiers);",
        "frust_ffi.h",
    );
}

#[test]
fn the_macro_exports_frust_key() {
    let lib = code(&read("src/lib.rs"));
    let export = squash(&lib);
    assert_has(
        &export,
        "pub unsafe extern \"C\" fn frust_key( handle: *mut ::core::ffi::c_void, phase: u8, \
         usage: u32, modifier_flags: u32, characters: *const ::core::ffi::c_char, \
         characters_ignoring_modifiers: *const ::core::ffi::c_char, ) -> u8",
        "lib.rs macro",
    );
    let at = lib.find("fn frust_key(").unwrap();
    assert_has(
        &lib[..at],
        "#[unsafe(no_mangle)]",
        "frust_key is exported unmangled",
    );
    assert_has(
        &code(&read("src/ffi_glue.rs")),
        "pub unsafe fn key(",
        "glue body",
    );
}

#[test]
fn only_the_controller_overrides_presses() {
    for file in ["FrustView.swift", "FrustTextInput.swift"] {
        assert!(
            !swift(file).contains("pressesBegan"),
            "{file} must not handle presses: the controller owns them"
        );
    }
    assert_has(
        &swift("FrustViewController.swift"),
        "override func pressesBegan(",
        "controller",
    );
}

#[test]
fn text_responders_declare_no_key_commands() {
    // A UIKeyCommand on a text responder would let UIKit dispatch a Terminal
    // chord before `pressesBegan` could offer it to Rust. Scoped to the two
    // text responders: the controller may add key commands for discoverability.
    for file in ["FrustView.swift", "FrustTextInput.swift"] {
        let src = swift(file);
        for token in ["keyCommands", "UIKeyCommand"] {
            assert!(
                !src.contains(token),
                "{file} must not declare `{token}`: key routes go through the controller's pressesBegan"
            );
        }
    }
}

#[test]
fn each_presses_override_calls_super() {
    let ctl = swift("FrustViewController.swift");
    for (sig, call) in [
        ("override func pressesBegan(", "super.pressesBegan("),
        ("override func pressesEnded(", "super.pressesEnded("),
        ("override func pressesCancelled(", "super.pressesCancelled("),
    ] {
        assert_has(body(&ctl, sig), call, sig);
    }
    let began = body(&ctl, "override func pressesBegan(");
    assert_has(
        &squash(began),
        "if sendKey(handle, phase: 0, key: key) == 2 {",
        "a handled verdict (2) keeps the press from super",
    );
    let ended = body(&ctl, "override func pressesEnded(");
    assert_has(ended, "swallowedUsages.remove(", "pressesEnded");
    assert_has(
        &squash(ended),
        "sendKey(handle, phase: 1, key: key)",
        "pressesEnded sends the ended phase",
    );
    assert_has(
        &squash(body(&ctl, "private func sendKey(")),
        "frust_key(handle, phase, usage, flags, typed, base)",
        "sendKey forwards to frust_key",
    );
}

#[test]
fn cancelled_sends_the_cancel_phase() {
    let ctl = swift("FrustViewController.swift");
    let cancelled = body(&ctl, "override func pressesCancelled(");
    assert_has(
        cancelled,
        "frust_key(handle, 3, 0, 0, nil, nil)",
        "phase 3 is cancel",
    );
    assert_has(cancelled, "clearKeyBookkeeping()", "pressesCancelled");
}

#[test]
fn insert_text_drops_a_lone_tab_before_the_mirror_write() {
    let input = swift("FrustTextInput.swift");
    let insert = body(&input, "func insertText(");
    let tab = insert
        .find("text == \"\\t\", markedRange.location == NSNotFound")
        .expect("the lone-Tab guard");
    let write = insert
        .find("mirror.replaceCharacters(")
        .expect("mirror write");
    assert!(tab < write, "the Tab guard must precede the mirror write");
    assert_has(
        &squash(&insert[tab..write]),
        "{ return }",
        "the Tab guard returns",
    );
}

#[test]
fn the_lone_return_branch_is_unchanged() {
    let input = swift("FrustTextInput.swift");
    let insert = squash(body(&input, "func insertText("));
    assert_has(
        &insert,
        "if text == \"\\n\" || text == \"\\r\" || text == \"\\r\\n\", markedRange.location == NSNotFound {",
        "Return guard",
    );
    assert_has(
        &insert,
        "{ performReturnAction() return }",
        "Return branch defers to the shared helper and never writes the mirror",
    );
    let helper = squash(body(&input, "func performReturnAction("));
    assert_has(
        &helper,
        "if let state = imeAction?(0) ?? nil, (state[\"active\"] as? Bool) == true { reconcileMirror(to: state) }",
        "the shared helper reconciles from Rust",
    );
}

#[test]
fn a_return_echoing_a_delivered_enter_is_dropped_before_the_key() {
    let ctl = swift("FrustViewController.swift");
    let began = squash(body(&ctl, "override func pressesBegan("));
    assert_has(
        &began,
        "} else { unhandled.insert(press) }",
        "a delivered but unhandled press still goes on to UIKit",
    );
    let input = code(&read("src/app/input.rs"));
    let action = squash(body(&input, "pub(crate) fn ime_action("));
    let echo = action
        .find("let keys = &mut self.hardware_keys; if keys.take_text_echo(&*self.app, NamedKey::Enter) { return; }")
        .expect("ime_action drops the echo of a delivered Enter");
    let deliver = action.find("app.event(&press);").expect("the Enter press");
    assert!(echo < deliver, "the echo check runs before any delivery");
    let common = code(&read("../frust-shell-common/src/hardware_key.rs"));
    assert_has(
        &squash(body(&common, "pub fn soft_backspace(")),
        "if self.take_text_echo(&*app, NamedKey::Backspace) {",
        "the soft Backspace path drops the echo of a delivered Backspace",
    );
    assert_has(
        &squash(body(&common, "fn press(")),
        "record_echo && platform == MobilePlatform::Ios && editing \
         && matches!(verdict, KeyVerdict::Delivered | KeyVerdict::LeftToPlatform)",
        "only an iOS press delivered to a focused field and declined or left is echoed",
    );
}

/// Guarantee: a press left to the platform answers Swift the delivered code (1),
/// so the controller passes it on to UIKit as before and no Swift file changes.
/// Both C answers go through the one mapping.
#[test]
fn a_press_left_to_the_platform_answers_the_delivered_code() {
    let glue = code(&read("src/ffi_glue.rs"));
    let mapping = squash(body(&glue, "fn c_verdict(verdict: KeyVerdict) -> u8"));
    assert_has(
        &mapping,
        "KeyVerdict::LeftToPlatform => KeyVerdict::Delivered.code(),",
        "LeftToPlatform answers the delivered code",
    );
    assert_has(
        &mapping,
        "other => other.code(),",
        "every other verdict keeps its code",
    );
    assert_has(
        &squash(body(&glue, "pub unsafe fn key(")),
        "c_verdict(app.hardware_key(action, key_command, usage, modifier_flags, &typed, &base))",
        "frust_key answers through the mapping",
    );
    assert_has(
        &squash(body(&glue, "pub unsafe fn soft_backspace(")),
        "c_verdict(app.soft_backspace())",
        "frust_soft_backspace answers through the mapping",
    );
    let common = code(&read("../frust-shell-common/src/hardware_key.rs"));
    let verdicts = squash(body(&common, "pub enum KeyVerdict"));
    assert_has(&verdicts, "Delivered = 1,", "the delivered code");
    assert_has(&verdicts, "LeftToPlatform = 3,", "the left code");
    let ctl = swift("FrustViewController.swift");
    assert_has(
        &squash(body(&ctl, "override func pressesBegan(")),
        "if sendKey(handle, phase: 0, key: key) == 2 {",
        "Swift keeps only a handled (2) press from UIKit",
    );
}

#[test]
fn a_text_echo_is_bounded_and_never_left_by_a_key_command() {
    let common = code(&read("../frust-shell-common/src/hardware_key.rs"));
    assert_has(
        &common,
        "pub const TEXT_ECHO_WINDOW: Duration = Duration::from_millis(250);",
        "the echo window",
    );
    assert_has(
        &squash(body(&common, "pub fn take_text_echo(")),
        "let now = (self.clock)(); self.text_echoes.retain(|echo| echo.live_at(now));",
        "an echo whose window closed is dropped before the lookup",
    );
    assert_has(
        &squash(body(&common, "fn live_at(")),
        "Some(up) => now <= (self.pressed_at + TEXT_ECHO_WINDOW).max(up),",
        "the window runs from the key-down, extended to a later key-up",
    );
    assert_has(
        &squash(body(&common, "fn release(&mut self, now: Instant)")),
        "if now >= self.pressed_at + TEXT_ECHO_WINDOW { return false; }",
        "a release after the window forgets the echo",
    );
    assert_has(
        &squash(body(
            &common,
            "fn release(&mut self, app: &mut dyn AppTree,",
        )),
        "self.release_echoes(|echo| echo.code == code);",
        "the key's release ends its echo's hold",
    );
    assert_has(
        &squash(body(&common, "fn sync_modifiers(")),
        "self.release_echoes(|echo| echo.meta);",
        "a Command lift stands in for a release UIKit may never send",
    );
    assert_has(
        &squash(body(&common, "pub fn dispatch_command_press(")),
        "self.press(app, code, key, mods, false, platform, false)",
        "a key command's press records no echo",
    );
    let input = code(&read("src/app/input.rs"));
    assert_has(
        &squash(body(&input, "pub(crate) fn hardware_key(")),
        "if key_command && action == KeyAction::Down { keys.dispatch_command_press(app, usage, key, mods, MobilePlatform::Ios) }",
        "the iOS caller routes a key command's press to the no-echo entry",
    );
    let glue = squash(&code(&read("src/ffi_glue.rs")));
    assert_has(
        &glue,
        "let key_command = phase == KEY_COMMAND_PRESS_PHASE;",
        "frust_key reads phase 4 as a key command's press",
    );
    let ctl = swift("FrustViewController.swift");
    let action = squash(body(&ctl, "@objc private func performShortcutCommand("));
    assert_has(
        &action,
        "frust_key(handle, 4, code, flags, chars, chars)",
        "the key command action sends its press as phase 4",
    );
    assert!(
        !action.contains("frust_key(handle, 0,"),
        "the key command action never sends an ordinary began"
    );
}

#[test]
fn pause_and_background_cancel_held_keys() {
    let ctl = swift("FrustViewController.swift");
    let resign = body(&ctl, "@objc private func appWillResignActive()");
    assert_has(resign, "clearKeyBookkeeping()", "appWillResignActive");
    assert_has(resign, "frust_pause(handle)", "appWillResignActive");
    assert_has(
        body(&ctl, "@objc private func appDidEnterBackground()"),
        "frust_did_enter_background(handle)",
        "appDidEnterBackground",
    );
    let glue = code(&read("src/ffi_glue.rs"));
    for sig in [
        "guard(\"frust_pause\"",
        "guard(\"frust_did_enter_background\"",
    ] {
        let at = glue.find(sig).unwrap_or_else(|| panic!("{sig}"));
        assert_has(body(&glue[at..], "{"), "app.hardware_keys_cancel()", sig);
    }
}

#[test]
fn the_key_window_observer_is_registered_and_removed() {
    let ctl = swift("FrustViewController.swift");
    let squashed = squash(&ctl);
    assert_has(
        &squashed,
        "selector: #selector(windowDidResignKey(_:)), name: UIWindow.didResignKeyNotification,",
        "observer registration",
    );
    let handler = body(&ctl, "@objc private func windowDidResignKey(");
    assert_has(
        handler,
        "frust_key(handle, 3, 0, 0, nil, nil)",
        "windowDidResignKey",
    );
    assert_has(handler, "clearKeyBookkeeping()", "windowDidResignKey");
    assert_has(
        body(&ctl, "deinit"),
        "NotificationCenter.default.removeObserver(self)",
        "deinit removes every observer",
    );
}

#[test]
fn a_touch_down_claims_the_key_responder() {
    let view = swift("FrustView.swift");
    let began = body(&view, "override func touchesBegan(");
    let claim = began
        .find("onTouchDown?()")
        .expect("touchesBegan calls onTouchDown");
    let forward = began.find("forward(touches, phase: 0)").expect("forward");
    assert!(
        claim < forward,
        "the claim runs before the touch is forwarded"
    );
    for sig in [
        "override func touchesMoved(",
        "override func touchesEnded(",
        "override func touchesCancelled(",
    ] {
        assert!(
            !body(&view, sig).contains("onTouchDown"),
            "{sig}: only a touch-down claims"
        );
    }
    let ctl = swift("FrustViewController.swift");
    assert_has(
        &squash(&ctl),
        "forgeView.onTouchDown = { [weak self] in self?.claimKeyResponderIfIdle() }",
        "the controller wires the touch-down to the guarded claim",
    );
}

#[test]
fn the_claim_keeps_its_guards() {
    let ctl = swift("FrustViewController.swift");
    let claim = squash(body(&ctl, "private func claimKeyResponderIfIdle("));
    assert_has(
        &claim,
        "guard viewIfLoaded?.window != nil, !isFirstResponder else { return }",
        "window and self guard",
    );
    assert_has(
        &claim,
        "let idle = UIResponder.frustCurrentFirstResponder().map { $0 is UIWindow || $0 is UIScene || $0 is UIApplication || $0 is UIApplicationDelegate } ?? true if idle { becomeFirstResponder() }",
        "the claim takes the responder only from a chain root or nobody",
    );
}

#[test]
fn header_declares_frust_soft_backspace() {
    let header = squash(&code(&read(&format!(
        "{SOURCES}/CFrustFFI/include/frust_ffi.h"
    ))));
    assert_has(
        &header,
        "uint8_t frust_soft_backspace(void *handle);",
        "frust_ffi.h",
    );
}

#[test]
fn the_macro_exports_frust_soft_backspace() {
    let lib = code(&read("src/lib.rs"));
    assert_has(
        &squash(&lib),
        "pub unsafe extern \"C\" fn frust_soft_backspace(handle: *mut ::core::ffi::c_void) -> u8",
        "lib.rs macro",
    );
    let at = lib.find("fn frust_soft_backspace(").unwrap();
    let before = &lib[..at];
    assert_has(
        &before[before.len().saturating_sub(120)..],
        "#[unsafe(no_mangle)]",
        "frust_soft_backspace is exported unmangled",
    );
    assert_has(
        &code(&read("src/ffi_glue.rs")),
        "pub unsafe fn soft_backspace(",
        "glue body",
    );
}

#[test]
fn hardware_key_passes_no_focus_and_press_has_no_route_check() {
    let input = code(&read("src/app/input.rs"));
    let hardware_key = squash(body(&input, "pub(crate) fn hardware_key("));
    assert_has(
        &hardware_key,
        "KeyAction::Down => resolve_key(named_from_hid_usage(usage), typed, base, mods),",
        "the caller hands resolve_key only the key data and the modifiers",
    );
    assert!(
        !hardware_key.contains("focus"),
        "the caller reads nothing about focus: {hardware_key}"
    );
    let common = code(&read("../frust-shell-common/src/hardware_key.rs"));
    let press = squash(body(&common, "fn press("));
    assert!(
        !press.contains("route_press"),
        "every resolved press is delivered, with no route check: {press}"
    );
}
