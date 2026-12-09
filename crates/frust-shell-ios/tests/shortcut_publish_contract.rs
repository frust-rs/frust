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
fn a_live_handle_always_gets_a_snapshot_string() {
    let glue = squash(GLUE);
    let start = glue
        .find("pub unsafe fn shortcut_snapshot(")
        .expect("glue body");
    // Up to the next glue function.
    let end = glue[start + 1..]
        .find("pub unsafe fn ")
        .map_or(glue.len(), |at| start + 1 + at);
    let body = &glue[start..end];
    assert!(body.contains(
        "let Some(app) = (unsafe { handle_mut(handle) }) else { return std::ptr::null_mut(); };"
    ));
    assert!(
        body.contains("CString::new(app.shortcut_snapshot()).unwrap_or_else(|_| {"),
        "a failed conversion falls back instead of returning null"
    );
    assert!(body.contains("WARNED.call_once(|| {"), "warned once");
    assert!(body.contains("log::warn!("));
    assert!(
        body.contains("CString::default()"),
        "the fallback is the empty string"
    );
    assert_eq!(
        body.matches("std::ptr::null_mut()").count(),
        2,
        "null only as the guard default and for a dead handle"
    );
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

// The Swift half: `FrustViewController` lists the published set as key
// commands for the hold-Command overlay without delivering a chord twice.

const CONTROLLER: &str =
    include_str!("../platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustViewController.swift");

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

fn position(haystack: &str, needle: &str) -> usize {
    haystack
        .find(needle)
        .unwrap_or_else(|| panic!("missing `{needle}` in:\n{haystack}"))
}

#[test]
fn controller_overrides_key_commands_from_the_cache() {
    let ctl = code(CONTROLLER);
    let getter = squash(body(
        &ctl,
        "public override var keyCommands: [UIKeyCommand]?",
    ));
    assert!(getter.contains(
        "guard isViewLoaded, !shortcutCommands.isEmpty, !hostedTextInputHoldsKeys() else { return inherited }"
    ));
    assert!(getter.contains("let typing = forgeView.isFirstResponder"));
    assert!(getter.contains("typing ? shortcutCommandsWhileTyping : shortcutCommands"));
    assert!(
        getter.contains("super.keyCommands"),
        "inherited commands are kept"
    );
    assert!(
        !getter.contains("frust_shortcut_snapshot"),
        "the getter returns the cache; it never reads the snapshot"
    );
}

#[test]
fn the_cache_is_rebuilt_from_the_snapshot_only_when_the_generation_moves() {
    let ctl = code(CONTROLLER);
    let poll = body(&ctl, "private func pollShortcuts()");
    let read_gen = position(poll, "let generation = frust_shortcut_generation(handle)");
    let gate = position(
        poll,
        "guard generation != lastShortcutGeneration else { return }",
    );
    let store = position(poll, "lastShortcutGeneration = generation");
    let snapshot = position(poll, "frust_shortcut_snapshot(handle)");
    let free = position(poll, "frust_string_free(raw)");
    let rebuild = position(poll, "rebuildShortcutCommands(from: snapshot)");
    assert!(read_gen < gate && gate < store && store < snapshot);
    assert!(snapshot < free && free < rebuild);
    let tick = body(&ctl, "@objc private func renderFrame(");
    let render = position(tick, "frust_render_frame(handle,");
    let polled = position(tick, "pollShortcuts()");
    assert!(
        render < polled,
        "the generation is read after the paint publishes it"
    );
    assert_eq!(
        ctl.matches("pollShortcuts()").count(),
        2,
        "pollShortcuts is declared once and called only from renderFrame"
    );
    assert!(ctl.contains("private var lastShortcutGeneration: UInt64 = 0"));
}

#[test]
fn commands_are_built_from_the_snapshot_format() {
    let ctl = code(CONTROLLER);
    let build = squash(body(&ctl, "private func rebuildShortcutCommands("));
    assert!(build.contains("snapshot.split(separator: \"\\n\")"));
    assert!(build.contains("split(separator: \"\\t\", omittingEmptySubsequences: false)"));
    assert!(build.contains("guard fields.count == 5, let bits = Int(fields[2]) else { continue }"));
    for (bit, flag) in [
        ("1", ".control"),
        ("2", ".alternate"),
        ("4", ".shift"),
        ("8", ".command"),
    ] {
        assert!(
            build.contains(&format!(
                "if bits & {bit} != 0 {{ modifiers.insert({flag}) }}"
            )),
            "bit {bit} maps to {flag}"
        );
    }
    assert!(
        build.contains("guard let named = Self.shortcutNamedKeys[fields[1]] else { continue }")
    );
    assert!(build.contains("let title = group.isEmpty ? label : \"\\(group): \\(label)\""));
    assert!(build.contains(
        "action: #selector(performShortcutCommand(_:)), input: input, modifierFlags: modifiers, discoverabilityTitle: title"
    ));
    assert!(build.contains("Self.systemReservedChords.contains"));
    let unescape = squash(body(&ctl, "private static func unescapeShortcutField("));
    for escape in [
        "case \"t\": out.append(\"\\t\")",
        "case \"n\": out.append(\"\\n\")",
        "case \"r\": out.append(\"\\r\")",
    ] {
        assert!(unescape.contains(escape), "{escape}");
    }
}

#[test]
fn typing_keeps_only_command_or_control_chords_and_no_edit_chords() {
    let ctl = code(CONTROLLER);
    let safe = squash(body(&ctl, "private static func shortcutSafeWhileTyping("));
    assert!(safe.contains(
        "guard modifiers.contains(.command) || modifiers.contains(.control) else { return false }"
    ));
    assert!(safe.contains(
        "if modifiers == [.command], [\"c\", \"x\", \"v\", \"a\", \"z\"].contains(input) { return false }"
    ));
    let build = squash(body(&ctl, "private func rebuildShortcutCommands("));
    assert!(build.contains(
        "if Self.shortcutSafeWhileTyping(input: input, modifiers: modifiers) { whileTyping.append(command) }"
    ));
}

#[test]
fn the_action_checks_the_delivered_guard_before_the_key_path() {
    let ctl = code(CONTROLLER);
    let action = body(&ctl, "@objc private func performShortcutCommand(");
    let hosted = position(
        action,
        "guard let handle, !hostedTextInputHoldsKeys(), let input = sender.input else { return }",
    );
    let guard = position(
        action,
        "if pressAlreadyDelivered(input: input, modifiers: modifiers) {",
    );
    let skip = position(&action[guard..], "return") + guard;
    // Phase 4 is the glue's key-command press: a began that records no text echo.
    let down = position(action, "frust_key(handle, 4, code, flags, chars, chars)");
    let up = position(action, "frust_key(handle, 1, code, flags, chars, chars)");
    let record = position(action, "commandDeliveries.append(");
    assert!(
        hosted < guard && guard < skip && skip < down,
        "the guards return before any delivery"
    );
    assert!(
        down < up && up < record,
        "a press then a release, then recorded"
    );
    assert_eq!(action.matches("frust_key(").count(), 2);
}

#[test]
fn the_glue_reads_phase_4_as_a_key_command_press() {
    let glue = squash(GLUE);
    assert!(glue.contains("pub const KEY_COMMAND_PRESS_PHASE: u8 = 4;"));
    assert!(glue.contains("let key_command = phase == KEY_COMMAND_PRESS_PHASE;"));
    assert!(glue.contains("let code = if key_command { 0 } else { u32::from(phase) };"));
    assert!(
        glue.contains(
            "app.hardware_key(action, key_command, usage, modifier_flags, &typed, &base)"
        )
    );
}

#[test]
fn a_delivery_record_matches_only_a_command_for_the_same_physical_key() {
    let ctl = code(CONTROLLER);
    assert!(
        !ctl.contains("sameEventWindow"),
        "no 'any recent press' fallback: a record of another key never matches"
    );
    let matcher = squash(body(&ctl, "private static func command(input: String,"));
    // A named key is compared by HID usage.
    assert!(
        matcher.contains("if let named = shortcutUsageByInput[input] { return usage == named }")
    );
    // A character never matches a named key's press, and otherwise matches the
    // press's characters or charactersIgnoringModifiers, case-insensitively.
    assert!(matcher.contains("if shortcutInputByUsage[usage] != nil { return false }"));
    assert!(matcher.contains("let wanted = input.lowercased()"));
    assert!(matcher.contains("return !wanted.isEmpty && (typed == wanted || base == wanted)"));

    let record = squash(body(&ctl, "private func recordPressDelivery("));
    assert!(record.contains("typed: key.characters.lowercased(),"));
    assert!(record.contains("base: key.charactersIgnoringModifiers.lowercased(),"));
    assert!(record.contains("usage: usage,"));

    // Action after pressesBegan: a held press of the same key, by modifiers too.
    let delivered = squash(body(&ctl, "private func pressAlreadyDelivered("));
    assert!(delivered.contains("record.modifiers == modifiers && Self.command("));
    assert!(delivered.contains(
        "input: input, matchesUsage: record.usage, typed: record.typed, base: record.base)"
    ));
    assert!(!delivered.contains("time"), "no time-window match");

    // pressesBegan after the action: the same key, never just a recent one.
    let taken = squash(body(&ctl, "private func takeCommandDelivery("));
    assert!(taken.contains("let typed = key.characters.lowercased()"));
    assert!(taken.contains("let base = key.charactersIgnoringModifiers.lowercased()"));
    assert!(taken.contains(
        "record.modifiers == modifiers && record.time >= time && Self.command(input: record.input, matchesUsage: usage, typed: typed, base: base)"
    ));
    assert!(taken.contains("commandDeliveries.remove(at: index)"));
}

#[test]
fn presses_began_records_its_deliveries_and_skips_a_command_delivered_press() {
    let ctl = code(CONTROLLER);
    let began = body(&ctl, "override func pressesBegan(");
    let skip = position(
        began,
        "if takeCommandDelivery(for: key, pressedAt: press.timestamp) {",
    );
    let record = position(
        began,
        "recordPressDelivery(key, pressedAt: press.timestamp)",
    );
    let send = position(began, "sendKey(handle, phase: 0, key: key)");
    assert!(skip < record && record < send);
    let skipped = squash(&began[skip..record]);
    assert!(skipped.contains("swallowedUsages.insert(key.keyCode.rawValue)"));
    assert!(skipped.contains("commandDeliveredUsages.insert(key.keyCode.rawValue)"));
    assert!(skipped.contains("continue"));

    let ended = squash(body(&ctl, "override func pressesEnded("));
    assert!(ended.contains("forgetPressDelivery(key)"));
    assert!(ended.contains(
        "if commandDeliveredUsages.remove(key.keyCode.rawValue) == nil, let handle { _ = sendKey(handle, phase: 1, key: key) }"
    ));

    let clear = squash(body(&ctl, "private func clearKeyBookkeeping()"));
    for reset in [
        "pressDeliveries.removeAll()",
        "commandDeliveries.removeAll()",
        "commandDeliveredUsages.removeAll()",
    ] {
        assert!(clear.contains(reset), "{reset}");
    }
    assert!(
        squash(body(&ctl, "override func pressesCancelled(")).contains("clearKeyBookkeeping()")
    );
}

#[test]
fn key_commands_do_not_claim_priority_over_the_system() {
    let ctl = code(CONTROLLER);
    assert!(
        !ctl.contains("wantsPriorityOverSystemBehavior = true"),
        "listing needs no priority; it would take system text and focus keys"
    );
}
