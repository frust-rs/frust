//! `frust-share`: a platform plugin that hands text, an http/https URL or
//! files to the platform share sheet — Android `ACTION_SEND` chooser via
//! plain JNI, iOS `UIActivityViewController` activity sheet, macOS
//! `NSSharingServicePicker` (files), desktop clipboard copy as the fallback
//! for text and URLs. Files are `Unsupported` on Linux and Windows.
//!
//! # Charter: a platform plugin
//!
//! Depends on `frust-plugin` plus FFI crates; the one other `frust-*` edge is
//! `frust-clipboard` on desktop only (see `Cargo.toml`). An app adds this
//! crate to its own `Cargo.toml` alongside `frust`.
//!
//! # Outcomes
//!
//! From the synchronous calls `Ok` means the platform call was enqueued, and
//! what the user then picks is not reported. [`Share::files_with_result`] and
//! [`Share::text_with_result`] return a future resolving to a [`ShareResult`].
//! No `Display` message echoes the shared payload.

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "ios")]
mod apple;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
mod desktop;
mod files;
#[cfg(target_os = "macos")]
mod macos;
mod oneshot;
mod url;

use std::future::Future;
use std::path::{Path, PathBuf};

/// Where an iOS popover should anchor, in logical points (ignored on other
/// platforms; accepted everywhere so the signature is final).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShareAnchor {
    /// The anchor rectangle, logical points.
    pub rect: kurbo::Rect,
}

/// What a successful [`Share`] call did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ShareOutcome {
    /// The platform share sheet was presented (or enqueued for presentation).
    Presented,
    /// No share sheet exists here; the payload was copied to the clipboard.
    CopiedToClipboard,
}

/// How a share ended, from [`Share::files_with_result`] and
/// [`Share::text_with_result`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ShareResult {
    /// The user chose a destination.
    Completed {
        /// The destination where the platform names it: an opaque platform
        /// string, for display or logs.
        activity: Option<String>,
    },
    /// The share sheet was closed with no choice.
    Cancelled,
    /// No share sheet for text exists here; the text was copied to the
    /// clipboard.
    CopiedToClipboard,
    /// The share ended and the platform did not say how.
    Unknown,
}

/// Errors from a [`Share`] call. No variant's message echoes the payload.
#[derive(thiserror::Error, Debug)]
#[non_exhaustive]
pub enum ShareError {
    /// The text or URL was empty.
    #[error("share: empty payload")]
    EmptyPayload,

    /// `Share::url` was given something other than an absolute http/https URL.
    #[error("share: not an absolute http/https URL")]
    InvalidUrl,

    /// The Android host shell never installed the `(JavaVM, Context)` handles.
    #[error("share platform not initialized")]
    PlatformNotInitialized,

    /// No view controller / activity is available to present from.
    #[error("share: no presenter available")]
    NoPresenter,

    /// `Share::files` was given more than 64 files.
    #[error("share: too many files")]
    TooManyFiles,

    /// A file path was relative, missing, not a regular file, or not UTF-8.
    #[error("share: invalid file")]
    InvalidFile,

    /// This platform cannot share the payload (files on Linux, Windows, web).
    #[error("share: unsupported on this platform")]
    Unsupported,

    /// A backend failure (JNI exception class name, clipboard error kind, …).
    #[error("share error: {0}")]
    Platform(String),
}

/// The platform share entry point; carries no state.
pub struct Share;

impl Share {
    /// Share `text`, with an optional `subject` (used where the platform has one).
    ///
    /// # Errors
    /// [`ShareError::EmptyPayload`] for empty `text`; otherwise per platform.
    pub fn text(text: &str, subject: Option<&str>) -> Result<ShareOutcome, ShareError> {
        Self::text_anchored(text, subject, None)
    }

    /// As [`Self::text`], with an iOS popover `anchor` (ignored elsewhere).
    ///
    /// # Errors
    /// See [`Self::text`].
    pub fn text_anchored(
        text: &str,
        subject: Option<&str>,
        anchor: Option<&ShareAnchor>,
    ) -> Result<ShareOutcome, ShareError> {
        if text.is_empty() {
            return Err(ShareError::EmptyPayload);
        }
        dispatch(text, PayloadKind::Text, subject, anchor)
    }

