//! The macOS file-share backend: `NSSharingServicePicker` shown relative to
//! the key window's content view.
//!
//! macOS text/URL shares keep the clipboard path (`desktop.rs`); of them only
//! [`share_text_with_result`] passes through here.
//!
//! # Main-thread dispatch
//!
//! AppKit views are `MainThreadOnly`, so [`share_files`] enqueues the picker
//! on the main queue and returns `Ok(Presented)`. When already on the main
//! thread the window check runs synchronously and a missing window surfaces
//! as [`ShareError::NoPresenter`]; from any other thread a miss is dropped.
//!
//! # Result
//!
//! [`share_files_with_result`] gives the picker a [`PickerDelegate`] before
//! showing it. The delegate resolves the future once, at the moment of choice:
//! [`ShareResult::Completed`] with the chosen service's title, or
//! [`ShareResult::Cancelled`] when AppKit reports no service. Whether the
//! service then finishes sharing is not reported. AppKit holds a delegate
//! weakly and nothing else owns the picker, so both are held in the main
//! thread's [`LIVE`] slot until that callback. A miss that keeps the picker
//! from being shown resolves [`ShareError::NoPresenter`], whichever thread the
//! call came from. AppKit does not report whether showing worked, so the test
//! is the window: if the view is in no visible window before the call, or once
//! it returned with no choice made, nothing was presented and the slot is
//! released ([`give_up`]). [`share_files`] sets no delegate.
//!
//! # Anchor
//!
//! A [`ShareAnchor`] is in logical points from the top-left of the content
//! view. AppKit views are bottom-left unless `isFlipped`, so [`view_rect`]
//! flips the y axis for unflipped views. Without an anchor the picker opens
//! at a zero-size rect at the view's centre.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSSharingService, NSSharingServicePicker, NSSharingServicePickerDelegate, NSView,
};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSRectEdge, NSSize, NSString, NSURL};

use crate::oneshot::Sender;
use crate::{ShareAnchor, ShareError, ShareOutcome, ShareResult, report_not_presented};

/// Enqueue the picker on the main queue (module doc's *Main-thread dispatch*).
///
/// # Errors
/// [`ShareError::NoPresenter`] when called on the main thread and the app has
/// no window with a content view.
pub(crate) fn share_files(
    paths: Vec<PathBuf>,
    anchor: Option<&ShareAnchor>,
) -> Result<ShareOutcome, ShareError> {
    require_presenter()?;
    submit(paths, anchor, None);
    Ok(ShareOutcome::Presented)
}

/// Copy `text` as the desktop backend does.
pub(crate) fn share_text_with_result(text: &str, anchor: Option<&ShareAnchor>, sender: Sender) {
    crate::desktop::share_text_with_result(text, anchor, sender);
}

/// As [`share_files`], resolving `sender` with the error or the user's choice
/// (module doc's *Result*). The picker has no subject to set.
pub(crate) fn share_files_with_result(
    paths: Vec<PathBuf>,
    _subject: Option<&str>,
    anchor: Option<&ShareAnchor>,
    sender: Sender,
) {
    match require_presenter() {
        Ok(()) => submit(paths, anchor, Some(sender)),
        Err(error) => sender.send(Err(error)),
    }
}

/// Fail now when already on the main thread with nothing to present from.
fn require_presenter() -> Result<(), ShareError> {
    if let Some(mtm) = MainThreadMarker::new()
        && content_view(mtm).is_none()
    {
        return Err(ShareError::NoPresenter);
    }
    Ok(())
}

/// Submit the build-and-show sequence to the main queue.
fn submit(paths: Vec<PathBuf>, anchor: Option<&ShareAnchor>, sender: Option<Sender>) {
    let anchor = anchor.copied();
    DispatchQueue::main().exec_async(move || {
        // SAFETY: this closure is submitted to `dispatch_get_main_queue()`,
        // which always executes its blocks on the process's main thread, so
        // constructing a `MainThreadMarker` here without re-checking is sound.
        let mtm = unsafe { MainThreadMarker::new_unchecked() };
        present_on_main(mtm, &paths, anchor.as_ref(), sender);
    });
}

