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
    for rel in [VIEW, INPUT, HOSTED_VIEW] {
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

// ---------------------------------------------------------------------------
// Hosted surfaces: the view a frust subtree draws on inside a native sheet, its
// registry on `FrustViewHost` (reached from a plugin crate through the
// Objective-C runtime), and the controller's wiring.
// ---------------------------------------------------------------------------

const HOSTED_VIEW: &str =
    "platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustHostedSurfaceView.swift";
const HOST: &str = "platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustViewHost.swift";

/// `src` with every run of whitespace collapsed to one space.
fn squash(src: &str) -> String {
    src.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Byte offset of `needle` in `haystack`, failing with `what` when absent.
fn position(haystack: &str, needle: &str, what: &str) -> usize {
    haystack
        .find(needle)
        .unwrap_or_else(|| panic!("{what}: `{needle}` not found"))
}

#[test]
fn the_registry_is_reachable_by_stable_objc_names() {
    let host = squash(&code(&read(HOST)));
    for needle in [
        "@objc(FrustViewHost) final class FrustViewHost: NSObject {",
        "@objc(acquireHostedSurface:) static func acquireHostedSurface(_ surfaceId: UInt64) -> UIView? {",
        "@objc(releaseHostedSurface:) static func releaseHostedSurface(_ surfaceId: UInt64) {",
        "private var hostedSurfaces: [UInt64: FrustHostedSurfaceView] = [:]",
        "case \"hostedSurface\": applyHostedSurface(command)",
        "case \"disposeHostedSurface\": applyDisposeHostedSurface(command)",
    ] {
        assert!(host.contains(needle), "FrustViewHost.swift: `{needle}`");
    }
    // The instance calls beside the class-level ones.
    for signature in [
        "func acquireHostedSurface(_ surfaceId: UInt64) -> UIView? {",
        "func releaseHostedSurface(_ surfaceId: UInt64) {",
    ] {
        assert_eq!(host.matches(signature).count(), 2, "{signature}");
    }
    let view = squash(&code(&read(HOSTED_VIEW)));
    assert!(view.contains(
        "@objc(FrustHostedSurfaceView) final class FrustHostedSurfaceView: UIView, UIGestureRecognizerDelegate {"
    ));
    assert!(view.contains("@objc let surfaceId: UInt64"));
}

#[test]
fn acquire_answers_nil_until_the_op_built_the_view_and_release_keeps_it() {
    let host = code(&read(HOST));
    let acquire = body(
        &host,
        "\n    func acquireHostedSurface(_ surfaceId: UInt64) -> UIView? {",
    );
    let looked_up = position(
        acquire,
        "guard let view = hostedSurfaces[surfaceId] else { return nil }",
        "acquire",
    );
    let detached = position(acquire, "view.removeFromSuperview()", "acquire");
    assert!(looked_up < detached, "an unknown id answers nil first");
    assert!(acquire.contains("view.abandonGesture()"));
    let release = body(
        &host,
        "\n    func releaseHostedSurface(_ surfaceId: UInt64) {",
    );
    assert!(release.contains("guard let view = hostedSurfaces[surfaceId] else { return }"));
    assert!(release.contains("view.abandonGesture()"));
    assert!(release.contains("view.removeFromSuperview()"));
    assert!(
        !release.contains("hostedSurfaces.removeValue"),
        "a released view stays registered for a later acquire"
    );
    // The class-level calls go through every live host's instance calls.
    let class_acquire = body(&host, "static func acquireHostedSurface(");
    assert!(class_acquire.contains("entry.host?.acquireHostedSurface(surfaceId)"));
    let class_release = body(&host, "static func releaseHostedSurface(");
    assert!(class_release.contains("entry.host?.releaseHostedSurface(surfaceId)"));
}

#[test]
fn the_hosted_op_builds_one_view_per_id_with_its_adapter_and_the_dispose_drops_it() {
    let host = code(&read(HOST));
    let create = body(&host, "private func applyHostedSurface(");
    let known = position(
        create,
        "if let view = hostedSurfaces[surfaceId] {",
        "create",
    );
    let built = position(create, "FrustHostedSurfaceView(", "create");
    let adapter = position(create, "frust_hosted_init_accessibility(", "create");
    assert!(
        known < built && built < adapter,
        "one view per id, adapter before any placement"
    );
    assert!(
        create.contains("presentsWithTransaction: overlaysPresentWithTransaction"),
        "the hosted layer presents like the overlay layers"
    );
    // A replaced marker asks the host to report again.
    assert!(create.contains("if !drawable && !sized { view.reportAgain() }"));
    let dispose = body(&host, "private func applyDisposeHostedSurface(");
    let forgotten = position(
        dispose,
        "hostedSurfaces.removeValue(forKey: surfaceId)",
        "dispose",
    );
    let disposed = position(dispose, "view.dispose()", "dispose");
    let dropped = position(dispose, "frust_hosted_drop_accessibility(", "dispose");
    let kept = position(dispose, "disposedHostedSurfaces[", "dispose");
    assert!(forgotten < disposed && disposed < dropped && dropped < kept);
    let drain = body(&host, "private func releaseDisposedHostedSurfaces(");
    assert!(drain.contains("frust_hosted_take_released("));
    let poll = body(&host, "func poll(handle: UnsafeMutableRawPointer)");
    assert!(poll.contains("releaseDisposedHostedSurfaces(handle: handle)"));
}

#[test]
fn the_host_calls_the_hosted_ffi() {
    let host = squash(&code(&read(HOST)));
    for needle in [
        "frust_hosted_surface_changed( handle, surfaceId, Unmanaged.passUnretained(layer).toOpaque(), width, height, Float(scale), Float(keyboardOverlap))",
        "frust_hosted_surface_destroyed(handle, surfaceId)",
        "frust_dispatch_hosted_touch( handle, surfaceId, phase, Float(point.x), Float(point.y), &consumedX, &consumedY)",
        "onHostedTouch?(phase)",
    ] {
        assert!(host.contains(needle), "FrustViewHost.swift: `{needle}`");
    }
    // Teardown forgets the handle once every hosted view is withdrawn.
    let host = code(&read(HOST));
    let teardown = body(&host, "func teardown()");
    let disposed = position(teardown, "view.dispose()", "teardown");
    let forgotten = position(teardown, "handle = nil", "teardown");
    assert!(disposed < forgotten);
}

#[test]
fn the_header_declares_the_hosted_ffi() {
    let header = squash(&read(HEADER));
    for decl in [
        "void frust_hosted_surface_changed( void *handle, uint64_t surface_id, void *layer, uint32_t width, uint32_t height, float scale, float keyboard_overlap );",
        "uint8_t frust_hosted_surface_destroyed(void *handle, uint64_t surface_id);",
        "uint32_t frust_hosted_take_released(void *handle, void **layers, uint32_t capacity);",
        "void frust_dispatch_hosted_touch( void *handle, uint64_t surface_id, uint32_t phase, float x, float y, float *consumed_x, float *consumed_y );",
        "void frust_hosted_init_accessibility(void *handle, uint64_t surface_id, void *view);",
        "void frust_hosted_drop_accessibility(void *handle, uint64_t surface_id);",
    ] {
        assert!(header.contains(decl), "frust_ffi.h: `{decl}`");
    }
}

#[test]
fn the_hosted_view_reports_its_own_size_from_layout_and_window_changes() {
    let view = code(&read(HOSTED_VIEW));
    let layout = body(&view, "override func layoutSubviews()");
    let framed = position(layout, "metalLayer.frame = bounds", "layoutSubviews");
    let scaled = position(layout, "metalLayer.contentsScale = scale", "layoutSubviews");
    let reported = position(layout, "report()", "layoutSubviews");
    assert!(framed < reported && scaled < reported);
    let report = body(&view, "private func report(force: Bool = false)");
    assert!(report.contains("(bounds.width * scale).rounded()"));
    assert!(report.contains("(bounds.height * scale).rounded()"));
    assert!(report.contains("keyboardOverlap: keyboardOverlap()"));
    assert!(report.contains("host.hostedSurfaceChanged("));
    let window = body(&view, "override func didMoveToWindow()");
    assert!(window.contains("report()"));
    assert!(window.contains("scheduleWithdraw()"));
    // Leaving the window withdraws at the end of the turn, gesture first.
    let withdraw = body(&view, "private func withdraw()");
    let cancelled = position(withdraw, "cancelGesture()", "withdraw");
    let destroyed = position(
        withdraw,
        "host?.hostedSurfaceDestroyed(surfaceId)",
        "withdraw",
    );
    assert!(cancelled < destroyed);
    assert!(body(&view, "private func scheduleWithdraw()").contains("DispatchQueue.main.async"));
    // The layer is a non-opaque sublayer, never the backing layer.
    let init = body(
        &view,
        "init(surfaceId: UInt64, host: FrustViewHost, presentsWithTransaction: Bool)",
    );
    assert!(init.contains("layer.addSublayer(metalLayer)"));
    assert!(init.contains("metalLayer.isOpaque = false"));
    assert!(init.contains("metalLayer.presentsWithTransaction = presentsWithTransaction"));
    assert!(!view.contains("override class var layerClass"));
}

#[test]
fn the_keyboard_overlap_is_measured_against_the_hosted_view() {
    let view = code(&read(HOSTED_VIEW));
    let overlap = body(&view, "private func keyboardOverlap() -> CGFloat");
    assert!(overlap.contains("convert(frame, from: screen.coordinateSpace)"));
    assert!(overlap.contains("local.intersection(bounds)"));
    assert!(view.contains("UIResponder.keyboardWillChangeFrameNotification"));
    assert!(view.contains("UIResponder.keyboardWillHideNotification"));
    assert!(body(&view, "private func keyboardWillHide(").contains("keyboardScreenFrame = nil"));
}

#[test]
fn hosted_touches_forward_one_contact_and_a_cancel_always_ends_the_gesture() {
    let view = code(&read(HOSTED_VIEW));
    let began = body(&view, "override func touchesBegan(");
    let ended_first = position(began, "if gestureOpen { cancelGesture() }", "touchesBegan");
    let forwarded = position(
        began,
        "forward(phase: 0, at: touch.location(in: self))",
        "touchesBegan",
    );
    assert!(
        ended_first < forwarded,
        "a gesture left open ends before a new one"
    );
    assert!(body(&view, "override func touchesMoved(").contains("forwardMove(touch)"));
    assert!(
        body(&view, "override func touchesEnded(")
            .contains("forward(phase: 2, at: touch.location(in: self))")
    );
    assert!(body(&view, "override func touchesCancelled(").contains("cancelGesture()"));
    let cancel = body(&view, "func cancelGesture()");
    assert!(cancel.contains("forward(phase: 3, at: lastPoint)"));
    // A release from a caller inside a frust export cancels at the end of the turn.
    let abandon = body(&view, "func abandonGesture()");
    assert!(abandon.contains("DispatchQueue.main.async"));
    assert!(abandon.contains("forward(phase: 3, at: point)"));
    // Each move reaches frust once, whether the recognizer or the view sees it first.
    let forward_move = body(
        &view,
        "private func forwardMove(_ touch: UITouch) -> CGPoint",
    );
    assert!(
        forward_move
            .contains("if touch.timestamp == lastMoveTimestamp { return lastMoveConsumed }")
    );
    let dispose = body(&view, "func dispose()");
    let cancelled = position(dispose, "cancelGesture()", "dispose");
    let destroyed = position(
        dispose,
        "host?.hostedSurfaceDestroyed(surfaceId)",
        "dispose",
    );
    assert!(cancelled < destroyed);
}

#[test]
fn the_drag_recognizer_hands_a_drag_frust_did_not_scroll_to_the_sheet() {
    let view = code(&read(HOSTED_VIEW));
    let init = body(
        &view,
        "init(surfaceId: UInt64, host: FrustViewHost, presentsWithTransaction: Bool)",
    );
    assert!(init.contains("dragRecognizer.cancelsTouchesInView = false"));
    assert!(init.contains("dragRecognizer.delaysTouchesBegan = false"));
    assert!(init.contains("dragRecognizer.delegate = self"));
    assert!(init.contains("addGestureRecognizer(dragRecognizer)"));
    let wait = squash(body(
        &view,
        "shouldBeRequiredToFailBy otherGestureRecognizer: UIGestureRecognizer",
    ));
    assert!(wait.contains(
        "gestureRecognizer === dragRecognizer && otherGestureRecognizer is UIPanGestureRecognizer && otherGestureRecognizer.view !== self"
    ));
    assert!(view.contains("final class FrustHostedDragRecognizer: UIGestureRecognizer {"));
    assert!(view.contains("static let frustTouchSlop: CGFloat = 18"));
    let moved = body(
        &view,
        "override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {",
    );
    let asked = position(
        moved,
        "let consumed = forwardMove?(touch) ?? .zero",
        "recognizer",
    );
    let decided = position(
        moved,
        "state = (consumed.x != 0 || consumed.y != 0) ? .began : .failed",
        "recognizer",
    );
    assert!(
        asked < decided,
        "the decision reads frust's answer for that very move"
    );
    assert!(moved.contains("let slop = Self.frustTouchSlop + 1"));
}

#[test]
fn the_hosted_view_never_takes_the_responder() {
    let view = code(&read(HOSTED_VIEW));
    assert!(view.contains("override var canBecomeFirstResponder: Bool { false }"));
    assert!(!view.contains("becomeFirstResponder()"));
    // A hosted contact reconciles the keyboard on `forgeView` like a surface touch.
    let controller = code(&read(CONTROLLER));
    let wiring = body(&controller, "platformViewHost?.onHostedTouch = {");
    assert!(wiring.contains("self.syncImeFocus(userInitiated: true)"));
    assert!(wiring.contains("if phase == 0 { self.claimKeyResponderIfIdle() }"));
}

#[test]
fn a_hosted_field_converts_its_caret_and_anchor_out_of_its_surface() {
    let controller = code(&read(CONTROLLER));
    let sync = body(
        &controller,
        "private func syncImeFocus(userInitiated: Bool)",
    );
    assert!(sync.contains(r#"state["hostedSurface"] as? NSNumber"#));
    assert!(sync.contains("forgeView.imeHostedSurface ="));
    let toolbar = body(&controller, "private func syncSelectionToolbar()");
    assert!(toolbar.contains("forgeView.editMenuAnchor = forgeView.frustSpaceRect("));
    assert!(controller.contains("forgeView.hostedSurfaceView = {"));
    let input = code(&read(INPUT));
    let caret = body(
        &input,
        "private func caret(from state: [String: Any]) -> CGRect?",
    );
    assert!(caret.contains(r#"state["hostedSurface"] as? NSNumber"#));
    assert!(caret.contains("return frustSpaceRect(CGRect(x: x, y: y, width: w, height: h))"));
    let view = code(&read(VIEW));
    let convert = body(&view, "func frustSpaceRect(_ rect: CGRect) -> CGRect");
    assert!(convert.contains("hosted.convert(rect, to: self as UICoordinateSpace)"));
}

#[test]
fn the_controller_tears_hosted_views_down_before_destroy() {
    let controller = code(&read(CONTROLLER));
    let deinit = body(&controller, "deinit");
    let torn = position(deinit, "platformViewHost?.teardown()", "deinit");
    let destroyed = position(deinit, "frust_destroy(handle)", "deinit");
    assert!(torn < destroyed);
}

/// The Rust half of the dispose answer, read beside the Swift half.
const GLUE: &str = "src/ffi_glue.rs";

/// A disposed view whose layer Rust no longer holds is let go at its dispose:
/// the dispose's withdraw answers whether Rust still holds the layer, and only
/// a held one parks the view until the layer comes back.
#[test]
fn a_disposed_view_whose_layer_is_not_held_is_released_at_dispose() {
    let host = code(&read(HOST));
    let dispose = body(&host, "private func applyDisposeHostedSurface(");
    let answered = position(dispose, "let layerHeld = view.dispose()", "dispose");
    let released = position(dispose, "guard layerHeld else { return }", "dispose");
    let kept = position(dispose, "disposedHostedSurfaces[", "dispose");
    assert!(
        answered < released && released < kept,
        "a view parks only when Rust still holds its layer"
    );
    // Every place a disposed view is parked is behind that answer.
    let teardown = body(&host, "func teardown()");
    let held = position(teardown, "let layerHeld = view.dispose()", "teardown");
    let parked_if = position(teardown, "if layerHeld {", "teardown");
    let parked = position(teardown, "disposedHostedSurfaces[", "teardown");
    assert!(held < parked_if && parked_if < parked);
    assert_eq!(
        host.matches("disposedHostedSurfaces[").count(),
        2,
        "the dispose and the teardown are the only parking places"
    );
    // The answer is the export's, and no handle means nothing is held.
    let destroyed = body(
        &host,
        "func hostedSurfaceDestroyed(_ surfaceId: UInt64) -> Bool",
    );
    assert!(destroyed.contains("guard let handle else { return false }"));
    assert!(destroyed.contains("return frust_hosted_surface_destroyed(handle, surfaceId) != 0"));
    let view = code(&read(HOSTED_VIEW));
    let view_dispose = body(&view, "func dispose() -> Bool");
    assert!(view_dispose.contains("return host?.hostedSurfaceDestroyed(surfaceId) ?? false"));
    // A parked view leaves when its layer comes back.
    let drain = body(&host, "private func releaseDisposedHostedSurfaces(");
    assert!(drain.contains("disposedHostedSurfaces.removeValue(forKey: layer)"));
}

/// A sheet's close: the view leaves its window, its withdraw hands the layer
/// back while it is still registered (the drain ignores it there), then the
/// dispose's withdraw finds nothing held, so the view is let go at once
/// instead of waiting for a layer that will not come again.
#[test]
fn a_withdraw_on_leaving_the_window_then_a_dispose_ends_with_the_view_released() {
    let view = code(&read(HOSTED_VIEW));
    // Leaving the window withdraws through the same export, the view kept.
    let withdraw = body(&view, "private func withdraw()");
    assert!(withdraw.contains("host?.hostedSurfaceDestroyed(surfaceId)"));
    assert!(!withdraw.contains("disposed = true"));
    // The drain never touches a registered view: a layer handed back for one
    // is dropped from Rust's queue and nothing else happens.
    let host = code(&read(HOST));
    let drain = body(&host, "private func releaseDisposedHostedSurfaces(");
    assert!(!drain.contains("hostedSurfaces["));
    assert!(!drain.contains("hostedSurfaces.removeValue"));
    // Rust answers the dispose from the table under the withdraw's own lock:
    // after the hand-back was taken it holds nothing of the layer (pinned by
    // `ffi_support`'s `a_layer_handed_back_before_the_dispose_is_no_longer_held`).
    let glue = code(&read(GLUE));
    let withdraw_hosted = body(&glue, "fn withdraw_hosted(surface_id: u64) -> bool");
    let detached = position(
        withdraw_hosted,
        "table.detach(surface_id)",
        "withdraw_hosted",
    );
    let answered = position(
        withdraw_hosted,
        "table.holds_layer_of(surface_id)",
        "withdraw_hosted",
    );
    assert!(detached < answered);
    let export = body(
        &glue,
        "pub unsafe fn hosted_surface_destroyed(handle: *mut c_void, surface_id: u64) -> u8",
    );
    assert!(export.contains("let held = withdraw_hosted(surface_id);"));
    assert!(export.contains("u8::from(held)"));
    // So the dispose that follows lets the view go.
    let dispose = body(&host, "private func applyDisposeHostedSurface(");
    assert!(dispose.contains("guard layerHeld else { return }"));
}

// ---------------------------------------------------------------------------
// App-delegate callbacks forwarded to the plugins subscribed in Rust.
// ---------------------------------------------------------------------------

const APP_DELEGATE: &str =
    "platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustAppDelegate.swift";
const MACRO: &str = "src/lib.rs";

/// UIKit warns at launch when the background remote-notification method is
/// implemented without its background mode, so the delegate only answers for it
/// when the app declares that mode.
#[test]
fn the_background_notification_method_needs_its_background_mode() {
    let delegate = code(&read(APP_DELEGATE));
    let responds = squash(body(
        &delegate,
        "override func responds(to aSelector: Selector!) -> Bool",
    ));
    assert!(
        responds.contains(
            "#selector( UIApplicationDelegate.application(_:didReceiveRemoteNotification:fetchCompletionHandler:) )"
        ),
        "{responds}"
    );
    assert!(
        responds.contains("return Self.declaresRemoteNotificationMode"),
        "{responds}"
    );
    assert!(
        responds.contains("return super.responds(to: aSelector)"),
        "{responds}"
    );
    // The registration methods are answered as usual: the token path needs them.
    assert!(!responds.contains("RemoteNotifications"), "{responds}");

    let declared = body(
        &delegate,
        "static let declaresRemoteNotificationMode: Bool =",
    );
    assert!(
        declared.contains("object(forInfoDictionaryKey: \"UIBackgroundModes\")"),
        "{declared}"
    );
    assert!(
        declared.contains("contains(\"remote-notification\") ?? false"),
        "{declared}"
    );
}

#[test]
fn the_app_delegate_exports_agree_across_header_macro_and_glue() {
    let header = squash(&read(HEADER));
    let exports = squash(&code(&read(MACRO)));
    let glue = squash(&code(&read(GLUE)));
    for (decl, export, forward, body_fn) in [
        (
            "void frust_on_remote_notification_token(const uint8_t *token, uint32_t len);",
            "extern \"C\" fn frust_on_remote_notification_token(token: *const u8, len: u32) {",
            "$crate::ffi_glue::on_remote_notification_token(token, len)",
            "pub unsafe fn on_remote_notification_token(token: *const u8, len: u32) {",
        ),
        (
            "void frust_on_remote_notification_registration_failed(const char *error);",
            "extern \"C\" fn frust_on_remote_notification_registration_failed( error: *const ::core::ffi::c_char, ) {",
            "$crate::ffi_glue::on_remote_notification_registration_failed(error)",
            "pub unsafe fn on_remote_notification_registration_failed(error: *const c_char) {",
        ),
        (
            "void frust_on_remote_notification(const char *payload_json);",
            "extern \"C\" fn frust_on_remote_notification( payload_json: *const ::core::ffi::c_char, ) {",
            "$crate::ffi_glue::on_remote_notification(payload_json)",
            "pub unsafe fn on_remote_notification(payload_json: *const c_char) {",
        ),
    ] {
        assert!(header.contains(decl), "frust_ffi.h: `{decl}`");
        assert!(exports.contains(export), "ios_app!: `{export}`");
        assert!(exports.contains(forward), "ios_app!: `{forward}`");
        assert!(glue.contains(body_fn), "ffi_glue.rs: `{body_fn}`");
    }
}

#[test]
fn the_app_delegate_forwards_the_token_and_the_registration_failure() {
    let delegate = code(&read(APP_DELEGATE));
    let token = body(
        &delegate,
        "didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data",
    );
    assert!(
        token.contains("frust_on_remote_notification_token("),
        "{token}"
    );
    let failed = body(
        &delegate,
        "didFailToRegisterForRemoteNotificationsWithError error: Error",
    );
    assert!(
        failed.contains(
            "frust_on_remote_notification_registration_failed(error.localizedDescription)"
        ),
        "{failed}"
    );
}

/// The completion handler is called on every path, after the subscribers ran.
#[test]
fn the_app_delegate_always_completes_a_remote_notification_after_dispatch() {
    let delegate = code(&read(APP_DELEGATE));
    let received = body(
        &delegate,
        "fetchCompletionHandler completionHandler: @escaping (UIBackgroundFetchResult) -> Void",
    );
    let dispatched = position(received, "frust_on_remote_notification(json)", "received");
    let completed = position(received, "completionHandler(.noData)", "received");
    assert!(dispatched < completed);
    assert_eq!(received.matches("completionHandler(").count(), 1);
    assert!(!received.contains("return"), "{received}");
}

#[test]
fn every_app_delegate_method_is_open() {
    let delegate = squash(&code(&read(APP_DELEGATE)));
    assert_eq!(delegate.matches("func application(").count(), 5);
    assert_eq!(delegate.matches("open func application(").count(), 5);
}

/// `JSONSerialization` raises on a value it does not accept, so every leaf is
/// checked before serialising.
#[test]
fn the_notification_payload_is_filtered_before_serialising() {
    let delegate = code(&read(APP_DELEGATE));
    let string = body(&delegate, "private static func jsonString(");
    let filtered = position(string, "jsonValue(userInfo)", "jsonString");
    let serialised = position(string, "JSONSerialization.data(", "jsonString");
    assert!(filtered < serialised);
    let value = body(&delegate, "private static func jsonValue(");
    assert!(value.contains("JSONSerialization.isValidJSONObject([value]) ? value : nil"));
}

/// The launch hooks run inside `didFinishLaunching`, before it returns `true`.
#[test]
fn the_app_delegate_runs_the_launch_hooks_before_launch_ends() {
    let header = squash(&read(HEADER));
    assert!(header.contains("void frust_did_finish_launching(uint8_t remote_notification);"));
    let exports = squash(&code(&read(MACRO)));
    assert!(
        exports.contains("extern \"C\" fn frust_did_finish_launching(remote_notification: u8) {")
    );
    assert!(exports.contains("$crate::ffi_glue::did_finish_launching(remote_notification != 0)"));

    let delegate = code(&read(APP_DELEGATE));
    let launch = body(
        &delegate,
        "didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil",
    );
    let hooks = position(
        launch,
        "frust_did_finish_launching(launchOptions?[.remoteNotification] != nil ? 1 : 0)",
        "didFinishLaunching",
    );
    let returned = position(launch, "return true", "didFinishLaunching");
    assert!(hooks < returned);
    assert_eq!(launch.matches("return").count(), 1, "{launch}");
}

/// Subscribers hear the launch only after every hook ran, since the hooks are
/// what subscribes.
#[test]
fn the_launch_event_is_dispatched_after_the_hooks() {
    let glue = code(&read(GLUE));
    let launch = body(
        &glue,
        "pub fn did_finish_launching(remote_notification: bool)",
    );
    let hooks = position(launch, "run_launch_hooks(&info)", "did_finish_launching");
    let event = position(
        launch,
        "dispatch_app_delegate(AppDelegateEvent::DidFinishLaunching)",
        "did_finish_launching",
    );
    assert!(hooks < event);
}

/// A panic or a line logged inside a guarded export is lost unless the logger is
/// installed before the guard is entered.
#[test]
fn each_app_delegate_export_installs_the_logger_before_its_guard() {
    let glue = code(&read(GLUE));
    for signature in [
        "pub fn did_finish_launching(remote_notification: bool)",
        "pub unsafe fn on_remote_notification_token(",
        "pub unsafe fn on_remote_notification_registration_failed(",
        "pub unsafe fn on_remote_notification(",
    ] {
        let export = body(&glue, signature);
        let logger = position(export, "init_logger_once()", signature);
        let guarded = position(export, "guard(", signature);
        assert!(logger < guarded, "{signature}: {export}");
    }
}

#[test]
fn the_fetch_completion_exports_agree_across_header_macro_and_glue() {
    let header = squash(&read(HEADER));
    let exports = squash(&code(&read(MACRO)));
    let glue = squash(&code(&read(GLUE)));
    for (haystack, place, needle) in [
        (
            &header,
            "frust_ffi.h",
            "typedef void (*frust_fetch_completion_fn)(void *context, uint8_t result);",
        ),
        (
            &header,
            "frust_ffi.h",
            "void frust_offer_fetch_completion(frust_fetch_completion_fn completion, void *context);",
        ),
        (
            &header,
            "frust_ffi.h",
            "uint8_t frust_withdraw_fetch_completion(void);",
        ),
        (
            &exports,
            "ios_app!",
            "extern \"C\" fn frust_offer_fetch_completion( completion: ::core::option::Option<extern \"C\" fn(*mut ::core::ffi::c_void, u8)>, context: *mut ::core::ffi::c_void, ) {",
        ),
        (
            &exports,
            "ios_app!",
            "$crate::ffi_glue::offer_fetch(completion, context)",
        ),
        (
            &exports,
            "ios_app!",
            "extern \"C\" fn frust_withdraw_fetch_completion() -> u8 {",
        ),
        (
            &exports,
            "ios_app!",
            "$crate::ffi_glue::withdraw_fetch_offer()",
        ),
        (
            &glue,
            "ffi_glue.rs",
            "pub unsafe fn offer_fetch( completion: Option<extern \"C\" fn(*mut c_void, u8)>, context: *mut c_void, ) {",
        ),
        (
            &glue,
            "ffi_glue.rs",
            "pub fn withdraw_fetch_offer() -> u8 {",
        ),
        (
            &glue,
            "ffi_glue.rs",
            "offer_fetch_completion(BACKGROUND_COMPLETION_CAP,",
        ),
    ] {
        assert!(haystack.contains(needle), "{place}: `{needle}`");
    }
    let glue = code(&read(GLUE));
    for signature in [
        "pub unsafe fn offer_fetch(",
        "pub fn withdraw_fetch_offer()",
    ] {
        let export = body(&glue, signature);
        let logger = position(export, "init_logger_once()", signature);
        let guarded = position(export, "guard(", signature);
        assert!(logger < guarded, "{signature}: {export}");
    }
}

/// The offer surrounds the dispatch, and the handler Swift answers itself is
/// only the one nobody took, whose retain it then releases.
#[test]
fn the_app_delegate_offers_the_fetch_completion_around_the_dispatch() {
    let delegate = code(&read(APP_DELEGATE));
    let received = body(
        &delegate,
        "fetchCompletionHandler completionHandler: @escaping (UIBackgroundFetchResult) -> Void",
    );
    let retained = position(received, "Unmanaged.passRetained(", "received");
    let offered = position(
        received,
        "frust_offer_fetch_completion(finishFetch, context)",
        "received",
    );
    let dispatched = position(received, "frust_on_remote_notification(json)", "received");
    let untaken = position(
        received,
        "if frust_withdraw_fetch_completion() == 0 {",
        "received",
    );
    assert!(retained < offered && offered < dispatched && dispatched < untaken);
    let fallback = body(received, "if frust_withdraw_fetch_completion() == 0");
    assert!(fallback.contains(".release()"), "{fallback}");
    assert!(
        fallback.contains("completionHandler(.noData)"),
        "{fallback}"
    );

    let finish = body(&delegate, "let finishFetch: frust_fetch_completion_fn =");
    assert!(
        finish.contains("takeRetainedValue().answer(code)"),
        "{finish}"
    );
    let answer = body(&delegate, "func answer(_ code: UInt8)");
    let hop = position(answer, "DispatchQueue.main.async", "answer");
    let call = position(
        answer,
        "UIBackgroundFetchResult(rawValue: UInt(code))",
        "answer",
    );
    assert!(hop < call);
}
