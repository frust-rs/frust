//! The AppKit boundary: this crate's sanctioned-unsafe zone, and the only
//! module that talks to the Objective-C runtime directly.
//!
//! Everything else in the crate is safe Rust over `muda`'s and `winit`'s own
//! safe bindings; the one thing neither offers is a **reopen** signal — the
//! Dock-icon click that re-activates an app whose windows are all closed.
//! winit 0.30 surfaces no such event, and AppKit only reports it to
//! `NSApplication`'s delegate (`applicationShouldHandleReopen:`), which winit
//! owns and this crate must not displace. So the glue here observes the
//! *notification* instead — `NSApplicationDidBecomeActiveNotification`, posted
//! on the same activation — through an observer object of this crate's own,
//! registered on the default `NSNotificationCenter` beside winit's delegate
//! rather than in place of it.
//!
//! # The `unsafe` in this module
//!
//! Seven sites, each with a `SAFETY:` note at its call site, mirroring the
//! audit discipline of `frust-shell-android`'s `jni_glue` and
//! `frust-shell-ios`'s `ffi_glue`:
//!
//! 1. `define_class!`'s `#[unsafe(super(NSObject))]` / `#[unsafe(method(…))]`
//!    — declaring the observer class and the selector AppKit will call.
//! 2. `msg_send![super(this), init]` — `NSObject`'s designated initializer,
//!    run once on a freshly allocated instance.
//! 3. `NSNotificationCenter::addObserver_selector_name_object` — untyped in
//!    `objc2` (the observer, selector and object are all unchecked), plus the
//!    read of the `NSApplicationDidBecomeActiveNotification` `extern` static
//!    that names the notification.
//! 4. `NSNotificationCenter::removeObserver` in `Drop` — the other half of
//!    (3), and the reason [`AppActivationObserver`] is a retained handle
//!    rather than a fire-and-forget registration: the notification center
//!    keeps an **unretained** reference, so the observer must outlive the
//!    registration and the registration must end before the observer does.
//!
//! 5. `Retained::retain` on winit's raw-window-handle `NSView` in
//!    [`window_is_zoomed`] — how the `NSWindow` is reached (the
//!    `title_buttons` shape); everything after it is safe bindings.
//!
//! 6. `DispatchSource::new` with the memory-pressure source type — the raw
//!    `dispatch_source_create`, whose type/handle/mask arguments are unchecked,
//!    plus the read of the `_dispatch_source_type_memorypressure` `extern`
//!    static that names the type ([`MemoryPressureSource`]).
//! 7. `DispatchSource::set_event_handler_with_block` — hands libdispatch the
//!    handler block pointer, which it copies. Resume and cancel go through
//!    `dispatch2`'s safe bindings.
//!
//! # No unwind across the AppKit boundary
//!
//! The observer method is called by AppKit, so a panic escaping it would
//! unwind into an Objective-C frame — undefined behavior, not a bug (see
//! `docs/CODE_STANDARDS.md`). The body is wrapped in `catch_unwind`, the
//! `frust_shell_common::guard` contract applied locally (this crate does not
//! depend on `frust-shell-common`).
//!
//! # What this module deliberately does *not* do
//!
//! The application's activation policy is winit's: it sets
//! `NSApplicationActivationPolicy` itself while launching (overridable through
//! `EventLoopBuilderExtMacOS::with_activation_policy`), so a second, competing
//! `setActivationPolicy:` here would only be able to disagree with it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use block2::RcBlock;
use dispatch2::{
    _dispatch_source_type_memorypressure, DispatchObject, DispatchQueue, DispatchQueueAttr,
    DispatchRetained, DispatchSource,
};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSApplication, NSApplicationDidBecomeActiveNotification, NSEventType, NSView};
use objc2_foundation::{NSBundle, NSNotification, NSNotificationCenter, NSString};

use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use crate::PendingPressure;
use crate::lifecycle::Lifecycle;
use crate::menu::MenuWaker;

define_class!(
    // SAFETY:
    // - `NSObject` imposes no subclassing requirements.
    // - `ActivationObserver` does not implement `Drop` (the handle that owns
    //   it does).
    #[unsafe(super(NSObject))]
    // AppKit posts the notification on the main thread, and the `Lifecycle`
    // this drives is the main thread's own.
    #[thread_kind = MainThreadOnly]
    #[ivars = Arc<Lifecycle>]
    struct ActivationObserver;

    impl ActivationObserver {
        /// `NSApplicationDidBecomeActiveNotification`'s callback: the app was
        /// re-activated, which is as close as AppKit's notification vocabulary
        /// gets to "reopen" (see the module docs).
        ///
        /// The selector is namespaced because it is added to a class of this
        /// crate's own — nothing else may claim the same name on it.
        #[unsafe(method(frustApplicationDidBecomeActive:))]
        fn did_become_active(&self, _notification: &NSNotification) {
            let lifecycle = Arc::clone(self.ivars());
            // A panic here would unwind into AppKit's dispatch (see the
            // module docs); swallow and log it instead.
            let result = catch_unwind(AssertUnwindSafe(move || lifecycle.on_app_activated()));
            if result.is_err() {
                log::error!(
                    "frust-shell-macos: panic while handling an app re-activation; the window \
                     may stay hidden"
                );
            }
        }
    }

    unsafe impl NSObjectProtocol for ActivationObserver {}
);