    /// Share an absolute http/https `url`.
    ///
    /// # Errors
    /// [`ShareError::EmptyPayload`] for an empty `url`, [`ShareError::InvalidUrl`]
    /// if it fails the http/https validator; otherwise per platform.
    pub fn url(url: &str, subject: Option<&str>) -> Result<ShareOutcome, ShareError> {
        if url.is_empty() {
            return Err(ShareError::EmptyPayload);
        }
        crate::url::validate(url)?;
        dispatch(url, PayloadKind::Url, subject, None)
    }

    /// Share one or more files (at most 64) through the platform share UI.
    ///
    /// Each path must be absolute and name an existing regular file; paths
    /// are canonicalised before dispatch.
    ///
    /// # Threading
    /// Never blocks on file size on any platform, so it may be called from a
    /// UI handler. On Android `Ok(ShareOutcome::Presented)` means the share
    /// was enqueued: the files are copied on a background thread (a snapshot
    /// taken then), and a later staging failure is logged and shows no
    /// chooser. A chooser Android refuses to launch because the app went to
    /// the background in the meantime does not appear either, and nothing is
    /// logged.
    ///
    /// # Errors
    /// [`ShareError::EmptyPayload`] for no paths, [`ShareError::TooManyFiles`]
    /// above 64, [`ShareError::InvalidFile`] for a bad path,
    /// [`ShareError::Unsupported`] where files cannot be shared.
    pub fn files(paths: &[&Path], subject: Option<&str>) -> Result<ShareOutcome, ShareError> {
        Self::files_anchored(paths, subject, None)
    }

    /// As [`Self::files`], with a popover `anchor` (iOS iPad and the macOS
    /// picker; ignored elsewhere).
    ///
    /// # Threading
    /// As [`Self::files`]: never blocks on file size; on Android `Presented`
    /// means enqueued and a later staging failure is logged.
    ///
    /// # Errors
    /// See [`Self::files`].
    pub fn files_anchored(
        paths: &[&Path],
        subject: Option<&str>,
        anchor: Option<&ShareAnchor>,
    ) -> Result<ShareOutcome, ShareError> {
        let paths = crate::files::validate(paths)?;
        dispatch_files(paths, subject, anchor)
    }

