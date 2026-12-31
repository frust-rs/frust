//! The panic hook: a Rust panic reaches logcat with its message and location.
//!
//! The release profile builds with `panic = "abort"`, so an unhandled panic ends the process
//! with a bare SIGABRT and the default hook's stderr output goes nowhere on Android. The hook
//! installed here logs one line at error priority under the `frust` tag, then chains to the hook
//! that was in place before it (the default one, or whatever an app or test installed), so
//! the abort (or, in a debug build, the unwind that `frust_shell_common::guard` catches) follows
//! exactly as before.
//!
//! The line is `frust: panic at <file>:<line>:<col> on thread '<name>': <message>`. The message
//! is the payload when it is a `&str` or `String`, else a fixed placeholder, and it is cut at
//! [`MAX_PAYLOAD_BYTES`]. The formatting is pure and host-tested; [`install_once`] is called
//! from `JNI_OnLoad`, right after the logger comes up.
//!
//! The hook logs the panic message as well as the location, in every build mode, so a panic
//! message that embeds user data reaches the device log; apps should not put secrets in panic
//! messages. The hook is installed once when the shell's logger is initialised; an app that
//! later calls `std::panic::set_hook` replaces it unless it chains with `take_hook`.

use std::any::Any;
use std::panic::{self, PanicHookInfo};
use std::sync::Once;

/// The longest payload kept; a longer one is cut on a char boundary and marked.
pub(crate) const MAX_PAYLOAD_BYTES: usize = 1024;

/// Stands in for a payload that is neither `&str` nor `String`.
pub(crate) const NON_STRING_PAYLOAD: &str = "<non-string panic payload>";

/// The thread name when the panicking thread has none.
const UNNAMED_THREAD: &str = "<unnamed>";

/// The location text when the panic carries none.
const UNKNOWN_LOCATION: &str = "<unknown location>";

/// The payload as text: `&str` and `String` verbatim, anything else the placeholder. Newlines and
/// carriage returns become a literal `\n` and `\r` so the report stays one logcat line, and the
/// result is truncated.
fn payload_text(payload: &(dyn Any + Send)) -> String {
    let raw = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or(NON_STRING_PAYLOAD);
    let mut out = String::with_capacity(raw.len().min(MAX_PAYLOAD_BYTES) + 16);
    for ch in raw.chars() {
        let escape = match ch {
            '\n' => Some("\\n"),
            '\r' => Some("\\r"),
            _ => None,
        };
        let add = escape.map_or(ch.len_utf8(), str::len);
        if out.len() + add > MAX_PAYLOAD_BYTES {
            out.push_str("...");
            break;
        }
        match escape {
            Some(escape) => out.push_str(escape),
            None => out.push(ch),
        }
    }
    out
}

/// The one-line report for a panic.
pub(crate) fn format_panic(
    location: Option<(&str, u32, u32)>,
    thread: Option<&str>,
    payload: &(dyn Any + Send),
) -> String {
    let thread = thread.unwrap_or(UNNAMED_THREAD);
    let message = payload_text(payload);
    match location {
        Some((file, line, col)) => {
            format!("frust: panic at {file}:{line}:{col} on thread '{thread}': {message}")
        }
        None => format!("frust: panic at {UNKNOWN_LOCATION} on thread '{thread}': {message}"),
    }
}

fn report(info: &PanicHookInfo<'_>) -> String {
    let location = info.location().map(|l| (l.file(), l.line(), l.column()));
    let current = std::thread::current();
    format_panic(location, current.name(), info.payload())
}

/// Install the logging hook, chained to the previous one, once per `guard`. A second call on
/// the same `guard` does nothing, so the previous hook is never wrapped twice.
pub(crate) fn install_into(guard: &Once, sink: fn(&str)) {
    guard.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            sink(&report(info));
            previous(info);
        }));
    });
}

fn log_error(line: &str) {
    log::error!(target: "frust", "{line}");
}