/// Build and show the picker. A miss here reaches only a `sender`, and is
/// otherwise dropped.
fn present_on_main(
    mtm: MainThreadMarker,
    paths: &[PathBuf],
    anchor: Option<&ShareAnchor>,
    sender: Option<Sender>,
) {
    let Some(view) = content_view(mtm).filter(|view| is_on_screen(view)) else {
        report_not_presented(sender);
        return;
    };
    let urls: Vec<Retained<AnyObject>> = paths
        .iter()
        .filter_map(|p| p.to_str())
        .map(|p| Retained::<AnyObject>::from(NSURL::fileURLWithPath(&NSString::from_str(p))))
        .collect();
    if urls.is_empty() {
        report_not_presented(sender);
        return;
    }
    let items = NSArray::<AnyObject>::from_retained_slice(&urls);
    // SAFETY: `items` is an `NSArray` of `NSURL`, which conforms to
    // `NSPasteboardWriting`, the item type the binding requires.
    let picker =
        unsafe { NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &items) };
    let bounds = view.bounds();
    let rect = view_rect(
        anchor.map(|a| a.rect),
        (bounds.size.width, bounds.size.height),
        view.isFlipped(),
    );
    // Before showing: the callback may run before the call below returns.
    let waiting = sender.map(|sender| report_choice(mtm, &picker, sender));
    picker.showRelativeToRect_ofView_preferredEdge(
        NSRect::new(
            NSPoint::new(rect.x0, rect.y0),
            NSSize::new(rect.width(), rect.height()),
        ),
        &view,
        NSRectEdge::MinY,
    );
    if let Some(key) = waiting
        && !is_on_screen(&view)
    {
        give_up(key);
    }
}

/// Whether `view` is in a window a picker can be shown from.
fn is_on_screen(view: &NSView) -> bool {
    view.window().is_some_and(|window| window.isVisible())
}

/// Release the picker held under `key` and resolve its call as not presented.
/// Nothing happens if the delegate was called already.
fn give_up(key: u64) {
    let Some((_picker, delegate)) = LIVE.with_borrow_mut(|live| live.release(key)) else {
        return;
    };
    // The cell is not borrowed while the sender runs the caller's waker.
    let sender = delegate.ivars().sender.borrow_mut().take();
    report_not_presented(sender);
}

/// Set a delegate resolving `sender` on `picker`, and hold both in [`LIVE`]
/// under the key returned.
fn report_choice(
    mtm: MainThreadMarker,
    picker: &Retained<NSSharingServicePicker>,
    sender: Sender,
) -> u64 {
    // No borrow of the slot is held across a message send.
    let key = LIVE.with_borrow_mut(KeepAlive::reserve);
    let delegate = PickerDelegate::new(mtm, key, sender);
    picker.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    LIVE.with_borrow_mut(|live| live.hold(key, (Retained::clone(picker), delegate)));
    key
}

/// Values held until something releases them, each under its own counter key.
struct KeepAlive<T> {
    next: u64,
    held: BTreeMap<u64, T>,
}

impl<T> KeepAlive<T> {
    const fn new() -> Self {
        Self {
            next: 0,
            held: BTreeMap::new(),
        }
    }

