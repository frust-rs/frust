//! The iOS/iPadOS sheet arm: a plugin-owned `UIViewController` subclass
//! ([`FrustNativeSheetController`]) whose view is a `UIStackView` of native
//! rows, presented as a page sheet under `UISheetPresentationController` —
//! built, presented and resolved on the main thread over
//! `super::apple_host`'s shared helpers (the main-queue hop, host discovery
//! and the live-presentation guard), exactly like the alert arm
//! (`super::apple_alert`).
//!
//! # Mapping
//!
//! | [`SheetSpec`] | UIKit |
//! |---|---|
//! | `content.title` | a `UILabel`, bold system 22 pt, wrapping |
//! | `content.message` | a `UILabel`, system 17 pt, `secondaryLabelColor`, wrapping |
//! | `content.image` | a `UIImageView` (`imageWithData:`), aspect-fit, at most [`IMAGE_MAX_HEIGHT`] tall; undecodable bytes omit the row (logged) |
//! | `content.actions[i]` | a large-size `UIButtonConfiguration` `UIButton` tagged `i`, target-action on the controller; `Default` filled (the tint), `Destructive` filled `systemRedColor`, `Cancel` tinted (the tint) |
//! | `detents` | `sheetPresentationController.detents`: `mediumDetent` / `largeDetent` / `customDetentWithIdentifier:resolver:` (`Custom`: fraction × `maximumDetentValue`; `Content`: the content's fitting height, at most `maximumDetentValue`) |
//! | `selected` | `selectedDetentIdentifier` |
//! | `grabber` | `prefersGrabberVisible` |
//! | `scrolling_expands` | `prefersScrollingExpandsWhenScrolledToEdge` |
//! | `largest_undimmed` | `largestUndimmedDetentIdentifier` |
//! | `corner_radius` | `preferredCornerRadius` |
//! | `dismissible` | `presentationControllerShouldDismiss:` |
//! | `tint` / `dark` | the root view's `tintColor` / the controller's `overrideUserInterfaceStyle` |
//! | `background` | the root view's `backgroundColor`, in place of `systemBackgroundColor` |
//! | (always) | `modalPresentationStyle = .pageSheet`, `prefersEdgeAttachedInCompactHeight = true`, `widthFollowsPreferredContentSizeWhenEdgeAttached = true` |
//!
//! The rows stack top to bottom inside the safe area, top-aligned (the stack
//! is pinned at the top and leading/trailing edges, and bounded — not pinned
//! — at the bottom), so a medium detent shows the head of the content and a
//! large one the rest. A row stack taller than the sheet is squeezed, the
//! message and image before the action rows. No `platform_view` slot is ever
//! mounted inside the sheet (`docs/CODE_STANDARDS.md`'s Platform-View
//! Conventions: a presented controller is not a slot); frust content arrives
//! only as a frust body.
//!
//! # A frust body
//!
//! A spec from `show_native_sheet_view` carries the body's hosted-surface id
//! (`super::view_sheet`) and a title at most. [`Host::show_sheet`] refuses it
//! on the spot with [`wire::no_surface_error`]`(`[`wire::SURFACE_NO_SHELL`]`)`
//! when the shell's `FrustViewHost` class (looked up by name: this crate links
//! no Swift) does not answer `+acquireHostedSurface:` and
//! `+releaseHostedSurface:`. The sheet keeps its grabber and native title;
//! below the title an empty, clipping container fills the safe area at every
//! detent over the system background. The shell builds the body's view only
//! once a frame carried the id, so after presenting, the arm asks for it every
//! [`hosted_body::RETRY_INTERVAL`] (a main-queue timer, never blocking) and
//! closes the sheet with [`wire::SURFACE_TIMED_OUT`] after
//! [`wire::HOSTED_SURFACE_WAIT_MS`]. The view is placed at the container's
//! bounds with flexible width and height, hidden while those are empty, so it
//! never shows outside the sheet or at a wrong size. It sizes, touches and
//! scrolls by itself: its own drag recognizer keeps a drag frust scrolls and
//! hands any other to the sheet's pan; `prefersScrollingExpandsWhenScrolledToEdge`
//! has no scroll view to act on. Every terminal path hands the view back
//! (`+releaseHostedSurface:`) before the outcome is sent ([`LiveSheet::finish`]);
//! [`hosted_body::BodyLink`] holds the order.
//!
//! # Availability, checked at runtime
//!
//! The crate's floor is iOS 15, which has `UISheetPresentationController`,
//! medium/large detents, the grabber and `largestUndimmedDetentIdentifier`.
//! Custom detents are iOS 16+, and the bindings carry no availability `cfg`,
//! so [`custom_detents_available`] asks the runtime
//! (`UISheetPresentationControllerDetent` answering
//! `customDetentWithIdentifier:resolver:`) before building one. Below 16 a
//! [`Detent::Custom`] becomes the nearest of medium (`f <= 0.75`) or large
//! and [`Detent::Content`] becomes medium ([`Detent::system_fallback`]),
//! duplicates collapse, and one warning is logged per process.
//!
//! # A content-sized detent
//!
//! [`Detent::Content`]'s resolver measures the row stack at the sheet's width
//! and adds the top and bottom insets; UIKit adds the bottom safe area to a
//! detent's value itself. Every layout pass measures again and, when the
//! height moved, invalidates the detents so UIKit asks anew. Every font in the
//! measured stack is a fixed point size, so only a rotation or a width change
//! can move the height. A sheet with a frust body has no content height and
//! presents medium instead.
//!
//! # iPad in regular width ignores detents
//!
//! UIKit presents a page sheet in a regular-width iPad window as a centered
//! form sheet at a fixed size; only an edge-attached sheet (compact width,
//! or compact height with `prefersEdgeAttachedInCompactHeight`) rests at its
//! detents. The arm configures the detents anyway (they take effect the
//! moment the window turns compact — Slide Over, Split View) and never
//! fakes parity — `docs/LIMITATIONS.md`'s
//! `native-sheet-ipad-regular-width-detents`.
//!
//! # Resolution
//!
//! Every path resolves the presentation by first taking its live entry back
//! **by generation** (`apple_host::take_live_as`) — the first path to get
//! there wins, and every later one finds nothing:
//!
//! - **An action row** (not an event row) — the controller's
//!   `frustSheetAction:` reads the button's tag → the sheet dismisses itself
//!   (`dismissViewControllerAnimated:completion:`) and resolves
//!   [`SheetOutcome::Action`] from the completion, so the caller's
//!   continuation never races a sheet still sliding away.
//! - **A swipe-down** (only when `presentationControllerShouldDismiss:`
//!   answered `dismissible`) — `presentationControllerDidDismiss:` →
//!   [`SheetOutcome::Dismissed`]`(`[`DismissReason::User`]`)`.
//! - **[`super::SheetHandle::dismiss`] / [`super::dismiss`]** — the same
//!   self-dismissal, resolving `Dismissed(Programmatic)` from its
//!   completion. A dismiss arriving while UIKit is already dismissing the
//!   sheet for the user (an interactive swipe in progress) records itself
//!   as pending instead of racing it: if the swipe completes,
//!   `presentationControllerDidDismiss:` resolves it as the user's; if the
//!   swipe is cancelled, `viewDidAppear:` (which UIKit calls again once the
//!   sheet is fully back) retries the dismiss, so the request is never
//!   silently dropped.
//! - **The host going away** — the scene disconnecting
//!   (`UISceneDidDisconnectNotification` for the presenting window's scene),
//!   or the sheet disappearing with no presenter left (the app tore down the
//!   controller it was presented from: `viewDidDisappear:`, checked one
//!   main-queue turn later so a swipe-down's own callback wins) →
//!   [`SheetOutcome::HostLost`]. A sheet merely covered by another
//!   presentation still has its presenter and stays live.
//! - **UIKit refusing to present** (the anchor controller left the window
//!   hierarchy between discovery and presentation) → [`PresentError::NoHost`].
//!
//! Detent changes are not outcomes: `sheetPresentationControllerDidChangeSelectedDetentIdentifier:`
//! maps the identifier back through the controller's own table and calls
//! [`SheetSpec::on_detent`]'s listener, leaving the entry live.
//! [`super::SheetHandle::select_detent`] animates `selectedDetentIdentifier`
//! (`animateChanges:`) and, following UIKit, is not echoed back.
//!
//! # One object per presentation
//!
//! The alert arm needs a separate delegate object because Apple forbids
//! subclassing `UIAlertController`. A sheet presents a controller this crate
//! owns, so the one `define_class!` object is the whole family: the
//! presented controller, its sheet presentation controller's delegate
//! (adaptive + sheet callbacks, a weak UIKit property), every action
//! button's target (weak too) and the scene-disconnect observer. It carries
//! its generation, its action ids, its detent table and the detent listener
//! as ivars; the live entry ([`LiveSheet`]) holds it strongly with the
//! sender and the custom-detent resolver blocks. Nothing it holds points
//! back at it, so there is no retain cycle. On resolution the controller is
//! **autoreleased**, not released: the resolving call usually runs inside
//! one of its own methods.
//!
//! # A displaced presentation
//!
//! As in the alert arm: a caller dropping its future frees its Busy slot,
//! not the presentation, so a newer sheet can find an older alert or sheet
//! still live — both abandoned, since a sheet is accepted only with neither
//! slot taken. Each goes down through the shared
//! [`super::apple_host::LivePresentation::dismiss`] seam, the alert first
//! ([`super::apple_host::dismiss_all_then`]), and this sheet presents from
//! the last dismissal's completion, from a freshly discovered anchor — a
//! displaced entry already mid-dismissal for some other reason resolves and
//! hands over from that same completion, never re-parked under its own
//! generation ([`super::apple_host::displaced_action`]).
//!
//! # An alert over the sheet
//!
//! An alert requested while this sheet is live is presented from this
//! sheet's controller (the topmost one), above it; the sheet stays live and
//! is not "covered" for `viewDidDisappear:` purposes (it keeps its
//! presenter). When the sheet ends by any path, UIKit removes that alert
//! with it, and the [`SheetSender`] the sheet resolves through has the alert
//! arm resolve it `Cancelled` first (`apple_alert`'s *Over a sheet*). An
//! event row ([`SheetSpec::on_row_tap`]) is how a row opens one: its tap
//! calls the row's listener and leaves the sheet up.
//!
//! # `unsafe`
//!
//! Each site carries its own `SAFETY` comment: the controller's `init` and
//! its `viewDidDisappear:`/`viewDidAppear:`/`viewDidLayoutSubviews` super
//! calls; the two runtime-resolved `FrustViewHost` class messages; the sheet
//! presentation controller's weak `setDelegate:`; each button's weak
//! `addTarget:action:forControlEvents:`; `UIView.setTintColor:` (an
//! unannotated-nullability setter); a custom detent resolver's borrow of its
//! context pointer; reading UIKit's extern constants (the medium/large
//! detent identifiers, `UISheetPresentationControllerDetentInactive`,
//! `UISceneDidDisconnectNotification`); and the selector-based
//! `addObserver:selector:name:object:` / `removeObserver:` pair.