    /// As [`Self::files_anchored`], returning a future of how the share ended.
    ///
    /// The sheet is presented by this call, not on first poll, under the same
    /// thread rules. Dropping the future does not dismiss the sheet.
    ///
    /// # File lifetime
    /// Keep the source files until the future resolves, and on macOS for longer:
    /// there it resolves when a service is chosen, before the service has read
    /// the files, so keep them until the service has finished. On no platform
    /// does a resolved future show that a receiver has read the content, so a
    /// caller that must be certain of that keeps the files for as long as the
    /// receiver may still read them.
    ///
    /// # Resolution
    /// - iOS: when UIKit calls the activity sheet's completion handler:
    ///   [`ShareResult::Completed`] with the activity type if it reports
    ///   completion, otherwise [`ShareResult::Cancelled`] (a reported error is
    ///   logged). [`ShareError::NoPresenter`] when there is no view controller
    ///   to present from, and [`ShareResult::Unknown`] when UIKit releases the
    ///   handler without calling it, as when it declines to present because
    ///   that controller is in a transition.
    /// - Android: [`ShareResult::Completed`] when the chooser reports a choice,
    ///   with the chosen component's flattened name, `copy`, `edit` or no
    ///   `activity`. [`ShareResult::Unknown`] when the app has been back in
    ///   front for 500 ms with no such report, which is also how a dismissed
    ///   chooser ends: [`ShareResult::Cancelled`] is not reported. It does not
    ///   resolve while the files are still being copied, and a failure to copy
    ///   them or to start the chooser resolves [`ShareError::Platform`].
    /// - macOS: at the moment of choice in the picker:
    ///   [`ShareResult::Completed`] with the service's title, or
    ///   [`ShareResult::Cancelled`] when AppKit reports no service. Whether the
    ///   service then finishes sharing is not reported.
    ///   [`ShareError::NoPresenter`] when no visible window can show the picker.
    /// - Linux, Windows and other targets: at once, with
    ///   [`ShareError::Unsupported`] for files that pass validation.
    ///
    /// [`ShareError::NoPresenter`] is reported whichever thread made the call.
    ///
    /// # Errors
    /// The future resolves to the validation and presentation errors of
    /// [`Self::files`].
    pub fn files_with_result(
        paths: &[&Path],
        subject: Option<&str>,
        anchor: Option<&ShareAnchor>,
    ) -> impl Future<Output = Result<ShareResult, ShareError>> + Send + 'static + use<> {
        let (sender, receiver) = oneshot::channel();
        match crate::files::validate(paths) {
            Ok(paths) => dispatch_files_with_result(paths, subject, anchor, sender),
            Err(error) => sender.send(Err(error)),
        }
        receiver
    }

    /// Share `text`, returning a future of how the share ended; `anchor` is as
    /// in [`Self::text_anchored`].
    ///
    /// The sheet is presented (or the text copied) by this call, not on first
    /// poll, under the same thread rules as [`Self::text`]. Dropping the future
    /// does not dismiss the sheet.
    ///
    /// # File lifetime
    /// This call takes no files. For any files an app holds for a share, the
    /// rule of [`Self::files_with_result`] applies.
    ///
    /// # Resolution
    /// - iOS and Android: as [`Self::files_with_result`] describes for the
    ///   activity sheet and the chooser; no file is copied. On Android a
    ///   failure to start the chooser resolves [`ShareError::Platform`].
    /// - macOS, Linux and Windows: this call copies the text to the clipboard,
    ///   so the future is resolved when it returns:
    ///   [`ShareResult::CopiedToClipboard`], or [`ShareError::Platform`] if the
    ///   copy failed.
    ///
    /// # Errors
    /// The future resolves to the errors of [`Self::text`].
    pub fn text_with_result(
        text: &str,
        anchor: Option<&ShareAnchor>,
    ) -> impl Future<Output = Result<ShareResult, ShareError>> + Send + 'static + use<> {
        let (sender, receiver) = oneshot::channel();
        if text.is_empty() {
            sender.send(Err(ShareError::EmptyPayload));
        } else {
            dispatch_text_with_result(text, anchor, sender);
        }
        receiver
    }
}

/// Which `Share` entry point a payload came from (iOS hands a URL over as an
/// `NSURL`; the other backends treat both as text).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PayloadKind {
    Text,
    Url,
}

/// An iPad popover's source: `rect` in the root view's space, and whether
/// UIKit may draw an arrow to it.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
struct PopoverSource {
    rect: kurbo::Rect,
    arrows: bool,
}

/// Convert an optional [`ShareAnchor`] into the popover source within a root
/// view whose bounds are `bounds`. Logical points are UIKit points (1:1), so
/// the anchor is only normalised and offset by the bounds origin; a missing
/// or non-finite anchor becomes a zero-size rect at the bounds' centre with
/// no arrow.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
fn popover_source(anchor: Option<&ShareAnchor>, bounds: kurbo::Rect) -> PopoverSource {
    match anchor.map(|a| a.rect) {
        Some(rect) if rect.is_finite() => PopoverSource {
            rect: rect.abs() + bounds.origin().to_vec2(),
            arrows: true,
        },
        _ => PopoverSource {
            rect: kurbo::Rect::from_center_size(bounds.center(), (0.0, 0.0)),
            arrows: false,
        },
    }
}

/// Resolve a result-reporting call whose sheet or picker will not be presented.
#[cfg(any(target_os = "ios", target_os = "macos"))]
fn report_not_presented(sender: Option<oneshot::Sender>) {
    if let Some(sender) = sender {
        sender.send(Err(ShareError::NoPresenter));
    }
}

/// The shares awaiting the Android host's report, and what its codes mean. Free of JNI, so
/// that its tests run on any host.
#[cfg(any(target_os = "android", test))]
mod requests {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::sync::{LazyLock, Mutex, MutexGuard};

    use crate::oneshot::Sender;
    use crate::{ShareError, ShareResult};

