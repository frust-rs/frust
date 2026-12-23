//! The iOS backend — `UIActivityViewController` presented from the key
//! window's top view controller, via `objc2-ui-kit`.
//!
//! `#[cfg(target_os = "ios")]` only: UIKit does not exist on macOS, which
//! takes the desktop clipboard fallback instead.
//!
//! # Main-thread dispatch
//!
//! Every UIKit type touched here is `MainThreadOnly`. [`share`] therefore
//! bounces the whole build-and-present sequence onto the main queue with
//! `DispatchQueue::exec_async` and returns `Ok(Presented)` once that block is
//! enqueued — never blocking the caller, whichever thread it is on (the same
//! shape as `frust-url-launcher`'s Apple backend).
//!
//! # Presenter
//!
//! The window is the key window of a foreground-active `UIWindowScene`
//! (falling back to its first window, then to any scene's window — the
//! `frust-auth-session` walk); the presenter is that window's
//! `rootViewController`, followed up its `presentedViewController` chain past
//! anything not being dismissed (the `frust-native-widgets` walk). [`share`]
//! runs the walk synchronously when it is already on the main thread, so a
//! missing presenter surfaces as [`ShareError::NoPresenter`]; from any other
//! thread the walk runs inside the enqueued block and a miss is dropped by the
//! synchronous calls.
//!
//! # Result
//!
//! The `*_with_result` calls set the controller's
//! `completionWithItemsHandler` before presenting. It resolves the future
//! once: [`ShareResult::Completed`] with the activity type when UIKit reports
//! completion, [`ShareResult::Cancelled`] otherwise (an error is logged by
//! domain and code). A miss that keeps the sheet from being presented resolves
//! [`ShareError::NoPresenter`], whichever thread the call came from. Should
//! UIKit release the block without calling it, the dropped sender resolves
//! [`ShareResult::Unknown`]. The synchronous calls set no handler.
//!
//! # iPad popover
//!
//! On an iPad (`UIUserInterfaceIdiom::Pad`) UIKit raises unless the activity
//! sheet's popover has a source, so `sourceView` is always the presenter's
//! view and `sourceRect` is [`crate::popover_source`]'s rect: the app's
//! [`ShareAnchor`] (logical points are UIKit points, 1:1, in the root view's
//! space) or, without one, the root view's centre with no arrow.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObjectProtocol};
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_foundation::{
    NSArray, NSError, NSObjectNSKeyValueCoding, NSPoint, NSRect, NSSize, NSString, NSURL,
};
use objc2_ui_kit::{
    UIActivityType, UIActivityViewController, UIApplication, UIDevice, UIPopoverArrowDirection,
    UISceneActivationState, UIUserInterfaceIdiom, UIView, UIViewController, UIWindow,
    UIWindowScene,
};

use crate::oneshot::Sender;
use crate::{PayloadKind, ShareAnchor, ShareError, ShareOutcome, ShareResult, popover_source};

/// Enqueue the activity sheet on the main queue (module doc's *Main-thread
/// dispatch*).
///
/// # Errors
/// [`ShareError::NoPresenter`] when called on the main thread and no window
/// has a root view controller yet.
pub(crate) fn share(
    text: &str,
    kind: PayloadKind,
    subject: Option<&str>,
    anchor: Option<&ShareAnchor>,
) -> Result<ShareOutcome, ShareError> {
    enqueue(Items::Text(text.to_owned(), kind), subject, anchor)
}

/// Enqueue an activity sheet carrying `paths` (already validated and
/// canonicalised by [`crate::files`]) as file URLs.
///
/// # Errors
/// As [`share`].
pub(crate) fn share_files(
    paths: Vec<PathBuf>,
    subject: Option<&str>,
    anchor: Option<&ShareAnchor>,
) -> Result<ShareOutcome, ShareError> {
    enqueue(Items::Files(paths), subject, anchor)
}

/// Enqueue a text sheet whose outcome resolves `sender` (module doc's
/// *Result*).
pub(crate) fn share_text_with_result(text: &str, anchor: Option<&ShareAnchor>, sender: Sender) {
    let items = Items::Text(text.to_owned(), PayloadKind::Text);
    enqueue_with_result(items, None, anchor, sender);
}

/// As [`share_text_with_result`], for files.
pub(crate) fn share_files_with_result(
    paths: Vec<PathBuf>,
    subject: Option<&str>,
    anchor: Option<&ShareAnchor>,
    sender: Sender,
) {
    enqueue_with_result(Items::Files(paths), subject, anchor, sender);
}