/// Install the hook for the process, logging through the `log` facade (logcat once the Android
/// logger is up). Harmless to call again.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn install_once() {
    static INSTALLED: Once = Once::new();
    install_into(&INSTALLED, log_error);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn formats_str_payload_with_location() {
        let line = format_panic(Some(("src/a.rs", 3, 9)), Some("main"), &"boom");
        assert_eq!(line, "frust: panic at src/a.rs:3:9 on thread 'main': boom");
    }

    #[test]
    fn formats_string_payload_without_location_or_thread() {
        let line = format_panic(None, None, &String::from("bad"));
        assert_eq!(
            line,
            "frust: panic at <unknown location> on thread '<unnamed>': bad"
        );
    }

    #[test]
    fn formats_non_string_payload_with_placeholder() {
        let line = format_panic(Some(("x.rs", 1, 1)), Some("t"), &42_i32);
        assert!(line.ends_with(&format!(": {NON_STRING_PAYLOAD}")), "{line}");
    }

    #[test]
    fn newlines_stay_on_one_line() {
        let line = format_panic(None, Some("t"), &"a\nb");
        assert!(!line.contains('\n'));
        assert!(line.ends_with("a\\nb"));
    }

    #[test]
    fn carriage_returns_stay_on_one_line() {
        let line = format_panic(None, Some("t"), &"a\rb\r\nc");
        assert!(!line.contains(['\r', '\n']), "{line:?}");
        assert!(line.ends_with("a\\rb\\r\\nc"), "{line:?}");
    }

    #[test]
    fn truncates_long_payload_on_a_char_boundary() {
        let long = "é".repeat(MAX_PAYLOAD_BYTES);
        let text = payload_text(&long);
        assert!(text.ends_with("..."));
        assert!(text.len() <= MAX_PAYLOAD_BYTES + 3);
        let ascii = "a".repeat(MAX_PAYLOAD_BYTES * 3);
        let text = payload_text(&ascii);
        assert_eq!(text.len(), MAX_PAYLOAD_BYTES + 3);
        let exact = "a".repeat(MAX_PAYLOAD_BYTES);
        assert_eq!(payload_text(&exact), exact);
    }

    static SINK_HITS: AtomicUsize = AtomicUsize::new(0);
    static PREVIOUS_HITS: AtomicUsize = AtomicUsize::new(0);
    const MARKER: &str = "panic_hook-test-marker";
    /// Serialises every test that swaps or triggers the process-wide hook.
    static HOOK_LOCK: Mutex<()> = Mutex::new(());

    fn sink(line: &str) {
        if line.contains(MARKER) {
            SINK_HITS.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Restores the original hook on drop, so a failed assertion cannot leak the fake one.
    type Hook = Box<dyn Fn(&PanicHookInfo<'_>) + Sync + Send + 'static>;

    struct RestoreHook(Option<Hook>);

    impl Drop for RestoreHook {
        fn drop(&mut self) {
            if let Some(hook) = self.0.take() {
                panic::set_hook(hook);
            }
        }
    }

    #[test]
    fn installing_twice_chains_exactly_once() {
        let _lock = HOOK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        SINK_HITS.store(0, Ordering::SeqCst);
        PREVIOUS_HITS.store(0, Ordering::SeqCst);
        let _restore = RestoreHook(Some(panic::take_hook()));
        // The fake previous hook counts a marker panic whatever its payload type.
        panic::set_hook(Box::new(|info| {
            if payload_text(info.payload()).contains(MARKER) {
                PREVIOUS_HITS.fetch_add(1, Ordering::SeqCst);
            }
        }));
        let guard = Once::new();
        install_into(&guard, sink);
        install_into(&guard, sink);
        let _ = panic::catch_unwind(|| panic!("{}", MARKER)); // String payload
        let _ = panic::catch_unwind(|| std::panic::panic_any(MARKER)); // &str payload
        // One sink line per panic: the second install added no second layer.
        assert_eq!(SINK_HITS.load(Ordering::SeqCst), 2);
        // The previous hook ran once per panic: chained, and not twice per panic.
        assert_eq!(PREVIOUS_HITS.load(Ordering::SeqCst), 2);
    }
}