    // Twins of the `KIND_*` constants in `FrustShareHost.kt`. The failure kinds are
    // the `ERR_*` codes [`host_error`] maps.
    const KIND_COMPLETED: i32 = 0;
    const KIND_UNKNOWN: i32 = 1;

    /// The shares awaiting a result, by request id. An id is removed by the one
    /// answer it gets; a later one finds nothing.
    static WAITS: LazyLock<Mutex<HashMap<i64, Sender>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));

    /// The next request id. Starts at 1 so a zeroed id is never live.
    static NEXT_REQUEST_ID: AtomicI64 = AtomicI64::new(1);

    fn waits() -> MutexGuard<'static, HashMap<i64, Sender>> {
        WAITS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// File `sender` under a fresh request id and `start` that request. If it did
    /// not start, the host reports nothing for the id, so the error is sent here.
    pub(crate) fn request(sender: Sender, start: impl FnOnce(i64) -> Result<(), ShareError>) {
        let id = NEXT_REQUEST_ID.fetch_add(1, Ordering::Relaxed);
        waits().insert(id, sender);
        if let Err(error) = start(id) {
            resolve(id, Err(error));
        }
    }

    /// Answer request `id`, if it still waits. The sender is used after the lock is
    /// released: it may poll the caller's future on the spot.
    pub(crate) fn resolve(id: i64, result: Result<ShareResult, ShareError>) {
        let sender = waits().remove(&id);
        if let Some(sender) = sender {
            sender.send(result);
        }
    }

    /// What the host's report of a share means to its caller.
    pub(crate) fn outcome(kind: i32, activity: Option<String>) -> Result<ShareResult, ShareError> {
        match kind {
            KIND_COMPLETED => Ok(ShareResult::Completed { activity }),
            KIND_UNKNOWN => Ok(ShareResult::Unknown),
            failure => Err(host_error("share", failure)),
        }
    }

    /// Host return codes (`FrustShareHost.ERR_*`); 0 means the share was validated
    /// and enqueued. Without a result to report to, staging and chooser-launch failures happen
    /// later on the host's background thread, are logged under tag `FrustShare` and show
    /// no chooser. `operation` names the call in the message.
    pub(crate) fn host_error(operation: &str, code: i32) -> ShareError {
        let what = match code {
            1 => "invalid file list",
            2 => "could not stage a file for sharing",
            3 => "could not start the share chooser",
            _ => "unexpected host result",
        };
        ShareError::Platform(format!("Android {operation} failed: {what} (code {code})"))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::oneshot::{channel, tests::block_on};

        #[test]
        fn host_codes_map_without_payload() {
            for code in 1..=4 {
                let ShareError::Platform(message) = host_error("share", code) else {
                    panic!("expected Platform");
                };
                assert!(message.contains(&format!("code {code}")));
            }
        }

        #[test]
        fn a_request_is_answered_once_by_its_first_answer() {
            let (sender, receiver) = channel();
            let mut started = 0;
            request(sender, |id| {
                started = id;
                Ok(())
            });
            assert!(waits().contains_key(&started));
            resolve(started, outcome(KIND_COMPLETED, Some("copy".to_owned())));
            assert!(!waits().contains_key(&started));
            resolve(started, outcome(KIND_UNKNOWN, None));
            let Ok(ShareResult::Completed { activity }) = block_on(receiver) else {
                panic!("expected the first answer");
            };
            assert_eq!(activity.as_deref(), Some("copy"));
        }

        #[test]
        fn a_request_that_did_not_start_resolves_its_error() {
            let (sender, receiver) = channel();
            request(sender, |_| Err(host_error("share", 3)));
            assert!(matches!(block_on(receiver), Err(ShareError::Platform(_))));
        }
    }
}

fn dispatch(
    text: &str,
    kind: PayloadKind,
    subject: Option<&str>,
    anchor: Option<&ShareAnchor>,
) -> Result<ShareOutcome, ShareError> {
    #[cfg(target_os = "ios")]
    {
        apple::share(text, kind, subject, anchor)
    }
    #[cfg(target_os = "android")]
    {
        let _ = (kind, anchor);
        android::share(text, subject)
    }
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    {
        let _ = (kind, subject, anchor);
        desktop::share(text)
    }
    #[cfg(not(any(
        target_os = "ios",
        target_os = "android",
        target_os = "macos",
        target_os = "linux",
        target_os = "windows"
    )))]
    {
        let _ = (text, kind, subject, anchor);
        Err(ShareError::Platform("unsupported platform".to_string()))
    }
}