    /// A key no other call has been given.
    fn reserve(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Keep `value` alive under a [`Self::reserve`]d `key`.
    fn hold(&mut self, key: u64, value: T) {
        self.held.insert(key, value);
    }

    /// Hand back the value under `key`, once; the caller decides when it drops.
    #[must_use]
    fn release(&mut self, key: u64) -> Option<T> {
        self.held.remove(&key)
    }
}

/// A shown picker and the delegate it refers to weakly.
type Presentation = (Retained<NSSharingServicePicker>, Retained<PickerDelegate>);

thread_local! {
    /// The pickers awaiting their choice. Only the main thread touches it.
    static LIVE: RefCell<KeepAlive<Presentation>> = const { RefCell::new(KeepAlive::new()) };
}

/// The delegate's state for one picker.
struct DelegateIvars {
    /// This picker's entry in [`LIVE`].
    key: u64,
    /// The waiting call; taken by the first callback.
    sender: RefCell<Option<Sender>>,
}

define_class!(
    // SAFETY:
    // - `NSObject` has no subclassing requirements.
    // - This class implements `Drop` only through its ivars (no manual impl),
    //   so the macro's generated `dealloc` has nothing extra to uphold.
    #[unsafe(super(NSObject))]
    // The picker is shown, and calls its delegate, on the main thread; the
    // delegate is built there (`Self::alloc(mtm)`).
    #[thread_kind = MainThreadOnly]
    #[ivars = DelegateIvars]
    struct PickerDelegate;

    unsafe impl NSObjectProtocol for PickerDelegate {}

    // SAFETY: the one method is the protocol's optional
    // `- (void)sharingServicePicker:(NSSharingServicePicker *)
    // didChooseSharingService:(nullable NSSharingService *)`, with the
    // binding's argument and return types.
    unsafe impl NSSharingServicePickerDelegate for PickerDelegate {
        #[unsafe(method(sharingServicePicker:didChooseSharingService:))]
        fn did_choose(&self, _picker: &NSSharingServicePicker, service: Option<&NSSharingService>) {
            // Called by AppKit: nothing may unwind into its frame
            // (`docs/CODE_STANDARDS.md`'s no-unwind-across-FFI rule).
            if catch_unwind(AssertUnwindSafe(|| self.finish(service))).is_err() {
                log::error!("share: panic while handling the sharing picker's choice");
            }
        }
    }
);

impl PickerDelegate {
    fn new(mtm: MainThreadMarker, key: u64, sender: Sender) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars {
            key,
            sender: RefCell::new(Some(sender)),
        });
        // SAFETY: `NSObject`'s designated initializer, called on a freshly
        // allocated instance whose ivars are already set.
        unsafe { msg_send![super(this), init] }
    }

    /// Let the picker and this delegate go, and resolve the waiting call.
    fn finish(&self, service: Option<&NSSharingService>) {
        let Some(sender) = self.ivars().sender.borrow_mut().take() else {
            return;
        };
        let released = LIVE.with_borrow_mut(|live| live.release(self.ivars().key));
        if let Some((picker, delegate)) = released {
            // AppKit is still calling into both (`delegate` is `self`): let
            // them go when this run-loop turn's autorelease pool drains.
            let _ = Retained::autorelease_ptr(picker);
            let _ = Retained::autorelease_ptr(delegate);
        }
        sender.send(Ok(match service {
            Some(service) => ShareResult::Completed {
                activity: Some(service.title().to_string()),
            },
            None => ShareResult::Cancelled,
        }));
    }
}

/// The key window's content view, falling back to the main window's.
fn content_view(mtm: MainThreadMarker) -> Option<Retained<NSView>> {
    let app = NSApplication::sharedApplication(mtm);
    app.keyWindow()
        .and_then(|w| w.contentView())
        .or_else(|| app.mainWindow().and_then(|w| w.contentView()))
}

/// Map an optional top-left anchor to the view's coordinate space within a
/// view of `(width, height)`; a missing or non-finite anchor becomes a
/// zero-size rect at the centre.
fn view_rect(anchor: Option<kurbo::Rect>, size: (f64, f64), flipped: bool) -> kurbo::Rect {
    match anchor {
        Some(rect) if rect.is_finite() => {
            let r = rect.abs();
            if flipped {
                r
            } else {
                kurbo::Rect::new(r.x0, size.1 - r.y1, r.x1, size.1 - r.y0)
            }
        }
        _ => kurbo::Rect::from_center_size((size.0 / 2.0, size.1 / 2.0), (0.0, 0.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_alive_releases_each_value_once_and_only_on_request() {
        let value = std::rc::Rc::new(());
        let mut live = KeepAlive::new();
        let first = live.reserve();
        live.hold(first, std::rc::Rc::clone(&value));
        let second = live.reserve();
        live.hold(second, std::rc::Rc::clone(&value));
        assert_ne!(first, second);
        assert_eq!(std::rc::Rc::strong_count(&value), 3);

        drop(live.release(first));
        assert_eq!(std::rc::Rc::strong_count(&value), 2);
        assert!(live.release(first).is_none());
        assert_eq!(std::rc::Rc::strong_count(&value), 2);

        drop(live.release(second));
        assert_eq!(std::rc::Rc::strong_count(&value), 1);
        assert!(live.held.is_empty());
        assert!(![first, second].contains(&live.reserve()));
    }

    #[test]
    fn view_rect_flips_for_unflipped_views_only() {
        let a = kurbo::Rect::new(10.0, 20.0, 50.0, 60.0);
        assert_eq!(view_rect(Some(a), (100.0, 200.0), true), a);
        assert_eq!(
            view_rect(Some(a), (100.0, 200.0), false),
            kurbo::Rect::new(10.0, 140.0, 50.0, 180.0)
        );
    }

    #[test]
    fn view_rect_centres_without_a_usable_anchor() {
        let centre = kurbo::Rect::new(50.0, 100.0, 50.0, 100.0);
        assert_eq!(view_rect(None, (100.0, 200.0), false), centre);
        let bad = kurbo::Rect::new(f64::NAN, 0.0, 1.0, 1.0);
        assert_eq!(view_rect(Some(bad), (100.0, 200.0), true), centre);
    }
}