#[cfg(not(target_os = "ios"))]
compile_error!("the UIKit sheet arm targets iOS only");

use std::cell::{Cell, OnceCell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::NonNull;
use std::sync::Arc;
use std::time::Instant;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{
    AnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class,
    msg_send, sel,
};
use objc2_core_foundation::{CGFloat, CGSize};
use objc2_foundation::{
    NSArray, NSAttributedString, NSData, NSDictionary, NSNotification, NSNotificationCenter,
    NSString,
};
use objc2_ui_kit::{
    NSFontAttributeName, NSLayoutConstraint, UIAdaptivePresentationControllerDelegate, UIButton,
    UIButtonConfiguration, UIButtonConfigurationSize, UIColor, UIControlEvents, UIFont, UIImage,
    UIImageView, UILabel, UILayoutConstraintAxis, UIModalPresentationStyle,
    UIPresentationController, UIResponder, UISceneDidDisconnectNotification,
    UISheetPresentationController, UISheetPresentationControllerDelegate,
    UISheetPresentationControllerDetent, UISheetPresentationControllerDetentIdentifierLarge,
    UISheetPresentationControllerDetentIdentifierMedium,
    UISheetPresentationControllerDetentInactive,
    UISheetPresentationControllerDetentResolutionContext, UIStackView, UIStackViewAlignment,
    UIUserInterfaceStyle, UIView, UIViewAutoresizing, UIViewContentMode, UIViewController,
};

use super::apple_host::{
    AfterDismiss, DisplacedAction, LivePresentation, dismiss_all_then, dismiss_live,
    displaced_action, install_live, on_main, on_main_after, presenting_anchor, take_live_as,
    take_stale,
};
use super::hosted_body::{self, BodyLink, BodyTick};
use super::{
    ActionRole, Detent, DismissReason, PresentError, RowListener, SheetHost, SheetOutcome,
    SheetSender, SheetSpec, effective_detent, wire,
};
use crate::controls::platform::{set_label_font, set_label_text_color, ui_color};

/// The tallest an image row may grow, in points — a sheet's image is an
/// illustration, not a viewer.
const IMAGE_MAX_HEIGHT: CGFloat = 200.0;
/// Vertical space between rows, in points.
const ROW_SPACING: CGFloat = 12.0;
/// The content's inset from the safe area: top (clearing the grabber),
/// sides, and the minimum bottom margin.
const TOP_INSET: CGFloat = 28.0;
const SIDE_INSET: CGFloat = 20.0;
const BOTTOM_INSET: CGFloat = 20.0;
/// An action row's minimum height — Apple's 44 pt hit target.
const ACTION_MIN_HEIGHT: CGFloat = 44.0;
/// Auto Layout's required priority, and its fitting-size one: measure a
/// stack at a fixed width, as short as its rows allow.
const PRIORITY_REQUIRED: f32 = 1000.0;
const PRIORITY_FITTING: f32 = 50.0;
/// How far below a label's default an image and then the message give way
/// when the rows are taller than the sheet; the action rows never do.
const MESSAGE_COMPRESSION: f32 = 749.0;
const IMAGE_COMPRESSION: f32 = 748.0;
/// A change in content height smaller than this is rounding, not a change.
const HEIGHT_TOLERANCE: CGFloat = 0.5;
/// The identifier of the content-sized detent.
const CONTENT_IDENTIFIER: &str = "dev.frust.nativewidgets.sheet.content";
/// The shell class serving hosted surfaces, resolved by name at runtime.
const VIEW_HOST_CLASS: &std::ffi::CStr = c"FrustViewHost";
/// Just below required: a sheet too short for the title gives the body a
/// zero height instead of breaking a required constraint.
const BODY_BOTTOM_PRIORITY: f32 = 999.0;

/// A custom detent's resolver block — UIKit's
/// `CGFloat (^)(id<UISheetPresentationControllerDetentResolutionContext>)`.
type DetentResolver = RcBlock<
    dyn Fn(
        NonNull<ProtocolObject<dyn UISheetPresentationControllerDetentResolutionContext>>,
    ) -> CGFloat,
>;

/// The iOS host: `super::SheetHost` over `UISheetPresentationController`.
pub(crate) struct Host;

impl SheetHost for Host {
    fn show_sheet(spec: SheetSpec, tx: SheetSender, generation: u64) -> Result<(), PresentError> {
        hosted_body::admit(spec.hosted_surface.is_some(), || {
            view_host_class().is_some()
        })
        .inspect_err(|_| {
            log::warn!(
                "frust-native-widgets: a sheet with a frust body was refused: the app's \
                     FrustViewHost serves no hosted surfaces"
            );
        })?;
        on_main(move |mtm| start(mtm, spec, tx, generation));
        Ok(())
    }

    fn dismiss(generation: u64) {
        dismiss_live(generation);
    }

    fn select_detent(generation: u64, detent: Detent) {
        on_main(move |mtm| {
            if let Some(live) = take_live_as::<LiveSheet>(mtm, generation) {
                live.select(detent);
                park(mtm, generation, live);
            }
        });
    }
}

/// The shell's `FrustViewHost` class when it answers both hosted-surface
/// class messages (module doc's *A frust body*); `None` for a shell without
/// hosted surfaces. A runtime lookup, safe from any thread.
fn view_host_class() -> Option<&'static AnyClass> {
    let class = AnyClass::get(VIEW_HOST_CLASS)?;
    let meta = class.metaclass();
    (meta.responds_to(sel!(acquireHostedSurface:)) && meta.responds_to(sel!(releaseHostedSurface:)))
        .then_some(class)
}

