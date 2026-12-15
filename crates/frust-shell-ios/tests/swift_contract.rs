//! Source-scan contract for the iOS text-input view's accessibility surface, because no
//! cargo gate compiles Swift. `FrustView` is the `UITextInput` responder and keeps the
//! focused field's real text in `mirror`; it must never report that text to accessibility
//! (a password field would be read in clear). The accesskit nodes are the source of text.

use std::fs;
use std::path::Path;

const VIEW: &str = "platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustView.swift";
const INPUT: &str = "platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustTextInput.swift";

fn read(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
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

/// The brace-matched body following the first occurrence of `signature` in `src`.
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

#[test]
fn accessibility_value_override_returns_nil() {
    let view = code(&read(VIEW));
    let b = body(&view, "override var accessibilityValue: String?");
    let getter = body(b, "get");
    assert_eq!(
        getter.trim_matches(|c: char| c == '{' || c == '}').trim(),
        "nil"
    );
}

#[test]
fn view_claims_no_keyboard_key_trait() {
    let view = code(&read(VIEW));
    let b = body(
        &view,
        "override var accessibilityTraits: UIAccessibilityTraits",
    );
    let getter = body(b, "get");
    assert!(getter.contains(".subtracting(.keyboardKey)"), "{getter}");
    assert!(!view.contains("accessibilityTraits = .keyboardKey"));
    assert!(!view.contains("accessibilityTraits.insert"));
}

#[test]
fn mirror_never_reaches_an_accessibility_property() {
    for rel in [VIEW, INPUT] {
        for line in code(&read(rel)).lines() {
            let assigns_a11y = line.contains("accessibilityValue")
                || line.contains("accessibilityLabel")
                || line.contains("accessibilityHint")
                || line.contains("accessibilityAttributedValue");
            if assigns_a11y && line.contains('=') && !line.contains("override var") {
                assert!(
                    !line.contains("mirror") && !line.contains("text(in"),
                    "{rel}: accessibility property fed from the mirror: {line}"
                );
            }
        }
    }
}

#[test]
fn is_accessibility_element_is_not_overridden_in_swift() {
    for rel in [VIEW, INPUT] {
        let src = code(&read(rel));
        assert!(
            !src.contains("isAccessibilityElement"),
            "{rel}: the accesskit adapter owns `isAccessibilityElement`"
        );
    }
}

const CONTROLLER: &str =
    "platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustViewController.swift";
const HEADER: &str = "platform/ios/FrustEmbedding/Sources/CFrustFFI/include/frust_ffi.h";

#[test]
fn insert_text_routes_a_lone_return_before_touching_the_mirror() {
    let input = code(&read(INPUT));
    let b = body(&input, "func insertText(_ text: String)");
    let action = b
        .find("performReturnAction()")
        .expect("insertText routes the Return through the shared helper");
    let write = b
        .find("mirror.replaceCharacters")
        .expect("insertText writes the mirror");
    assert!(
        action < write,
        "the Return action must come before the mirror write"
    );
    assert!(
        b[action..write].contains("return"),
        "the lone-Return branch must `return` before the mirror write"
    );
    assert!(
        b[..action].contains("markedRange.location == NSNotFound"),
        "the lone-Return branch must be guarded by the no-marked-text check"
    );
    let helper = body(&input, "func performReturnAction()");
    assert!(helper.contains("imeAction?(0)"));
}

#[test]
fn controller_reads_the_keyboard_type_key() {
    let controller = code(&read(CONTROLLER));
    assert!(controller.contains(r#"state["keyboardType"] as? String"#));
    assert!(controller.contains("lastAppliedKeyboardType"));
    let b = body(&controller, "func applyImeKeyboardType(");
    for mapping in [
        ".numberPad",
        ".decimalPad",
        ".numbersAndPunctuation",
        ".phonePad",
        ".emailAddress",
        ".URL",
        ".default",
    ] {
        assert!(b.contains(mapping), "missing mapping {mapping}");
    }
    let sync = body(&controller, "func syncImeFocus(userInitiated: Bool)");
    assert_eq!(
        sync.matches("applyImeKeyboardType(").count(),
        2,
        "every applyImeHints call is followed by the keyboard type"
    );
    assert_eq!(sync.matches("applyImeHints(").count(), 2);
}

#[test]
fn a_keyboard_type_change_takes_the_responder_cycle() {
    let controller = code(&read(CONTROLLER));
    let sync = body(&controller, "func syncImeFocus(userInitiated: Bool)");
    assert!(
        sync.contains("keyboardType != lastAppliedKeyboardType"),
        "a changed keyboard type must be detected"
    );
    let change = sync
        .find("|| keyboardType != lastAppliedKeyboardType")
        .expect("mid-session change test includes the keyboard type");
    let cycle = sync[change..]
        .find("resignFirstResponder()")
        .expect("the change branch resigns");
    assert!(sync[change + cycle..].contains("becomeFirstResponder()"));
    assert!(!sync.contains("reloadInputViews()"));
    assert!(sync.contains("lastAppliedKeyboardType = nil"));
}

#[test]
fn the_done_accessory_routes_through_ime_action() {
    let view = code(&read(VIEW));
    assert!(view.contains("var showsDoneAccessory = false"));
    let accessory = body(&view, "override var inputAccessoryView: UIView?");
    assert!(accessory.contains("showsDoneAccessory"));
    assert!(accessory.contains("suppressSoftKeyboard"));
    let done = body(&view, "func doneAccessoryTapped()");
    assert!(done.contains("performReturnAction()"));
    let input = code(&read(INPUT));
    assert!(body(&input, "func performReturnAction()").contains("imeAction?(0)"));
}

#[test]
fn header_declares_ime_action() {
    assert!(read(HEADER).contains("frust_ime_action("));
}

#[test]
fn header_declares_display_feature_exports() {
    let header = read(HEADER);
    assert!(header.contains("frust_set_display_features("));
    assert!(header.contains("frust_set_vertical_bar_edge("));
}

#[test]
fn controller_wires_ime_action_to_the_export() {
    let controller = code(&read(CONTROLLER));
    assert!(controller.contains("forgeView.imeAction"));
    assert!(controller.contains("frust_ime_action("));
}

/// True when `code` names `UIScreen`, then (whitespace allowed) a dot, then
/// (whitespace allowed) `main` or `screens` as a whole identifier.
fn reads_uiscreen_global(code: &str) -> bool {
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    let mut from = 0;
    while let Some(at) = code[from..].find("UIScreen") {
        let start = from + at;
        let end = start + "UIScreen".len();
        from = end;
        if code[..start].chars().next_back().is_some_and(is_ident) {
            continue;
        }
        let rest = code[end..].trim_start();
        let Some(rest) = rest.strip_prefix('.') else {
            continue;
        };
        let rest = rest.trim_start();
        for name in ["main", "screens"] {
            if let Some(after) = rest.strip_prefix(name)
                && !after.chars().next().is_some_and(is_ident)
            {
                return true;
            }
        }
    }
    false
}

fn swift_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("reading {}: {e}", dir.display())) {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            swift_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "swift") {
            out.push(path);
        }
    }
}