/// Route validated, canonical `paths` to the platform's file-share backend.
fn dispatch_files(
    paths: Vec<PathBuf>,
    subject: Option<&str>,
    anchor: Option<&ShareAnchor>,
) -> Result<ShareOutcome, ShareError> {
    #[cfg(target_os = "ios")]
    {
        apple::share_files(paths, subject, anchor)
    }
    #[cfg(target_os = "macos")]
    {
        let _ = subject;
        macos::share_files(paths, anchor)
    }
    #[cfg(target_os = "android")]
    {
        let _ = anchor;
        android::share_files(&paths, subject)
    }
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    {
        let _ = (paths, subject, anchor);
        desktop::share_files()
    }
    #[cfg(not(any(
        target_os = "ios",
        target_os = "android",
        target_os = "macos",
        target_os = "linux",
        target_os = "windows"
    )))]
    {
        let _ = (paths, subject, anchor);
        Err(ShareError::Unsupported)
    }
}

/// Route non-empty `text` to the platform's result-reporting backend.
fn dispatch_text_with_result(text: &str, anchor: Option<&ShareAnchor>, sender: oneshot::Sender) {
    #[cfg(target_os = "ios")]
    {
        apple::share_text_with_result(text, anchor, sender)
    }
    #[cfg(target_os = "android")]
    {
        android::share_text_with_result(text, anchor, sender)
    }
    #[cfg(target_os = "macos")]
    {
        macos::share_text_with_result(text, anchor, sender)
    }
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    {
        desktop::share_text_with_result(text, anchor, sender)
    }
    #[cfg(not(any(
        target_os = "ios",
        target_os = "android",
        target_os = "macos",
        target_os = "linux",
        target_os = "windows"
    )))]
    {
        let _ = (text, anchor);
        sender.send(Err(ShareError::Platform(
            "unsupported platform".to_string(),
        )))
    }
}