/// `+[FrustViewHost acquireHostedSurface:]`: the body's view, taken out of
/// any container, or `None` until the shell built it (and after its dispose).
fn acquire_hosted_surface(_mtm: MainThreadMarker, surface: u64) -> Option<Retained<UIView>> {
    let class = view_host_class()?;
    // SAFETY: `view_host_class` checked that the class answers this selector,
    // which the shell declares as `@objc(acquireHostedSurface:) static func
    // (UInt64) -> UIView?`: one `unsigned long long` argument, a nullable
    // `UIView` returned at +0 (retained here), called on the main thread as
    // the shell requires (`_mtm`).
    unsafe { msg_send![class, acquireHostedSurface: surface] }
}

/// `+[FrustViewHost releaseHostedSurface:]`: hand the body's view back (it
/// leaves its container and its gesture ends); a no-op for an unknown id.
fn release_hosted_surface(_mtm: MainThreadMarker, surface: u64) {
    let Some(class) = view_host_class() else {
        return;
    };
    // SAFETY: as in `acquire_hosted_surface`: a checked selector declared as
    // `@objc(releaseHostedSurface:) static func (UInt64)`, returning nothing,
    // called on the main thread.
    let _: () = unsafe { msg_send![class, releaseHostedSurface: surface] };
}

/// Whether this OS builds custom detents (iOS 16+) — see the module doc's
/// *Availability*. `customDetentWithIdentifier:resolver:` is a class
/// method, so the question goes to the metaclass.
fn custom_detents_available() -> bool {
    UISheetPresentationControllerDetent::class()
        .metaclass()
        .responds_to(sel!(customDetentWithIdentifier:resolver:))
}

/// The identifier UIKit knows `detent` by: the system constants for
/// medium/large, a stable, fraction-derived name for a custom one.
fn identifier(detent: Detent) -> Retained<NSString> {
    match detent {
        // SAFETY: both are UIKit constant `NSString`s, initialized before
        // any Rust code runs (the same claim the alert arm makes for
        // `UISceneDidDisconnectNotification`).
        Detent::Medium => unsafe { UISheetPresentationControllerDetentIdentifierMedium }.retain(),
        // SAFETY: as above.
        Detent::Large => unsafe { UISheetPresentationControllerDetentIdentifierLarge }.retain(),
        Detent::Custom(fraction) => NSString::from_str(&format!(
            "dev.frust.nativewidgets.sheet.custom.{:016x}",
            fraction.to_bits()
        )),
        Detent::Content => NSString::from_str(CONTENT_IDENTIFIER),
    }
}

/// Build the UIKit detent for `detent` (already effective), keeping a custom
/// or content-sized detent's resolver block in `resolvers`.
fn detent_object(
    mtm: MainThreadMarker,
    detent: Detent,
    controller: &FrustNativeSheetController,
    resolvers: &mut Vec<DetentResolver>,
) -> Retained<UISheetPresentationControllerDetent> {
    match detent {
        Detent::Medium => UISheetPresentationControllerDetent::mediumDetent(mtm),
        Detent::Large => UISheetPresentationControllerDetent::largeDetent(mtm),
        Detent::Custom(fraction) => {
            let resolver: DetentResolver = RcBlock::new(
                move |context: NonNull<
                    ProtocolObject<dyn UISheetPresentationControllerDetentResolutionContext>,
                >| {
                    // No unwind may cross back into UIKit's layout pass; a
                    // panic (none is expected) makes the detent inactive.
                    catch_unwind(AssertUnwindSafe(|| {
                        // SAFETY: UIKit passes a live, non-null context
                        // object for the duration of this call.
                        let context = unsafe { context.as_ref() };
                        context.maximumDetentValue() * fraction
                    }))
                    // SAFETY: a UIKit constant `CGFloat`, initialized
                    // before any Rust code runs.
                    .unwrap_or(unsafe { UISheetPresentationControllerDetentInactive })
                },
            );
            let object = UISheetPresentationControllerDetent::customDetentWithIdentifier_resolver(
                Some(&identifier(detent)),
                &resolver,
                mtm,
            );
            resolvers.push(resolver);
            object
        }
        Detent::Content => {
            // Weak: the controller owns the sheet controller that owns the
            // detent that owns this block.
            let controller = Weak::from(controller);
            let resolver: DetentResolver = RcBlock::new(
                move |context: NonNull<
                    ProtocolObject<dyn UISheetPresentationControllerDetentResolutionContext>,
                >| {
                    catch_unwind(AssertUnwindSafe(|| {
                        // SAFETY: as in the `Custom` resolver above.
                        let context = unsafe { context.as_ref() };
                        let maximum = context.maximumDetentValue();
                        match controller.load().and_then(|c| c.resolve_content_height()) {
                            Some(height) => height.min(maximum),
                            // Nothing measurable yet: about half, until the
                            // next layout pass measures again.
                            None => maximum * 0.5,
                        }
                    }))
                    // SAFETY: a UIKit constant `CGFloat`, initialized
                    // before any Rust code runs.
                    .unwrap_or(unsafe { UISheetPresentationControllerDetentInactive })
                },
            );
            let object = UISheetPresentationControllerDetent::customDetentWithIdentifier_resolver(
                Some(&identifier(detent)),
                &resolver,
                mtm,
            );
            resolvers.push(resolver);
            object
        }
    }
}

/// The main-queue half of a request: build the sheet, park it as the live
/// entry, then present it (after taking down displaced ones, if any).
fn start(mtm: MainThreadMarker, spec: SheetSpec, tx: SheetSender, generation: u64) {
    let live = LiveSheet::build(mtm, &spec, tx, generation);
    // An abandoned alert first (it is above an abandoned sheet), then the
    // sheet this one displaces; each runs the next from its dismissal's
    // completion (module doc's *A displaced presentation*).
    let stale_alert = take_stale(mtm, false, None);
    let displaced: Vec<_> = stale_alert
        .into_iter()
        .chain(install_live(mtm, generation, Box::new(live)))
        .collect();
    let then: AfterDismiss = Box::new(move |mtm| present_live(mtm, generation));
    dismiss_all_then(mtm, displaced, then);
}