/// The scene can move between two screens (folding iPhone) while `UIScreen.main`
/// keeps reporting the outer one, so no host source may read it.
#[test]
fn no_host_source_reads_uiscreen_main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("platform/ios/FrustEmbedding/Sources/FrustEmbedding");
    let mut files = Vec::new();
    swift_files(&dir, &mut files);
    assert!(
        !files.is_empty(),
        "no Swift sources under {}",
        dir.display()
    );
    for path in files {
        let src = code(&fs::read_to_string(&path).expect("read"));
        assert!(
            !reads_uiscreen_global(&src),
            "{} reads UIScreen.main or UIScreen.screens",
            path.display()
        );
    }
}

#[test]
fn uiscreen_matcher_catches_spaced_and_screens_forms() {
    for hit in [
        "UIScreen.main",
        "UIScreen .main",
        "UIScreen\n    .main",
        "UIScreen.screens.first",
        "let s = UIScreen . main.scale",
    ] {
        assert!(reads_uiscreen_global(hit), "should match: {hit:?}");
    }
    for miss in [
        "UIScreen.self",
        "view.window?.windowScene?.screen",
        "UIScreen.mainLoop",
        "myUIScreen.main",
        "UIScreen.screensaver",
    ] {
        assert!(!reads_uiscreen_global(miss), "should not match: {miss:?}");
    }
}