impl ActivationObserver {
    fn new(mtm: MainThreadMarker, lifecycle: Arc<Lifecycle>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(lifecycle);
        // SAFETY: `init` is `NSObject`'s designated initializer, sent once to
        // a freshly allocated instance whose ivars are already set.
        unsafe { msg_send![super(this), init] }
    }
}

/// A live registration for the app-activation ("reopen") notification, driving
/// [`Lifecycle::on_app_activated`] until it is dropped.
///
/// Dropping it unregisters — see the module docs for why that is not optional.
pub(crate) struct AppActivationObserver {
    observer: Retained<ActivationObserver>,
}

impl AppActivationObserver {
    /// Register on the default notification center, or `None` off the main
    /// thread (where AppKit may not be touched at all).
    ///
    /// The caller is `DesktopExtensions::on_window_created`, which the shared
    /// core runs on the winit event loop's thread — the main thread on macOS —
    /// so `None` means something is structurally wrong rather than that reopen
    /// is unavailable, and is logged as such.
    pub(crate) fn install(lifecycle: Arc<Lifecycle>) -> Option<Self> {
        let Some(mtm) = MainThreadMarker::new() else {
            log::error!(
                "frust-shell-macos: not on the main thread; Dock-click reopen will not work"
            );
            return None;
        };

        let observer = ActivationObserver::new(mtm, lifecycle);
        let center = NSNotificationCenter::defaultCenter();
        // SAFETY:
        // - `observer` is an instance of a class that implements the selector
        //   below, and it stays alive (retained by the returned handle) until
        //   `Drop` unregisters it — the center holds it unretained.
        // - `frustApplicationDidBecomeActive:` is declared on that class with
        //   the single-`NSNotification` signature AppKit invokes.
        // - `NSApplicationDidBecomeActiveNotification` is AppKit's own
        //   notification-name static, read only after AppKit is loaded (this
        //   runs from a live event loop).
        // - Passing `None` as the object observes the notification from any
        //   sender, which for an application-level notification is the only
        //   sender there is.
        unsafe {
            center.addObserver_selector_name_object(
                &observer,
                sel!(frustApplicationDidBecomeActive:),
                Some(NSApplicationDidBecomeActiveNotification),
                None,
            );
        }

        Some(Self { observer })
    }
}

impl Drop for AppActivationObserver {
    fn drop(&mut self) {
        let center = NSNotificationCenter::defaultCenter();
        // SAFETY: `observer` is the object registered in `install` and is
        // still alive here (its `Retained` is dropped after this body), so the
        // center is left holding no dangling reference.
        unsafe { center.removeObserver(&self.observer) };
    }
}

impl std::fmt::Debug for AppActivationObserver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppActivationObserver").finish()
    }
}

/// The main bundle's user-facing name — `CFBundleDisplayName` if the app sets
/// one, else `CFBundleName` — or `None` for a process running outside a
/// `.app` bundle (a bare `cargo run` preview), whose info dictionary carries
/// neither key. Feeds [`crate::resolve_app_name`]'s middle step so a bundled
/// app's default menu items say "Quit Gate App", not "Quit gate_app"
/// (macbook-gate-r2 finding F-4); safe `objc2-foundation` bindings
/// throughout, so this adds no site to the module's `unsafe` inventory.
pub(crate) fn bundle_display_name() -> Option<String> {
    let info = NSBundle::mainBundle().infoDictionary()?;
    for key in ["CFBundleDisplayName", "CFBundleName"] {
        let Some(value) = info.objectForKey(&NSString::from_str(key)) else {
            continue;
        };
        if let Some(name) = value.downcast_ref::<NSString>() {
            let name = name.to_string();
            if !name.trim().is_empty() {
                return Some(name);
            }
        }
    }
    None
}