/// Present the live entry for `generation` from a freshly discovered anchor.
/// A no-op when the entry is gone (resolved while a displaced sheet was
/// being taken down).
fn present_live(mtm: MainThreadMarker, generation: u64) {
    let Some(live) = take_live_as::<LiveSheet>(mtm, generation) else {
        return;
    };
    let Some(presenter) = presenting_anchor(mtm) else {
        live.finish(Err(PresentError::NoHost));
        return;
    };

    // The width a content-sized detent measures at until the sheet's view has
    // one of its own.
    if let Some(view) = presenter.view() {
        live.controller
            .ivars()
            .presenter_width
            .set(view.bounds().size.width);
    }
    presenter.presentViewController_animated_completion(&live.controller, true, None);
    if live.controller.presentingViewController().is_none() {
        log::warn!(
            "frust-native-widgets: UIKit refused to present the sheet (the presenting controller \
             is not in a window hierarchy)"
        );
        live.finish(Err(PresentError::NoHost));
        return;
    }

    let scene = presenter
        .view()
        .and_then(|view| view.window())
        .and_then(|window| window.windowScene());
    if let Some(scene) = scene {
        live.controller.observe_disconnect(&scene);
    } else {
        log::debug!(
            "frust-native-widgets: the presenting controller has no window scene; the sheet's \
             scene-disconnect HostLost is not observed"
        );
    }
    let has_body = live.controller.body_presented(Instant::now());
    park(mtm, generation, live);
    if has_body {
        attach_step(mtm, generation);
    }
}

/// One try at placing the live sheet's frust body (module doc's *A frust
/// body*): attach the view once the shell has it, ask again a frame later
/// while the wait lasts, close the sheet once it is spent. A no-op once the
/// sheet resolved, so a retry still queued then attaches nothing.
fn attach_step(mtm: MainThreadMarker, generation: u64) {
    let Some(live) = take_live_as::<LiveSheet>(mtm, generation) else {
        return;
    };
    match live.controller.body_tick(mtm, Instant::now()) {
        BodyTick::Attach(view) => {
            live.controller.attach_body(&view);
            park(mtm, generation, live);
        }
        BodyTick::Retry => {
            park(mtm, generation, live);
            retry_attach(generation);
        }
        // Mid-swipe the swipe resolves it, or a cancelled one brings the
        // sheet back for the next try to close.
        BodyTick::TimedOut if live.controller.isBeingDismissed() => {
            park(mtm, generation, live);
            retry_attach(generation);
        }
        BodyTick::TimedOut => {
            log::warn!(
                "frust-native-widgets: the sheet's frust body got no hosted surface view within \
                 {} ms; closing the sheet",
                wire::HOSTED_SURFACE_WAIT_MS
            );
            live.close(
                mtm,
                Err(wire::no_surface_error(wire::SURFACE_TIMED_OUT)),
                None,
            );
        }
        BodyTick::Stop => park(mtm, generation, live),
    }
}

/// Queue the next [`attach_step`] for `generation`.
fn retry_attach(generation: u64) {
    on_main_after(hosted_body::RETRY_INTERVAL, move |mtm| {
        attach_step(mtm, generation);
    });
}

/// Re-park `live` under `generation`, which nothing else can have claimed
/// during this main-queue turn (anything that was is taken down).
fn park(mtm: MainThreadMarker, generation: u64, live: Box<LiveSheet>) {
    if let Some(unexpected) = install_live(mtm, generation, live) {
        unexpected.dismiss(mtm, None);
    }
}

/// Run a UIKit callback's body without letting a panic unwind into UIKit's
/// frames (`docs/PLUGINS_CODE_STANDARDS.md`'s no-unwind-near-FFI rule). The
/// sender a panicking body held is dropped with it, which resolves its
/// presentation as a platform error rather than leaving it pending.
fn guarded(which: &str, body: impl FnOnce()) {
    if catch_unwind(AssertUnwindSafe(body)).is_err() {
        log::error!("frust-native-widgets: the sheet's {which} callback panicked");
    }
}

/// Resolve presentation `generation` with `outcome` if it is still the live
/// entry — the path every UIKit callback that ends a sheet already gone from
/// the screen takes.
fn resolve(generation: u64, outcome: Result<SheetOutcome, PresentError>) {
    let Some(mtm) = MainThreadMarker::new() else {
        log::error!("frust-native-widgets: a sheet callback arrived off the main thread");
        return;
    };
    if let Some(live) = take_live_as::<LiveSheet>(mtm, generation) {
        live.finish(outcome);
    }
}

/// Everything one presented sheet keeps alive until its outcome.
struct LiveSheet {
    generation: u64,
    tx: SheetSender,
    controller: Retained<FrustNativeSheetController>,
    /// Retained by their custom detents too; held here so the entry owns
    /// everything the presentation built.
    _resolvers: Vec<DetentResolver>,
    /// Whether this OS builds custom detents — [`Self::select`] maps a
    /// requested detent the way [`Self::build`] mapped the spec's.
    custom_available: bool,
}

impl LiveSheet {
    fn build(mtm: MainThreadMarker, spec: &SheetSpec, tx: SheetSender, generation: u64) -> Self {
        let custom_available = custom_detents_available();
        let mut detents: Vec<Detent> = Vec::with_capacity(spec.detents.len());
        for detent in &spec.detents {
            let effective =
                effective_detent(*detent, custom_available, spec.hosted_surface.is_some());
            if !detents.contains(&effective) {
                detents.push(effective);
            }
        }

        let controller = FrustNativeSheetController::new(
            mtm,
            SheetIvars {
                generation,
                dismissible: spec.dismissible,
                action_ids: spec.content.actions.iter().map(|a| a.id.clone()).collect(),
                row_listeners: (0..spec.content.actions.len())
                    .map(|index| spec.row_listener(index))
                    .collect(),
                detents: detents
                    .iter()
                    .map(|detent| (*detent, identifier(*detent).to_string()))
                    .collect(),
                on_detent: spec.detent_listener(),
                pending_dismiss: Cell::new(false),
                rows: OnceCell::new(),
                presenter_width: Cell::new(0.0),
                told_height: Cell::new(None),
                body: spec.hosted_surface.map(|surface| SheetBody {
                    surface,
                    container: OnceCell::new(),
                    link: Cell::new(BodyLink::new()),
                    view: RefCell::new(None),
                }),
            },
        );
        let root = if controller.ivars().body.is_some() {
            body_view(mtm, spec, &controller)
        } else {
            content_view(mtm, spec, &controller)
        };
        controller.setView(Some(&root));
        controller.setModalPresentationStyle(UIModalPresentationStyle::PageSheet);
        if let Some(dark) = spec.dark {
            controller.setOverrideUserInterfaceStyle(if dark {
                UIUserInterfaceStyle::Dark
            } else {
                UIUserInterfaceStyle::Light
            });
        }

        let mut resolvers = Vec::new();
        if let Some(sheet) = controller.sheetPresentationController() {
            configure_sheet(
                mtm,
                &sheet,
                &controller,
                spec,
                &detents,
                custom_available,
                &mut resolvers,
            );
        } else {
            log::warn!(
                "frust-native-widgets: the sheet controller has no sheetPresentationController; \
                 presenting a plain page sheet without detents"
            );
        }

        Self {
            generation,
            tx,
            controller,
            _resolvers: resolvers,
            custom_available,
        }
    }