#[test]
fn status_bar_style_follows_the_app_brightness() {
    let controller = code(&read(CONTROLLER));
    let style = body(
        &controller,
        "override var preferredStatusBarStyle: UIStatusBarStyle",
    );
    assert!(style.contains("appIsDark"), "{style}");
    assert!(style.contains(".lightContent"), "{style}");
    assert!(style.contains(".darkContent"), "{style}");
    assert!(style.contains(".default"), "{style}");
    let poll = body(&controller, "func pollAppBrightness()");
    assert!(poll.contains("frust_app_is_dark("), "{poll}");
    assert!(
        poll.contains("setNeedsStatusBarAppearanceUpdate()"),
        "{poll}"
    );
    assert!(poll.contains("forgeView.keyboardAppearance"), "{poll}");
    assert!(
        !poll.contains("resignFirstResponder()"),
        "a brightness change must not cycle the responder"
    );
    let tick = body(&controller, "func renderFrame(");
    assert!(tick.contains("pollAppBrightness()"), "{tick}");
}

#[test]
fn view_declares_keyboard_appearance() {
    let view = code(&read(VIEW));
    assert!(view.contains("var keyboardAppearance: UIKeyboardAppearance = .default"));
}

#[test]
fn no_swift_file_overrides_the_user_interface_style() {
    for rel in [VIEW, CONTROLLER] {
        assert!(
            !read(rel).contains("overrideUserInterfaceStyle"),
            "{rel}: overriding the style would misreport the platform brightness"
        );
    }
}

#[test]
fn header_declares_app_is_dark() {
    assert!(read(HEADER).contains("uint8_t frust_app_is_dark(void *handle);"));
}

/// UIKit tracks the reserved regions a view reads inside `updateConstraints()` and re-runs
/// it when they change; a fold going flat <-> partially open moves nothing else, so the read
/// must happen in that pass, before `super`.
#[test]
fn view_reads_display_features_inside_update_constraints() {
    let view = code(&read(VIEW));
    let b = body(&view, "override func updateConstraints()");
    let hook = b
        .find("onUpdateConstraints?()")
        .expect("updateConstraints calls the controller hook");
    let sup = b
        .find("super.updateConstraints()")
        .expect("updateConstraints calls super");
    assert!(hook < sup, "the hook must run before super: {b}");
    assert!(view.contains("var onUpdateConstraints: (() -> Void)?"));
    // A view without constraints never gets an `updateConstraints()` pass otherwise.
    assert!(view.contains("override class var requiresConstraintBasedLayout: Bool { true }"));
}

#[test]
fn controller_pushes_display_features_and_the_vertical_bar_edge() {
    let controller = code(&read(CONTROLLER));
    let features = body(&controller, "func pushDisplayFeatures()");
    assert!(
        features.contains("frust_set_display_features("),
        "{features}"
    );
    assert!(features.contains("#available(iOS 27.1, *)"), "{features}");
    assert!(features.contains("#if compiler(>="), "{features}");
    let division = features
        .find("kind: .division")
        .expect("divisions are read");
    let occlusion = features
        .find("kind: .occlusion")
        .expect("occlusions are read");
    assert!(division < occlusion, "divisions must be packed first");
    assert!(features.contains(".includeInactive"), "{features}");
    assert!(features.contains("withUnsafeBufferPointer"), "{features}");
    // The first constraints pass runs before `frust_init`; reading there is what
    // starts UIKit's tracking, so the handle check must follow the reads.
    let guard_at = features
        .find("guard let handle")
        .expect("pushDisplayFeatures checks the handle");
    assert!(
        occlusion < guard_at,
        "regions must be read before the handle check"
    );

    let edge = body(&controller, "func pushVerticalBarEdge()");
    assert!(edge.contains("frust_set_vertical_bar_edge("), "{edge}");
    assert!(edge.contains("#available(iOS 27.1, *)"), "{edge}");
    assert!(edge.contains("#if compiler(>="), "{edge}");
    assert!(
        edge.contains("effectiveUserInterfaceLayoutDirection"),
        "{edge}"
    );
    let trait_read = edge.find("verticalBarEdge").expect("the trait is read");
    let edge_guard = edge
        .find("guard let handle")
        .expect("pushVerticalBarEdge checks the handle");
    assert!(
        trait_read < edge_guard,
        "the trait must be read before the handle check"
    );

    let hook = body(&controller, "forgeView.onUpdateConstraints =");
    assert!(hook.contains("pushDisplayFeatures()"), "{hook}");
    assert!(hook.contains("pushVerticalBarEdge()"), "{hook}");
    let layout = body(&controller, "override func viewDidLayoutSubviews()");
    assert!(layout.contains("pushDisplayFeatures()"), "{layout}");
    assert!(layout.contains("pushVerticalBarEdge()"), "{layout}");
    let traits = body(&controller, "override func traitCollectionDidChange(");
    assert!(traits.contains("pushVerticalBarEdge()"), "{traits}");
    let surface = body(&controller, "func updateSurface()");
    assert!(surface.contains("pushDisplayFeatures()"), "{surface}");
    assert!(
        surface.contains("view.setNeedsUpdateConstraints()"),
        "{surface}"
    );
    assert!(
        surface.contains("view.updateConstraintsIfNeeded()"),
        "{surface}"
    );
}

