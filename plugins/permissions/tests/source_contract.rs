//! Source-scan contract for the Apple arm's threading rule: the iOS code is not
//! compiled by a host test run, so its order of calls is checked as text.

use std::fs;
use std::path::Path;

const RUST_APPLE: &str = "src/apple.rs";

fn read(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

/// The statement lines of the iOS definition of `name`, without blank lines,
/// comments and `use` declarations.
fn ios_statements<'a>(src: &'a str, name: &str) -> Vec<&'a str> {
    let head = format!("#[cfg(target_os = \"ios\")]\nfn {name}()");
    let start = src
        .find(&head)
        .unwrap_or_else(|| panic!("the iOS `{name}` not found"));
    // rustfmt closes a top-level function with the only unindented brace.
    let (body, _) = src[start + head.len()..]
        .split_once("\n}\n")
        .unwrap_or_else(|| panic!("`{name}` has no closing brace"));
    body.lines()
        .skip(1)
        .map(str::trim)
        .filter(|l| !(l.is_empty() || l.starts_with("//") || l.starts_with("use ")))
        .collect()
}

/// A notification status read parks the caller, so the main thread is refused
/// before the notification centre is looked up or any other platform call.
#[test]
fn ios_notification_calls_check_the_main_thread_first() {
    let src = read(RUST_APPLE).replace("\r\n", "\n");
    for name in ["notifications_status", "notifications_request"] {
        let statements = ios_statements(&src, name);
        assert_eq!(
            statements.first(),
            Some(&"reject_on_main_thread()?;"),
            "{name}: the main-thread check must be the first statement"
        );
    }
}