    /// Animate to `detent`, if it is one of this sheet's (after the same
    /// availability mapping the spec went through).
    fn select(&self, detent: Detent) {
        let detent = effective_detent(
            detent,
            self.custom_available,
            self.controller.ivars().body.is_some(),
        );
        let Some((_, name)) = self
            .controller
            .ivars()
            .detents
            .iter()
            .find(|(known, _)| *known == detent)
        else {
            log::warn!(
                "frust-native-widgets: select_detent({detent:?}) ignored: not one of this sheet's \
                 detents"
            );
            return;
        };
        let Some(sheet) = self.controller.sheetPresentationController() else {
            return;
        };
        let id = NSString::from_str(name);
        let target = sheet.clone();
        let change = RcBlock::new(move || {
            guarded("detent animation", || {
                target.setSelectedDetentIdentifier(Some(&id));
            });
        });
        sheet.animateChanges(&change);
    }

    /// The terminal step: stop observing, hand a frust body's view back,
    /// deliver `outcome`, and let the controller go at the end of the current
    /// run-loop turn (module doc's *One object per presentation* and *A frust
    /// body*).
    fn finish(self, outcome: Result<SheetOutcome, PresentError>) {
        let Self {
            tx,
            controller,
            _resolvers,
            ..
        } = self;
        controller.stop_observing();
        controller.release_body();
        tx.send(outcome);
        let _ = Retained::autorelease_ptr(controller);
    }

    /// Dismiss the sheet, resolving `outcome` once UIKit's dismissal
    /// completes, then run `then` (a displaced sheet's successor). Resolves
    /// at once when there is nothing to wait for: not on screen, or already
    /// on its way out (a second dismissal would be ignored and its
    /// completion never run).
    fn close(
        self: Box<Self>,
        mtm: MainThreadMarker,
        outcome: Result<SheetOutcome, PresentError>,
        then: Option<AfterDismiss>,
    ) {
        let presenter = self.controller.presentingViewController();
        let Some(presenter) = presenter.filter(|_| !self.controller.isBeingDismissed()) else {
            self.finish(outcome);
            if let Some(then) = then {
                then(mtm);
            }
            return;
        };

        let pending = Cell::new(Some((self, outcome, then)));
        let completion = RcBlock::new(move || {
            guarded("dismissal completion", || {
                let Some((live, outcome, then)) = pending.take() else {
                    return;
                };
                live.finish(outcome);
                if let (Some(then), Some(mtm)) = (then, MainThreadMarker::new()) {
                    then(mtm);
                }
            });
        });
        presenter.dismissViewControllerAnimated_completion(true, Some(&completion));
    }

    /// Take the sheet down programmatically → `Dismissed(Programmatic)`, or
    /// re-park it if the platform is already taking it down for some other
    /// reason and nothing is waiting on this one ([`displaced_action`]) —
    /// module doc's *Resolution*'s `SheetHandle::dismiss` entry.
    fn take_down(self: Box<Self>, mtm: MainThreadMarker, then: Option<AfterDismiss>) {
        if displaced_action(self.controller.isBeingDismissed(), then.is_some())
            == DisplacedAction::Repark
        {
            // UIKit is already dismissing it — for the user's swipe, still
            // in progress — whose `presentationControllerDidDismiss:`
            // resolves it next if the gesture completes; a programmatic
            // dismiss loses that race. Record it as pending so a cancelled
            // swipe (UIKit calls `viewDidAppear:` again) retries it instead
            // of silently dropping the request.
            self.controller.ivars().pending_dismiss.set(true);
            let generation = self.generation;
            park(mtm, generation, self);
            return;
        }
        self.close(
            mtm,
            Ok(SheetOutcome::Dismissed(DismissReason::Programmatic)),
            then,
        );
    }
}

impl LivePresentation for LiveSheet {
    fn dismiss(self: Box<Self>, mtm: MainThreadMarker, then: Option<AfterDismiss>) {
        self.take_down(mtm, then);
    }

    fn is_sheet(&self) -> bool {
        true
    }
}

/// Apply the spec's sheet chrome to `sheet` (module doc's *Mapping*).
fn configure_sheet(
    mtm: MainThreadMarker,
    sheet: &UISheetPresentationController,
    controller: &FrustNativeSheetController,
    spec: &SheetSpec,
    detents: &[Detent],
    custom_available: bool,
    resolvers: &mut Vec<DetentResolver>,
) {
    // SAFETY: `delegate` is a weak property; the live entry holds the
    // controller strongly until the presentation resolves, `finish`
    // autoreleases it, and UIKit holds a presented controller itself while
    // it is on screen — so UIKit never messages a freed delegate.
    unsafe {
        sheet.setDelegate(Some(ProtocolObject::from_ref(controller)));
    }
    let objects: Vec<Retained<UISheetPresentationControllerDetent>> = detents
        .iter()
        .map(|detent| detent_object(mtm, *detent, controller, resolvers))
        .collect();
    sheet.setDetents(&NSArray::from_retained_slice(&objects));
    if let Some(selected) = spec.selected {
        let selected = effective_detent(selected, custom_available, spec.hosted_surface.is_some());
        sheet.setSelectedDetentIdentifier(Some(&identifier(selected)));
    }
    if let Some(undimmed) = spec.largest_undimmed {
        let undimmed = effective_detent(undimmed, custom_available, spec.hosted_surface.is_some());
        sheet.setLargestUndimmedDetentIdentifier(Some(&identifier(undimmed)));
    }
    sheet.setPrefersGrabberVisible(spec.grabber);
    sheet.setPrefersScrollingExpandsWhenScrolledToEdge(spec.scrolling_expands);
    sheet.setPrefersEdgeAttachedInCompactHeight(true);
    sheet.setWidthFollowsPreferredContentSizeWhenEdgeAttached(true);
    if let Some(radius) = spec.corner_radius {
        sheet.setPreferredCornerRadius(radius);
    }
}

/// The sheet's ground: [`SheetSpec::background`] when set, else the system
/// background.
fn ground_color(spec: &SheetSpec) -> Retained<UIColor> {
    match spec.background {
        Some(argb) => ui_color(argb as i32),
        None => UIColor::systemBackgroundColor(),
    }
}