/// Whether `window` fills its screen's visible frame (within 1 pt), read without
/// touching the style mask — the maximized flag for an undecorated window, where
/// winit's `is_maximized` toggles `Titled | Resizable` around `isZoomed` and so
/// cancels AppKit's incremental edge-drag resize on every `Resized`. `None` off
/// the main thread or without a window/screen. Matches the frame a zoom produces.
pub(crate) fn window_is_zoomed(window: &Window) -> Option<bool> {
    MainThreadMarker::new()?;
    let handle = window.window_handle().ok()?;
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return None;
    };
    // SAFETY: `ns_view` is the live content view winit owns for `window`, which
    // the caller borrows for this whole call; `Retained::retain` takes a +1 of
    // our own instead of stealing winit's.
    let view: Retained<NSView> =
        unsafe { Retained::retain(appkit.ns_view.cast::<NSView>().as_ptr()) }?;
    let ns_window = view.window()?;
    let frame = ns_window.frame();
    let visible = ns_window.screen()?.visibleFrame();
    let close = |a: f64, b: f64| (a - b).abs() <= 1.0;
    Some(
        close(frame.origin.x, visible.origin.x)
            && close(frame.origin.y, visible.origin.y)
            && close(frame.size.width, visible.size.width)
            && close(frame.size.height, visible.size.height),
    )
}

/// Terminate the app the way the predefined Quit item did: `-[NSApplication terminate:]`.
///
/// winit's delegate then ends the event loop, so `run_app` returns and the pipeline cache
/// persists as on any other exit. Returns `false` off the main thread, where AppKit may not
/// be touched and nothing was done. Safe bindings throughout, so this adds no `unsafe` site.
pub(crate) fn terminate_app() -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    NSApplication::sharedApplication(mtm).terminate(None);
    true
}

/// Whether the event AppKit is dispatching right now is a key press.
///
/// `muda`'s menu handler runs synchronously inside AppKit's dispatch of the event that chose the
/// item, so this tells a key equivalent (`KeyDown`) from a click on the item (a mouse event).
/// `false` off the main thread, and when no event is being dispatched. Safe bindings throughout,
/// so this adds no `unsafe` site.
pub(crate) fn current_event_is_key_down() -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    NSApplication::sharedApplication(mtm)
        .currentEvent()
        .is_some_and(|event| event.r#type() == NSEventType::KeyDown)
}

/// The label of the private serial queue the memory-pressure handler runs on.
const PRESSURE_QUEUE_LABEL: &str = "dev.frust.shell-macos.memory-pressure";

/// A live libdispatch memory-pressure source: while it exists, `WARN` and
/// `CRITICAL` transitions are recorded in the shared [`PendingPressure`] slot
/// and `waker` is asked for one frame so `pump` delivers them on the UI thread.
///
/// The handler runs on a private serial queue, never the UI thread, so it only
/// touches the atomic slot and the waker (`request_redraw` is callable from
/// any thread). It fires solely when the OS reports a transition, so an app
/// under no pressure is never woken by it. Dropping the handle cancels the
/// source.
pub(crate) struct MemoryPressureSource {
    source: DispatchRetained<DispatchSource>,
}

impl MemoryPressureSource {
    /// Create, arm and resume the source.
    pub(crate) fn install(pending: Arc<PendingPressure>, waker: Arc<dyn MenuWaker>) -> Self {
        let queue = DispatchQueue::new(PRESSURE_QUEUE_LABEL, DispatchQueueAttr::SERIAL);
        let mask = crate::FLAG_WARN | crate::FLAG_CRITICAL;
        // SAFETY: the type is libdispatch's own memory-pressure source type
        // (its `extern` static is address-taken, never read); handle 0 is what
        // that type requires, and `mask` holds only flags defined for it.
        let source = unsafe {
            DispatchSource::new(
                std::ptr::addr_of!(_dispatch_source_type_memorypressure).cast_mut(),
                0,
                mask,
                Some(&queue),
            )
        };
        let handler_source = source.clone();
        let handler = RcBlock::new(move || {
            // A panic must not unwind into libdispatch (see the module docs).
            let result = catch_unwind(AssertUnwindSafe(|| {
                if let Some(level) = crate::level_from_flags(handler_source.data()) {
                    pending.record(level);
                    waker.wake();
                }
            }));
            if result.is_err() {
                log::error!("frust-shell-macos: panic in the memory-pressure handler");
            }
        });
        // SAFETY: `source` is live and not yet resumed; the pointer is a valid
        // `void (^)(void)` block, which libdispatch copies before returning,
        // so our `RcBlock` may drop afterwards.
        unsafe {
            source.set_event_handler_with_block(
                std::ptr::from_ref::<block2::DynBlock<dyn Fn()>>(&handler).cast_mut(),
            );
        }
        source.resume();
        Self { source }
    }
}

impl Drop for MemoryPressureSource {
    fn drop(&mut self) {
        self.source.cancel();
    }
}

impl std::fmt::Debug for MemoryPressureSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryPressureSource").finish()
    }
}