/// Route validated, canonical `paths` to the platform's result-reporting backend.
fn dispatch_files_with_result(
    paths: Vec<PathBuf>,
    subject: Option<&str>,
    anchor: Option<&ShareAnchor>,
    sender: oneshot::Sender,
) {
    #[cfg(target_os = "ios")]
    {
        apple::share_files_with_result(paths, subject, anchor, sender)
    }
    #[cfg(target_os = "android")]
    {
        android::share_files_with_result(paths, subject, anchor, sender)
    }
    #[cfg(target_os = "macos")]
    {
        macos::share_files_with_result(paths, subject, anchor, sender)
    }
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    {
        desktop::share_files_with_result(paths, subject, anchor, sender)
    }
    #[cfg(not(any(
        target_os = "ios",
        target_os = "android",
        target_os = "macos",
        target_os = "linux",
        target_os = "windows"
    )))]
    {
        let _ = (paths, subject, anchor);
        sender.send(Err(ShareError::Unsupported))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oneshot::tests::block_on;

    #[test]
    fn empty_payload_is_refused() {
        assert!(matches!(
            Share::text("", None),
            Err(ShareError::EmptyPayload)
        ));
        assert!(matches!(
            Share::url("", None),
            Err(ShareError::EmptyPayload)
        ));
    }

    #[test]
    fn url_refuses_unsafe_schemes() {
        for u in ["javascript:alert(1)", "file:///etc/passwd", "tel:+1"] {
            assert!(matches!(Share::url(u, None), Err(ShareError::InvalidUrl)));
        }
    }

    #[test]
    fn error_display_never_echoes_payload() {
        const MARKER: &str = "marker-payload";
        for e in [
            ShareError::EmptyPayload,
            ShareError::InvalidUrl,
            ShareError::PlatformNotInitialized,
            ShareError::NoPresenter,
            ShareError::TooManyFiles,
            ShareError::InvalidFile,
            ShareError::Unsupported,
        ] {
            assert!(!e.to_string().contains(MARKER));
        }
    }

    #[test]
    fn popover_source_maps_anchor_one_to_one_or_centres() {
        let bounds = kurbo::Rect::new(0.0, 0.0, 400.0, 800.0);
        let anchor = ShareAnchor {
            rect: kurbo::Rect::new(120.0, 40.0, 20.0, 10.0),
        };
        let anchored = popover_source(Some(&anchor), bounds);
        assert_eq!(anchored.rect, kurbo::Rect::new(20.0, 10.0, 120.0, 40.0));
        assert!(anchored.arrows);

        let offset = popover_source(Some(&anchor), bounds + kurbo::Vec2::new(5.0, 7.0));
        assert_eq!(offset.rect, kurbo::Rect::new(25.0, 17.0, 125.0, 47.0));

        let centred = popover_source(None, bounds);
        assert_eq!(centred.rect, kurbo::Rect::new(200.0, 400.0, 200.0, 400.0));
        assert!(!centred.arrows);

        let bad = ShareAnchor {
            rect: kurbo::Rect::new(f64::NAN, 0.0, 1.0, 1.0),
        };
        assert_eq!(popover_source(Some(&bad), bounds), centred);
    }

    #[test]
    fn files_refuses_bad_input_before_dispatch() {
        assert!(matches!(
            Share::files(&[], None),
            Err(ShareError::EmptyPayload)
        ));
        assert!(matches!(
            Share::files(&[Path::new("relative.bin")], None),
            Err(ShareError::InvalidFile)
        ));
    }

    #[test]
    fn with_result_reports_the_errors_of_the_sync_calls() {
        let missing = std::env::temp_dir().join(format!(
            "frust-share-missing-{}/absent.bin",
            std::process::id()
        ));
        for paths in [&[][..], &[missing.as_path()][..]] {
            let sync = Share::files(paths, None).unwrap_err();
            let awaited = block_on(Share::files_with_result(paths, None, None)).unwrap_err();
            assert_eq!(sync.to_string(), awaited.to_string());
        }
        assert!(matches!(
            block_on(Share::text_with_result("", None)),
            Err(ShareError::EmptyPayload)
        ));
    }

    /// Compiles only if the futures are `Send + 'static` and borrow nothing:
    /// they outlive every argument. The arguments are invalid, so running it
    /// presents and copies nothing.
    #[test]
    fn with_result_futures_are_send_static_and_borrow_nothing() {
        type Boxed =
            std::pin::Pin<Box<dyn Future<Output = Result<ShareResult, ShareError>> + Send>>;
        fn futures() -> [Boxed; 2] {
            let text = String::new();
            let path = PathBuf::from("relative.bin");
            let anchor = ShareAnchor {
                rect: kurbo::Rect::ZERO,
            };
            [
                Box::pin(Share::text_with_result(&text, Some(&anchor))),
                Box::pin(Share::files_with_result(
                    &[path.as_path()],
                    Some(&text),
                    Some(&anchor),
                )),
            ]
        }
        let [text, files] = futures();
        assert!(matches!(block_on(text), Err(ShareError::EmptyPayload)));
        assert!(matches!(block_on(files), Err(ShareError::InvalidFile)));
    }

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    #[test]
    fn files_are_unsupported_on_linux_and_windows() {
        let file =
            std::env::temp_dir().join(format!("frust-share-unsupported-{}", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        let result = Share::files(&[file.as_path()], None);
        let awaited = block_on(Share::files_with_result(&[file.as_path()], None, None));
        std::fs::remove_file(&file).ok();
        assert!(matches!(result, Err(ShareError::Unsupported)));
        assert!(matches!(awaited, Err(ShareError::Unsupported)));
    }

    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    #[test]
    #[ignore = "writes the host clipboard; run explicitly with -- --ignored"]
    fn desktop_falls_back_to_clipboard_or_reports_platform() {
        match Share::text("frust-share test", None) {
            Ok(outcome) => assert_eq!(outcome, ShareOutcome::CopiedToClipboard),
            Err(e) => assert!(matches!(e, ShareError::Platform(_))),
        }
    }
}