/// The sheet's root view: a system-background `UIView` holding the
/// top-aligned `UIStackView` of rows (module doc's *Mapping*).
fn content_view(
    mtm: MainThreadMarker,
    spec: &SheetSpec,
    target: &FrustNativeSheetController,
) -> Retained<UIView> {
    let root = UIView::new(mtm);
    root.setBackgroundColor(Some(&ground_color(spec)));
    if let Some(tint) = spec.tint {
        // SAFETY: `tintColor` is documented nullable (nil restores the
        // inherited tint); a non-nil colour is always accepted.
        unsafe { root.setTintColor(Some(&ui_color(tint as i32))) };
    }

    let stack = UIStackView::new(mtm);
    stack.setAxis(UILayoutConstraintAxis::Vertical);
    stack.setAlignment(UIStackViewAlignment::Fill);
    stack.setSpacing(ROW_SPACING);
    stack.setTranslatesAutoresizingMaskIntoConstraints(false);
    root.addSubview(&stack);

    let mut constraints: Vec<Retained<NSLayoutConstraint>> = Vec::new();
    let content = &spec.content;
    if let Some(title) = content.title.as_deref().filter(|t| !t.is_empty()) {
        let label = wrapping_label(mtm, title);
        set_label_font(&label, &UIFont::boldSystemFontOfSize(22.0));
        stack.addArrangedSubview(&label);
    }
    if let Some(message) = content.message.as_deref().filter(|m| !m.is_empty()) {
        let label = wrapping_label(mtm, message);
        set_label_font(&label, &UIFont::systemFontOfSize(17.0));
        set_label_text_color(&label, &UIColor::secondaryLabelColor());
        set_compression_resistance(&label, MESSAGE_COMPRESSION);
        stack.addArrangedSubview(&label);
    }
    if let Some(bytes) = content.image.as_deref() {
        match UIImage::imageWithData(&NSData::with_bytes(bytes)) {
            Some(image) => {
                let view = UIImageView::initWithImage(UIImageView::alloc(mtm), Some(&image));
                view.setContentMode(UIViewContentMode::ScaleAspectFit);
                view.setClipsToBounds(true);
                set_compression_resistance(&view, IMAGE_COMPRESSION);
                constraints.push(
                    view.heightAnchor()
                        .constraintLessThanOrEqualToConstant(IMAGE_MAX_HEIGHT),
                );
                stack.addArrangedSubview(&view);
            }
            None => log::warn!(
                "frust-native-widgets: the sheet's image bytes did not decode; the image row is \
                 omitted"
            ),
        }
    }
    for (index, action) in content.actions.iter().enumerate() {
        let button = action_button(mtm, &action.label, action.role);
        // Spec indices are bounded by `MAX_SHEET_ACTIONS`, so this fits.
        button.setTag(index as isize);
        let receiver: &AnyObject = target;
        // SAFETY: `receiver` is the live sheet controller implementing
        // `frustSheetAction:` (defined below, taking the sender). UIKit
        // holds a control's target weakly; the controller owns the button
        // through its view, so the target outlives every action it can
        // receive.
        unsafe {
            button.addTarget_action_forControlEvents(
                Some(receiver),
                sel!(frustSheetAction:),
                UIControlEvents::TouchUpInside,
            );
        }
        set_compression_resistance(&button, PRIORITY_REQUIRED);
        constraints.push(
            button
                .heightAnchor()
                .constraintGreaterThanOrEqualToConstant(ACTION_MIN_HEIGHT),
        );
        stack.addArrangedSubview(&button);
    }

    let guide = root.safeAreaLayoutGuide();
    constraints.extend([
        stack
            .topAnchor()
            .constraintEqualToAnchor_constant(&guide.topAnchor(), TOP_INSET),
        stack
            .leadingAnchor()
            .constraintEqualToAnchor_constant(&guide.leadingAnchor(), SIDE_INSET),
        guide
            .trailingAnchor()
            .constraintEqualToAnchor_constant(&stack.trailingAnchor(), SIDE_INSET),
        guide
            .bottomAnchor()
            .constraintGreaterThanOrEqualToAnchor_constant(&stack.bottomAnchor(), BOTTOM_INSET),
    ]);
    NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&constraints), mtm);
    let _ = target.ivars().rows.set(stack);
    root
}

/// An action row's button: a large `UIButtonConfiguration`, filled for a
/// default or destructive action (the latter in system red) and tinted for a
/// cancel, with a bold 17 pt title.
fn action_button(mtm: MainThreadMarker, title: &str, role: ActionRole) -> Retained<UIButton> {
    let configuration = match role {
        ActionRole::Default => UIButtonConfiguration::filledButtonConfiguration(mtm),
        ActionRole::Destructive => {
            let filled = UIButtonConfiguration::filledButtonConfiguration(mtm);
            filled.setBaseBackgroundColor(Some(&UIColor::systemRedColor()));
            filled
        }
        ActionRole::Cancel => UIButtonConfiguration::tintedButtonConfiguration(mtm),
    };
    configuration.setButtonSize(UIButtonConfigurationSize::Large);
    let font = UIFont::boldSystemFontOfSize(17.0);
    let font: &AnyObject = &font;
    // SAFETY: a UIKit constant `NSString`, initialized before any Rust code
    // runs.
    let key = unsafe { NSFontAttributeName };
    let attributes = NSDictionary::from_slices(&[key], &[font]);
    // SAFETY: `NSFontAttributeName`'s value is a `UIFont`, which is what the
    // dictionary holds.
    let title = unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str(title),
            Some(&attributes),
        )
    };
    configuration.setAttributedTitle(Some(&title));
    UIButton::buttonWithConfiguration_primaryAction(&configuration, None)
}

/// Set how hard `view` resists being squeezed vertically (module doc's
/// *Mapping*). At [`PRIORITY_REQUIRED`] the view never gives way.
fn set_compression_resistance(view: &UIView, priority: f32) {
    view.setContentCompressionResistancePriority_forAxis(
        priority,
        UILayoutConstraintAxis::Vertical,
    );
}

/// A frust-body sheet's root view: the system background, the native title
/// (when set) and below it the clipping container the body's view is placed
/// in, filling the safe area's remaining width and height at every detent
/// (module doc's *A frust body*). The container is kept in the controller's
/// [`SheetBody`].
fn body_view(
    mtm: MainThreadMarker,
    spec: &SheetSpec,
    controller: &FrustNativeSheetController,
) -> Retained<UIView> {
    let root = UIView::new(mtm);
    root.setBackgroundColor(Some(&ground_color(spec)));
    if let Some(tint) = spec.tint {
        // SAFETY: as in `content_view`: a non-nil colour for a nullable
        // `tintColor`.
        unsafe { root.setTintColor(Some(&ui_color(tint as i32))) };
    }

    let container = UIView::new(mtm);
    container.setClipsToBounds(true);
    container.setTranslatesAutoresizingMaskIntoConstraints(false);
    root.addSubview(&container);

    let guide = root.safeAreaLayoutGuide();
    let mut constraints: Vec<Retained<NSLayoutConstraint>> = Vec::new();
    let title = spec.content.title.as_deref().filter(|t| !t.is_empty());
    if let Some(title) = title {
        let label = wrapping_label(mtm, title);
        set_label_font(&label, &UIFont::boldSystemFontOfSize(22.0));
        label.setTranslatesAutoresizingMaskIntoConstraints(false);
        root.addSubview(&label);
        constraints.extend([
            label
                .topAnchor()
                .constraintEqualToAnchor_constant(&guide.topAnchor(), TOP_INSET),
            label
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&guide.leadingAnchor(), SIDE_INSET),
            guide
                .trailingAnchor()
                .constraintEqualToAnchor_constant(&label.trailingAnchor(), SIDE_INSET),
            container
                .topAnchor()
                .constraintEqualToAnchor_constant(&label.bottomAnchor(), ROW_SPACING),
        ]);
    } else {
        constraints.push(
            container
                .topAnchor()
                .constraintEqualToAnchor_constant(&guide.topAnchor(), TOP_INSET),
        );
    }
    let bottom = container
        .bottomAnchor()
        .constraintEqualToAnchor(&guide.bottomAnchor());
    bottom.setPriority(BODY_BOTTOM_PRIORITY);
    constraints.extend([
        container
            .leadingAnchor()
            .constraintEqualToAnchor(&guide.leadingAnchor()),
        container
            .trailingAnchor()
            .constraintEqualToAnchor(&guide.trailingAnchor()),
        bottom,
        container
            .heightAnchor()
            .constraintGreaterThanOrEqualToConstant(0.0),
    ]);
    NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&constraints), mtm);
    if let Some(body) = controller.ivars().body.as_ref() {
        let _ = body.container.set(container);
    }
    root
}

