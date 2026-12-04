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
        "every applyImeContentType call is followed by the keyboard type"
    );
    assert_eq!(sync.matches("applyImeContentType(").count(), 2);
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