/// What the activity sheet carries; owned so it can cross to the main queue.
enum Items {
    Text(String, PayloadKind),
    Files(Vec<PathBuf>),
}

fn enqueue(
    items: Items,
    subject: Option<&str>,
    anchor: Option<&ShareAnchor>,
) -> Result<ShareOutcome, ShareError> {
    require_presenter()?;
    submit(items, subject, anchor, None);
    Ok(ShareOutcome::Presented)
}

/// As [`enqueue`], resolving `sender` with the error or the sheet's outcome.
fn enqueue_with_result(
    items: Items,
    subject: Option<&str>,
    anchor: Option<&ShareAnchor>,
    sender: Sender,
) {
    match require_presenter() {
        Ok(()) => submit(items, subject, anchor, Some(sender)),
        Err(error) => sender.send(Err(error)),
    }
}

/// Fail now when already on the main thread with nothing to present from.
fn require_presenter() -> Result<(), ShareError> {
    if let Some(mtm) = MainThreadMarker::new()
        && presenter(mtm).is_none()
    {
        return Err(ShareError::NoPresenter);
    }
    Ok(())
}

/// Submit the build-and-present sequence to the main queue.
fn submit(
    items: Items,
    subject: Option<&str>,
    anchor: Option<&ShareAnchor>,
    sender: Option<Sender>,
) {
    let subject = subject.map(str::to_owned);
    let anchor = anchor.copied();
    DispatchQueue::main().exec_async(move || {
        // SAFETY: this closure is submitted to `dispatch_get_main_queue()`,
        // which always executes its blocks on the process's main thread, so
        // constructing a `MainThreadMarker` here without re-checking is sound.
        let mtm = unsafe { MainThreadMarker::new_unchecked() };
        present_on_main(mtm, &items, subject.as_deref(), anchor.as_ref(), sender);
    });
}

/// The activity items: one `NSString`/`NSURL` for text, or one file `NSURL`
/// per path.
fn activity_items(items: &Items) -> Retained<NSArray<AnyObject>> {
    let list: Vec<Retained<AnyObject>> = match items {
        Items::Text(text, kind) => {
            let ns_text = NSString::from_str(text);
            vec![match kind {
                PayloadKind::Text => ns_text.into(),
                PayloadKind::Url => match NSURL::URLWithString(&ns_text) {
                    Some(url) => url.into(),
                    None => ns_text.into(),
                },
            }]
        }
        Items::Files(paths) => paths
            .iter()
            .filter_map(|p| p.to_str())
            .map(|p| Retained::<AnyObject>::from(NSURL::fileURLWithPath(&NSString::from_str(p))))
            .collect(),
    };
    NSArray::<AnyObject>::from_retained_slice(&list)
}

/// Build the controller and present it. Runs on the main queue; a miss here
/// reaches only a `sender`, and is otherwise dropped.
fn present_on_main(
    mtm: MainThreadMarker,
    payload: &Items,
    subject: Option<&str>,
    anchor: Option<&ShareAnchor>,
    sender: Option<Sender>,
) {
    let Some(presenter) = presenter(mtm) else {
        report_not_presented(sender);
        return;
    };
    let items = activity_items(payload);
    // SAFETY: `activity_items` is an `NSArray` of `NSString`/`NSURL`, the item
    // types the binding's "correct type" obligation and UIKit's
    // documentation accept; `application_activities` is `None`.
    let controller = unsafe {
        UIActivityViewController::initWithActivityItems_applicationActivities(
            UIActivityViewController::alloc(mtm),
            &items,
            None,
        )
    };

    if let Some(subject) = subject.filter(|s| !s.is_empty())
        && controller.respondsToSelector(sel!(setSubject:))
    {
        let subject = NSString::from_str(subject);
        // SAFETY: guarded by `respondsToSelector(setSubject:)`, so KVC finds a
        // setter rather than raising `NSUndefinedKeyException`; the value is an
        // `NSString`, the `subject` property's type.
        unsafe {
            controller.setValue_forKey(Some(&subject), &NSString::from_str("subject"));
        }
    }

    if UIDevice::currentDevice(mtm).userInterfaceIdiom() == UIUserInterfaceIdiom::Pad {
        let (Some(popover), Some(view)) =
            (controller.popoverPresentationController(), presenter.view)
        else {
            // UIKit raises on a sourceless iPad popover; dropping is safer.
            report_not_presented(sender);
            return;
        };
        let source = popover_source(anchor, kurbo_rect(presenter.root_view.bounds()));
        let rect = view.convertRect_fromView(ns_rect(source.rect), Some(&presenter.root_view));
        popover.setSourceView(Some(&view));
        popover.setSourceRect(rect);
        if !source.arrows {
            popover.setPermittedArrowDirections(UIPopoverArrowDirection(0));
        }
    }

    if let Some(sender) = sender {
        set_completion_handler(&controller, sender);
    }

    presenter
        .controller
        .presentViewController_animated_completion(&controller, true, None);
}