/// Whether `view`'s bounds have an area: a body view is shown only then.
fn has_area(view: &UIView) -> bool {
    let size = view.bounds().size;
    size.width > 0.0 && size.height > 0.0
}

fn wrapping_label(mtm: MainThreadMarker, text: &str) -> Retained<UILabel> {
    let label = UILabel::new(mtm);
    label.setText(Some(&NSString::from_str(text)));
    label.setNumberOfLines(0);
    label
}

/// The controller's per-presentation state (module doc's *One object per
/// presentation*).
struct SheetIvars {
    generation: u64,
    dismissible: bool,
    /// The spec's action ids, indexed by each button's tag.
    action_ids: Vec<String>,
    /// Each action row's [`SheetSpec::on_row_tap`] listener, indexed by tag:
    /// `Some` makes the row an event that leaves the sheet up.
    row_listeners: Vec<Option<RowListener>>,
    /// Every detent the sheet was given (after availability mapping) with
    /// the identifier UIKit reports it by.
    detents: Vec<(Detent, String)>,
    on_detent: Option<Arc<dyn Fn(Detent) + Send + Sync>>,
    /// Set when a programmatic dismiss ([`LiveSheet::take_down`]) loses its
    /// race against an interactive swipe already in progress; retried once
    /// from `viewDidAppear:`, which UIKit calls again if the swipe is
    /// cancelled (module doc's *Resolution*'s `SheetHandle::dismiss` entry).
    pending_dismiss: Cell<bool>,
    /// A plain sheet's row stack, set once by [`content_view`]; what a
    /// content-sized detent measures.
    rows: OnceCell<Retained<UIStackView>>,
    /// The presenting view's width, measured at until the sheet's view has
    /// one.
    presenter_width: Cell<CGFloat>,
    /// The content-sized detent's height last handed to UIKit: what its
    /// resolver returned, or what `remeasure_content` wrote before invalidating
    /// the detents.
    told_height: Cell<Option<CGFloat>>,
    /// The frust body, for a spec carrying a hosted surface.
    body: Option<SheetBody>,
}

/// A frust body's link to the shell's hosted surface view (module doc's *A
/// frust body*). Main thread only, like the controller holding it.
struct SheetBody {
    /// The hosted-surface id the shell knows the view by.
    surface: u64,
    /// The view the body is placed in, below the title; set once by
    /// [`body_view`].
    container: OnceCell<Retained<UIView>>,
    /// Where the attach/release order stands.
    link: Cell<BodyLink>,
    /// The body's view while attached.
    view: RefCell<Option<Retained<UIView>>>,
}

define_class!(
    // SAFETY:
    // - `UIViewController` may be subclassed (it is designed for it); this
    //   subclass overrides `viewDidDisappear:`, `viewDidAppear:` and
    //   `viewDidLayoutSubviews`, each calling super first.
    // - The ivars are plain Rust values; the macro's generated `dealloc`
    //   drops them, and none of them touches the object being deallocated.
    #[unsafe(super(UIViewController, UIResponder, NSObject))]
    // UIKit controllers are main-thread-only, and the arm builds it there
    // (`Self::alloc(mtm)`).
    #[thread_kind = MainThreadOnly]
    #[ivars = SheetIvars]
    struct FrustNativeSheetController;

    unsafe impl NSObjectProtocol for FrustNativeSheetController {}

    unsafe impl UIAdaptivePresentationControllerDelegate for FrustNativeSheetController {
        /// A swipe-down (or a tap outside a form sheet): allowed only for a
        /// dismissible spec.
        #[unsafe(method(presentationControllerShouldDismiss:))]
        fn presentation_controller_should_dismiss(
            &self,
            _controller: &UIPresentationController,
        ) -> bool {
            self.ivars().dismissible
        }

        /// The sheet went away through the user → `Dismissed(User)`.
        #[unsafe(method(presentationControllerDidDismiss:))]
        fn presentation_controller_did_dismiss(&self, _controller: &UIPresentationController) {
            let generation = self.ivars().generation;
            guarded("swipe-down", || {
                resolve(generation, Ok(SheetOutcome::Dismissed(DismissReason::User)));
            });
        }
    }

    unsafe impl UISheetPresentationControllerDelegate for FrustNativeSheetController {
        /// The user moved the sheet to another detent → the listener; the
        /// sheet stays live.
        #[unsafe(method(sheetPresentationControllerDidChangeSelectedDetentIdentifier:))]
        fn sheet_did_change_detent(&self, sheet: &UISheetPresentationController) {
            guarded("detent change", || {
                let Some(selected) = sheet.selectedDetentIdentifier() else {
                    return;
                };
                let selected = selected.to_string();
                let ivars = self.ivars();
                let detent = ivars
                    .detents
                    .iter()
                    .find(|(_, name)| *name == selected)
                    .map(|(detent, _)| *detent);
                if let (Some(detent), Some(listener)) = (detent, ivars.on_detent.as_ref()) {
                    listener(detent);
                }
            });
        }
    }

    impl FrustNativeSheetController {
        /// An action row's `TouchUpInside` → dismiss, then `Action(id)`; an
        /// event row's → its listener, the sheet left up.
        #[unsafe(method(frustSheetAction:))]
        fn sheet_action(&self, sender: &UIButton) {
            let generation = self.ivars().generation;
            let index = usize::try_from(sender.tag()).ok();
            if let Some(listener) = index
                .and_then(|index| self.ivars().row_listeners.get(index))
                .and_then(Option::clone)
            {
                guarded("row tap", || listener());
                return;
            }
            let id = index
                .and_then(|index| self.ivars().action_ids.get(index))
                .cloned();
            guarded("action", || {
                let Some(id) = id else {
                    log::error!("frust-native-widgets: a sheet action fired with an unknown tag");
                    return;
                };
                let Some(mtm) = MainThreadMarker::new() else {
                    return;
                };
                if let Some(live) = take_live_as::<LiveSheet>(mtm, generation) {
                    live.close(mtm, Ok(SheetOutcome::Action(id)), None);
                }
            });
        }

        /// The sheet left the screen. Checked one main-queue turn later: a
        /// swipe-down's own callback (same transition) resolves first; what
        /// is still live then with no presenter lost its host.
        #[unsafe(method(viewDidDisappear:))]
        fn view_did_disappear(&self, animated: bool) {
            // SAFETY: forwarding the same selector with its one `BOOL`
            // argument to `UIViewController`'s implementation, which UIKit
            // requires an override to call.
            let _: () = unsafe { msg_send![super(self), viewDidDisappear: animated] };
            let generation = self.ivars().generation;
            guarded("disappearance", || {
                on_main(move |mtm| {
                    let Some(live) = take_live_as::<LiveSheet>(mtm, generation) else {
                        return;
                    };
                    if live.controller.presentingViewController().is_some() {
                        // Covered by another presentation, not gone.
                        park(mtm, generation, live);
                    } else {
                        live.finish(Ok(SheetOutcome::HostLost));
                    }
                });
            });
        }

        /// `UISceneDidDisconnectNotification` for the presenting scene →
        /// `HostLost`.
        #[unsafe(method(sceneDidDisconnect:))]
        fn scene_did_disconnect(&self, _notification: &NSNotification) {
            let generation = self.ivars().generation;
            guarded("scene disconnect", || {
                resolve(generation, Ok(SheetOutcome::HostLost));
            });
        }

        /// Show a frust body's view once its container has an area (module
        /// doc's *A frust body*). A no-op for a plain sheet.
        #[unsafe(method(viewDidLayoutSubviews))]
        fn view_did_layout_subviews(&self) {
            // SAFETY: forwarding the same argument-less selector to
            // `UIViewController`'s implementation, as an override should.
            let _: () = unsafe { msg_send![super(self), viewDidLayoutSubviews] };
            guarded("layout", || {
                self.reveal_body();
                self.remeasure_content();
            });
        }

        /// The sheet is back on screen — including a cancelled interactive
        /// swipe bringing it back. Retries a programmatic dismiss that lost
        /// its race against that swipe ([`LiveSheet::take_down`]); a no-op
        /// otherwise, including the sheet's own first appearance.
        #[unsafe(method(viewDidAppear:))]
        fn view_did_appear(&self, animated: bool) {
            // SAFETY: forwarding the same selector with its one `BOOL`
            // argument to `UIViewController`'s implementation, which UIKit
            // requires an override to call.
            let _: () = unsafe { msg_send![super(self), viewDidAppear: animated] };
            if !self.ivars().pending_dismiss.replace(false) {
                return;
            }
            let generation = self.ivars().generation;
            guarded("pending dismiss retry", || {
                let Some(mtm) = MainThreadMarker::new() else {
                    return;
                };
                if let Some(live) = take_live_as::<LiveSheet>(mtm, generation) {
                    live.take_down(mtm, None);
                }
            });
        }
    }
);