/// The Swift packer and the Rust decoder must agree on the pack layout and the codes.
#[test]
fn display_feature_pack_layout_and_codes_match_the_rust_decoder() {
    let controller = code(&read(CONTROLLER));
    let features = body(&controller, "func pushDisplayFeatures()");
    let append = body(features, "func append(");
    // Mirrors `frust_shell_common::DISPLAY_FEATURE_STRIDE` (10); this test cannot
    // depend on that crate, which `ffi_support.rs` pins with its own unit test.
    let stride = 10;
    let appended = append
        .split("values += [")
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .expect("append adds the packed floats to `values`");
    let n = appended
        .split(',')
        .filter(|item| !item.trim().is_empty())
        .count();
    // `region.isActive ? 1 : 0` and `Float(...)` calls hold no commas.
    assert_eq!(n, stride, "append must push {stride} values: {append}");
    for rect in ["f.minX", "f.minY", "f.width", "f.height"] {
        assert!(append.contains(rect), "the frame is packed via {rect}");
    }
    assert!(!append.contains("origin"), "pack minX/minY, not origin");
    assert!(features.contains("for region in divisions { append(region, kind: 0) }"));
    assert!(features.contains("for region in occlusions { append(region, kind: 1) }"));

    let header = read(HEADER);
    assert!(
        header.contains("kind: 0 = fold, 1 = cutout"),
        "the header names the kind codes"
    );
    assert!(
        header.contains("0 = none, 1 = left, 2 = right"),
        "the header names the edge codes"
    );
}

#[test]
fn trait_change_pushes_the_bar_edge_only_with_a_loaded_view() {
    let controller = code(&read(CONTROLLER));
    let b = body(&controller, "func traitCollectionDidChange(");
    assert!(
        b.contains("if isViewLoaded { pushVerticalBarEdge() }"),
        "{b}"
    );
}

#[test]
fn view_declares_the_soft_backspace_closure_and_empty_backspace_flag() {
    let view = code(&read(VIEW));
    assert!(
        view.contains("var onSoftBackspace: (() -> [String: Any]?)?"),
        "closure property returns the post-key editing state"
    );
    assert!(
        view.contains("var reportsEmptyBackspace: Bool = false"),
        "stored flag defaults to false"
    );
}

#[test]
fn controller_wires_soft_backspace_and_reads_the_state_back() {
    let controller = code(&read(CONTROLLER));
    let wire = body(&controller, "forgeView.onSoftBackspace =");
    let call_at = wire
        .find("frust_soft_backspace(handle)")
        .unwrap_or_else(|| panic!("{wire}"));
    let read_at = wire
        .find("return self.fetchImeState()")
        .unwrap_or_else(|| panic!("the state is read back: {wire}"));
    assert!(call_at < read_at, "{wire}");
}

#[test]
fn empty_backspace_flag_derives_from_the_last_applied_hints() {
    let controller = code(&read(CONTROLLER));
    let record = body(&controller, "private var lastAppliedHints: ImeHintFlags?");
    assert!(
        record.contains(
            "forgeView.reportsEmptyBackspace = lastAppliedHints?.emptyBackspace ?? false"
        ),
        "{record}"
    );
    assert_eq!(
        controller.matches("reportsEmptyBackspace = ").count(),
        1,
        "the record's observer is the flag's only writer"
    );
    let sync = body(&controller, "func syncImeFocus(userInitiated: Bool)");
    assert!(sync.contains("lastAppliedHints = nil"));
    assert_eq!(sync.matches("lastAppliedHints = hints").count(), 2);
}