/// Resolve a result-reporting call whose sheet will not be presented.
fn report_not_presented(sender: Option<Sender>) {
    if let Some(sender) = sender {
        sender.send(Err(ShareError::NoPresenter));
    }
}

/// Set `controller`'s completion handler to a block that resolves `sender` on
/// its first call. The block touches no UIKit object and may run on any thread.
fn set_completion_handler(controller: &UIActivityViewController, sender: Sender) {
    // The block is `Fn`, so the sender is taken out through the lock.
    let sender = Mutex::new(Some(sender));
    let handler = RcBlock::new(
        move |activity: *mut UIActivityType,
              completed: Bool,
              _returned_items: *mut NSArray,
              error: *mut NSError| {
            // UIKit's frame is below this one: nothing may unwind into it
            // (`docs/CODE_STANDARDS.md`'s no-unwind-across-FFI rule).
            let caught = catch_unwind(AssertUnwindSafe(|| {
                let taken = sender.lock().unwrap_or_else(PoisonError::into_inner).take();
                let Some(sender) = taken else {
                    return;
                };
                // SAFETY: `activity` and `error` are this completion handler's
                // own arguments, each null or a valid object the caller keeps
                // alive for the duration of the call.
                let (activity, error) = unsafe { (activity.as_ref(), error.as_ref()) };
                sender.send(Ok(share_result(completed.as_bool(), activity, error)));
            }));
            if caught.is_err() {
                log::error!("share: panic while completing the activity sheet");
            }
        },
    );
    // SAFETY: the pointer is to a live block of the handler's signature, and the
    // property copies it, so it stays valid after `handler` drops here.
    unsafe { controller.setCompletionWithItemsHandler(RcBlock::as_ptr(&handler)) };
}

/// The outcome the completion handler's arguments stand for.
fn share_result(
    completed: bool,
    activity: Option<&UIActivityType>,
    error: Option<&NSError>,
) -> ShareResult {
    if completed {
        return ShareResult::Completed {
            activity: activity.map(ToString::to_string),
        };
    }
    if let Some(error) = error {
        // Domain and code only: a description can name the shared files.
        log::warn!(
            "share: the activity sheet reported an error (domain {}, code {})",
            error.domain(),
            error.code()
        );
    }
    ShareResult::Cancelled
}

/// The controller to present from, its view, and the root view whose space
/// [`ShareAnchor`] is in.
struct Presenter {
    controller: Retained<UIViewController>,
    view: Option<Retained<UIView>>,
    root_view: Retained<UIView>,
}

/// The module doc's *Presenter* walk; `None` when the app has no window with
/// a root view controller (and view) yet.
fn presenter(mtm: MainThreadMarker) -> Option<Presenter> {
    let root = anchor_window(mtm)?.rootViewController()?;
    let root_view = root.view()?;
    let mut top = root;
    while let Some(next) = top.presentedViewController() {
        if next.isBeingDismissed() {
            break;
        }
        top = next;
    }
    Some(Presenter {
        view: top.view(),
        controller: top,
        root_view,
    })
}

/// The key window of a foreground-active scene, falling back to any window
/// of one, then to any window scene's window.
fn anchor_window(mtm: MainThreadMarker) -> Option<Retained<UIWindow>> {
    let scenes = UIApplication::sharedApplication(mtm).connectedScenes();
    let mut fallback = None;
    for scene in scenes.iter() {
        let Some(window_scene) = scene.downcast_ref::<UIWindowScene>() else {
            continue;
        };
        let Some(window) = window_scene
            .keyWindow()
            .or_else(|| window_scene.windows().firstObject())
        else {
            continue;
        };
        if scene.activationState() == UISceneActivationState::ForegroundActive {
            return Some(window);
        }
        fallback = fallback.or(Some(window));
    }
    fallback
}

fn kurbo_rect(r: NSRect) -> kurbo::Rect {
    kurbo::Rect::from_origin_size((r.origin.x, r.origin.y), (r.size.width, r.size.height))
}

fn ns_rect(r: kurbo::Rect) -> NSRect {
    NSRect::new(NSPoint::new(r.x0, r.y0), NSSize::new(r.width(), r.height()))
}