impl FrustNativeSheetController {
    fn new(mtm: MainThreadMarker, ivars: SheetIvars) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ivars);
        // SAFETY: `UIViewController`'s `init` (which forwards to its
        // designated `initWithNibName:nil bundle:nil` — no nib; the view is
        // assigned right after), called on a freshly allocated instance
        // whose ivars are already set (the alert delegate's idiom).
        unsafe { msg_send![super(this), init] }
    }

    /// The content-sized detent's value: the row stack's fitting height at
    /// the sheet's width plus the top and bottom insets. `None` before there
    /// is a width to measure at.
    fn content_height(&self) -> Option<CGFloat> {
        let rows = self.ivars().rows.get()?;
        let view = self.view()?;
        let safe = view.safeAreaInsets();
        let mut width = view.bounds().size.width;
        if width <= 0.0 {
            width = self.ivars().presenter_width.get();
        }
        width -= safe.left + safe.right + 2.0 * SIDE_INSET;
        if width <= 0.0 {
            return None;
        }
        let fitting = rows
            .systemLayoutSizeFittingSize_withHorizontalFittingPriority_verticalFittingPriority(
                CGSize { width, height: 0.0 },
                PRIORITY_REQUIRED,
                PRIORITY_FITTING,
            );
        Some((TOP_INSET + fitting.height + BOTTOM_INSET).ceil())
    }

    /// [`Self::content_height`], remembered as what UIKit was last told.
    fn resolve_content_height(&self) -> Option<CGFloat> {
        let height = self.content_height();
        self.ivars().told_height.set(height);
        height
    }

    /// Have UIKit ask the content-sized detent again when a layout pass finds
    /// a different height. A no-op for a sheet without one (so also below
    /// iOS 16, where `invalidateDetents` does not exist).
    fn remeasure_content(&self) {
        let ivars = self.ivars();
        if !ivars
            .detents
            .iter()
            .any(|(detent, _)| *detent == Detent::Content)
        {
            return;
        }
        let Some(height) = self.content_height() else {
            return;
        };
        if ivars
            .told_height
            .get()
            .is_some_and(|told| (told - height).abs() <= HEIGHT_TOLERANCE)
        {
            return;
        }
        // Recorded before invalidating, so a pass that re-enters settles.
        ivars.told_height.set(Some(height));
        if let Some(sheet) = self.sheetPresentationController() {
            sheet.invalidateDetents();
        }
    }

    /// Observe the presenting scene's disconnection (→ `HostLost`).
    fn observe_disconnect(&self, scene: &AnyObject) {
        let center = NSNotificationCenter::defaultCenter();
        // SAFETY: `UISceneDidDisconnectNotification` is a UIKit constant
        // `NSString`, initialized before any Rust code runs.
        let name = unsafe { UISceneDidDisconnectNotification };
        // SAFETY: `self` is a live object implementing `sceneDidDisconnect:`
        // (defined above, taking the one `NSNotification` argument the
        // selector-based API passes), `name` is a notification name and
        // `scene` the object posting it. `stop_observing` removes this
        // observer before the live entry lets the controller go.
        unsafe {
            center.addObserver_selector_name_object(
                self,
                sel!(sceneDidDisconnect:),
                Some(name),
                Some(scene),
            );
        }
    }

    /// Undo [`Self::observe_disconnect`] — a no-op when it never ran.
    fn stop_observing(&self) {
        // SAFETY: removing an observer, registered or not, has no
        // precondition beyond `self` being a live object.
        unsafe { NSNotificationCenter::defaultCenter().removeObserver(self) };
    }

    /// The sheet was presented at `now`: a frust body's wait starts. `false`
    /// for a plain sheet.
    fn body_presented(&self, now: Instant) -> bool {
        let Some(body) = self.ivars().body.as_ref() else {
            return false;
        };
        let mut link = body.link.get();
        link.presented(now);
        body.link.set(link);
        true
    }

    /// One [`BodyLink::tick`] over the shell's `acquireHostedSurface:`.
    fn body_tick(&self, mtm: MainThreadMarker, now: Instant) -> BodyTick<Retained<UIView>> {
        let Some(body) = self.ivars().body.as_ref() else {
            return BodyTick::Stop;
        };
        let mut link = body.link.get();
        let tick = link.tick(now, || acquire_hosted_surface(mtm, body.surface));
        body.link.set(link);
        tick
    }

    /// Place the body's `view` in its container at the container's bounds,
    /// following them by autoresizing, hidden until they have an area.
    fn attach_body(&self, view: &UIView) {
        let Some(body) = self.ivars().body.as_ref() else {
            return;
        };
        let Some(container) = body.container.get() else {
            return;
        };
        view.setHidden(!has_area(container));
        view.setTranslatesAutoresizingMaskIntoConstraints(true);
        view.setAutoresizingMask(
            UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
        );
        view.setFrame(container.bounds());
        container.addSubview(view);
        body.view.replace(Some(view.retain()));
    }

    /// Show a hidden body view whose container now has an area, at the
    /// container's bounds.
    fn reveal_body(&self) {
        let Some(body) = self.ivars().body.as_ref() else {
            return;
        };
        let (Some(view), Some(container)) = (body.view.borrow().clone(), body.container.get())
        else {
            return;
        };
        if view.isHidden() && has_area(container) {
            view.setFrame(container.bounds());
            view.setHidden(false);
        }
    }

    /// The sheet ended: hand an attached body view back to the shell, once,
    /// before the outcome is sent. A no-op for a plain sheet and for a body
    /// never attached; a retry still queued then attaches nothing.
    fn release_body(&self) {
        let Some(body) = self.ivars().body.as_ref() else {
            return;
        };
        let mut link = body.link.get();
        let attached = link.release();
        body.link.set(link);
        let view = body.view.take();
        if attached {
            release_hosted_surface(self.mtm(), body.surface);
        }
        // Handed back as it was acquired: a later acquire finds it shown.
        if let Some(view) = view {
            view.setHidden(false);
        }
    }
}