#[test]
fn hint_flags_are_read_from_the_wire_and_fail_closed() {
    let controller = code(&read(CONTROLLER));
    let sync = body(&controller, "func syncImeFocus(userInitiated: Bool)");
    assert!(
        !sync.contains("contentType"),
        "no content-type string is read"
    );
    for flag in [
        "secret",
        "autocorrect",
        "suggestions",
        "learning",
        "smartPunctuation",
        "autocapitalize",
        "emptyBackspace",
        "passwordAutofill",
    ] {
        assert!(
            sync.contains(&format!("state[\"{flag}\"] as? Bool")),
            "{flag}"
        );
    }
    assert!(
        sync.contains("secret: (state[\"secret\"] as? Bool) ?? true"),
        "a missing secret flag reads as secret"
    );
    assert!(
        sync.contains("passwordAutofill: (state[\"passwordAutofill\"] as? Bool) ?? false"),
        "a missing passwordAutofill flag reads as no password autofill"
    );
}

#[test]
fn password_autofill_is_part_of_the_compared_hints() {
    let controller = code(&read(CONTROLLER));
    let flags = body(&controller, "fileprivate struct ImeHintFlags: Equatable");
    assert!(flags.contains("var passwordAutofill: Bool"), "{flags}");
    // A change re-arms through the whole-struct compare, like any other flag.
    let sync = body(&controller, "func syncImeFocus(userInitiated: Bool)");
    assert!(sync.contains("hints != lastAppliedHints"), "{sync}");
}

#[test]
fn each_trait_is_set_from_its_own_flag() {
    let controller = code(&read(CONTROLLER));
    let b = body(
        &controller,
        "private func applyImeHints(_ hints: ImeHintFlags)",
    );
    for line in [
        "forgeView.isSecureTextEntry = hints.secret",
        "let secretContentType: UITextContentType = hints.passwordAutofill ? .password : .oneTimeCode",
        "forgeView.textContentType = hints.secret ? secretContentType : nil",
        "forgeView.autocorrectionType = hints.autocorrect ? .yes : .no",
        "forgeView.spellCheckingType = hints.autocorrect ? .default : .no",
        "forgeView.smartQuotesType = hints.smartPunctuation ? .default : .no",
        "forgeView.smartDashesType = hints.smartPunctuation ? .default : .no",
        "forgeView.smartInsertDeleteType = hints.smartPunctuation ? .default : .no",
        "forgeView.autocapitalizationType = hints.autocapitalize ? .sentences : .none",
        "if hints.secret || !hints.suggestions {",
    ] {
        assert!(b.contains(line), "{line}: {b}");
    }
    assert!(
        !b.contains("!hints.secret &&"),
        "secret never exempts a field: {b}"
    );
}

#[test]
fn a_secret_field_has_every_assistance_trait_off() {
    let controller = code(&read(CONTROLLER));
    let b = body(
        &controller,
        "private func applyImeHints(_ hints: ImeHintFlags)",
    );
    let condition = "if hints.secret || !hints.suggestions {";
    let at = b
        .find(condition)
        .unwrap_or_else(|| panic!("the full-suppression branch covers secret: {b}"));
    let branch = body(&b[at..], condition);
    for line in [
        "forgeView.autocorrectionType = .no",
        "forgeView.spellCheckingType = .no",
        "forgeView.smartQuotesType = .no",
        "forgeView.smartDashesType = .no",
        "forgeView.smartInsertDeleteType = .no",
        "forgeView.autocapitalizationType = .none",
    ] {
        assert!(branch.contains(line), "{line}: {branch}");
    }
    // The branch is the last write: nothing after it turns a trait back on.
    let after = &b[at + condition.len() + branch.len() - 1..];
    assert_eq!(after.trim(), "}", "{after}");
}

#[test]
fn delete_backward_reports_only_when_nothing_is_deleted() {
    let input = code(&read(INPUT));
    let b = body(&input, "func deleteBackward()");
    assert_eq!(b.matches("onSoftBackspace?()").count(), 1, "{b}");
    let guard_at = b
        .find("selectedRange.location == 0")
        .expect("caret-0 guard");
    let call_at = b.find("onSoftBackspace?()").unwrap();
    let delete_at = b.find("} else if selectedRange.length > 0").unwrap();
    assert!(guard_at < call_at && call_at < delete_at, "{b}");
    assert!(b.contains("markedRange.location == NSNotFound"), "{b}");
    assert!(
        b[..call_at].contains("markedRange.length == 0"),
        "a zero-length marked range counts as no marked text: {b}"
    );

    // The nothing-to-delete branch adopts the state Rust publishes after the
    // key and returns: the pre-key mirror never reaches `syncToRust()`.
    let report = &b[call_at..delete_at];
    let reconcile_at = report
        .find("reconcileMirror(to: state)")
        .unwrap_or_else(|| panic!("reconciles from the returned state: {report}"));
    assert!(
        report.contains(r#"(state["active"] as? Bool) == true"#),
        "{report}"
    );
    assert!(report[reconcile_at..].contains("return"), "{report}");
    assert!(!report.contains("syncToRust()"), "{report}");

    // The branches that delete still push the edited mirror.
    let deletes = &b[delete_at..];
    assert_eq!(
        deletes.matches("mirror.replaceCharacters").count(),
        2,
        "{b}"
    );
    assert!(deletes.contains("syncToRust()"), "the delete branches sync");
}

#[test]
fn empty_marked_text_leaves_no_marked_range() {
    let input = code(&read(INPUT));
    let b = body(&input, "func setMarkedText(");
    let write_at = b
        .find("markedRange =")
        .expect("setMarkedText writes markedRange");
    let write = &b[write_at..];
    assert!(
        write.contains("markedLength == 0") && write.contains("NSRange(location: NSNotFound"),
        "an empty marked string must reset markedRange to NSNotFound: {b}"
    );
}

#[test]
fn has_text_consults_the_empty_backspace_flag() {
    let input = code(&read(INPUT));
    assert!(
        input.contains("var hasText: Bool { reportsEmptyBackspace || mirror.length > 0 }"),
        "hasText"
    );
}

#[test]
fn presses_began_makes_no_soft_backspace_call() {
    let controller = code(&read(CONTROLLER));
    let b = body(&controller, "func pressesBegan(");
    assert!(
        !b.contains("soft_backspace") && !b.contains("onSoftBackspace"),
        "{b}"
    );
}

#[test]
fn focus_epoch_compare_runs_in_the_steady_branch_before_reconcile() {
    let controller = code(&read(CONTROLLER));
    let sync = body(&controller, "func syncImeFocus(userInitiated: Bool)");
    assert!(
        sync.contains(r#"state["focusEpoch"]"#),
        "the epoch is parsed"
    );
    // The steady-active branch is the last `else`, after the trait-change branch.
    let steady = sync.rfind("} else {").expect("steady-active branch");
    let steady = &sync[steady..];
    let compare = steady
        .find("focusEpoch != lastAppliedFocusEpoch")
        .expect("the epoch compare is in the steady-active branch");
    let discard = steady
        .find("discardCompositionAndReseed(from: state)")
        .expect("a focus move discards the composition and reseeds");
    let reconcile = steady
        .find("forgeView.reconcileMirror(to: state)")
        .expect("the same-editable path still reconciles");
    assert!(compare < discard && discard < reconcile);
    assert!(
        !steady[..discard].contains("reconcileMirror"),
        "nothing reconciles before the epoch compare"
    );
    assert!(sync.contains("lastAppliedFocusEpoch = nil"));
}

#[test]
fn focus_move_reseeds_the_marked_range_from_the_new_state_before_any_push() {
    let input = code(&read(INPUT));
    let discard = body(&input, "func discardCompositionAndReseed(from state");
    assert!(
        discard.contains("seedMirror(from: state)"),
        "the mirror is reseeded"
    );
    assert!(
        !discard.contains("markedRange ="),
        "the marked range follows the new field's state through seedMirror"
    );
    let seed_mirror = body(&input, "func seedMirror(from state");
    assert!(seed_mirror.contains("markedRange = marked(from: state)"));
    assert!(!discard.contains("syncToRust"), "nothing is pushed to Rust");
    assert!(!discard.contains("unmarkText"), "unmarkText pushes to Rust");
    for call in [
        "textWillChange(self)",
        "textDidChange(self)",
        "selectionWillChange(self)",
        "selectionDidChange(self)",
    ] {
        assert!(discard.contains(call), "{call} notifies UIKit");
    }
}

#[test]
fn same_epoch_keeps_the_composition_early_return() {
    let input = code(&read(INPUT));
    let reconcile = body(&input, "func reconcileMirror(to state");
    let guard = reconcile
        .find("guard markedRange.location == NSNotFound else { return }")
        .expect("composition early return");
    assert!(
        guard
            < reconcile
                .find("applyReconciled(state)")
                .expect("reconciles")
    );
}
