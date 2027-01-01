//! The Android sheet arm: a Material
//! `com.google.android.material.bottomsheet.BottomSheetDialog` built, shown
//! and resolved by `FrustNativePresenter.kt`, over `super::android_host`'s
//! shared JNI plumbing (`with_presenter`, the generation-keyed live entry,
//! the one `nativeOnOutcome` callback) — the alert arm's shape
//! (`super::android_alert`), presented over the same resumed `Activity`.
//!
//! # The contract
//!
//! Four Rust → Kotlin members beside `android_host`'s table — plain
//! `@JvmStatic fun`s, so the frozen export set is unchanged; the first three
//! hop to the main thread themselves (inline when already there):
//!
//! | Kotlin | Contract |
//! |---|---|
//! | `showSheet(generation, specJson, image: ByteArray?)` | Builds and shows the sheet; `specJson` is [`wire::sheet_json`], the image bytes travel beside it (`null` for none) |
//! | `dismissSheet(generation)` | Takes the live sheet down, if it is still `generation`'s |
//! | `selectSheetDetent(generation, index)` | Moves the live sheet to the detent at spec `index` |
//! | `hostsSurfaces(): Boolean` — `()Z` | Whether the resumed Activity's frust shell serves hosted surfaces; asked before a sheet with a frust body is parked, on the calling (UI) thread |
//!
//! # Mapping
//!
//! | [`SheetSpec`] | Material |
//! |---|---|
//! | `content` | a vertical `LinearLayout` in a `NestedScrollView`: title (`textAppearanceTitleLarge`), message, an `ImageView` decoded with `BitmapFactory` (undecodable bytes omit the row, logged), up to three full-width `MaterialButton` rows — `Default` filled (wearing `tint`), `Destructive` filled in `colorError`, `Cancel` outlined |
//! | `detents` | [`wire::sheet_state`]: `Medium` → `STATE_HALF_EXPANDED` at `halfExpandedRatio = 0.5`, `Large` → `STATE_EXPANDED`, `Content` → the same as `Medium` (no content-sized half state), `Custom(f)` → half expanded at `f` clamped into Material's `(0, 1)` rule (`f = 1` is `Large`); `isFitToContents = false`, `skipCollapsed = true`, the sheet laid out full height so a half state shows the head of the content |
//! | `selected` | the state applied before `show` ([`wire::initial_detent`]) |
//! | `grabber` | a `BottomSheetDragHandleView` above the content |
//! | `dismissible` | `setCancelable` (which also gates `isHideable`); `isDraggable` unless the sheet is neither dismissible nor has a second detent |
//! | `corner_radius` / `dark` | the sheet background's corner size (dp) / the dialog context's night bit |
//! | `background` | the sheet background's fill colour, in place of the theme's surface |
//! | `scrolling_expands` / `largest_undimmed` | ignored: the scroll view always hands nested scrolls to the behavior, and the dialog dims at every height |
//!
//! `BottomSheetBehavior` holds one half-expanded ratio at a time, so of
//! several half detents the user drags between the selected (else smallest)
//! one and the full height; [`SheetHandle`](super::SheetHandle)'s
//! `select_detent` reaches the others. A drag that settles where no detent
//! rests (half expanded with no half detent, expanded with no full one,
//! collapsed) returns to the detent it left.
//!
//! # A frust body
//!
//! A spec from `show_native_sheet_view` carries `hostedSurface` (the body's
//! `HostedSurfaceId` value, `super::view_sheet`) and takes a title
//! at most. Before anything is parked, [`admit`] asks `hostsSurfaces`: a shell
//! without hosted surfaces refuses the request with
//! [`wire::no_surface_error`]`(`[`wire::SURFACE_NO_SHELL`]`)` and nothing is
//! shown. A plain sheet never asks.
//!
//! The presenter then builds the same `BottomSheetDialog` with the grabber and
//! the title and, below them, a body frame filling the rest of the sheet's
//! visible area at every settled detent; the shell's hosted surface view
//! (`dev.frust.FrustViewHost.acquireHostedSurface`, referenced at compile time
//! through the `:frust-embedding` module this plugin's Gradle module already
//! depends on) is placed in that frame, stacked above the sheet's window
//! (`setZOrderOnTop`) so the sheet's own background shows wherever the body
//! paints nothing. The view sizes the body from its own surface and forwards
//! its touches itself, and is `BottomSheetBehavior`'s nested-scrolling
//! child: the body scrolls, and a drag it cannot take (a scroll at its edge,
//! or nothing to scroll) moves the sheet, as do the grabber and title.
//!
//! The shell creates that view only once the frame carrying the body's
//! `hostedSurface` command is polled, which can be after `showSheet` ran, so
//! the presenter retries `acquireHostedSurface` once per display frame for at
//! most [`wire::HOSTED_SURFACE_WAIT_MS`]. If the view never appears, the
//! sheet closes and reports `OUTCOME_NO_SURFACE` with
//! [`wire::SURFACE_TIMED_OUT`], a [`PresentError::Platform`] naming the bound.
//!
//! On every terminal path (dismissal, cancel, host loss, programmatic
//! dismissal, a failure, an abandoned sheet taken down) the view is handed
//! back with `releaseHostedSurface` **before** the outcome is reported, so the
//! body's unmount (and the shell's later dispose of the id) always finds it
//! detached. A dispose that lands first leaves the release a no-op, and a
//! retry still pending when the sheet ends stops without attaching anything.
//!
//! # Resolution
//!
//! Every terminal path reports through `nativeOnOutcome`, exactly once
//! under the presenter's own live-sheet guard (beside the alert's) and
//! `android_host`'s generation-keyed entry:
//!
//! - **An action row** → the dialog dismisses, and its dismiss listener
//!   reports `OUTCOME_ACTION` — [`SheetOutcome::Action`] resolves after the
//!   sheet has finished dismissing, as on iOS.
//! - **A swipe-down, back key or outside tap** (only when `dismissible`) →
//!   the cancel listener → `OUTCOME_CANCELLED` →
//!   [`SheetOutcome::Dismissed`]`(`[`DismissReason::User`](super::DismissReason::User)`)`.
//! - **[`SheetHandle::dismiss`](super::SheetHandle::dismiss)** →
//!   `dismissSheet` → `OUTCOME_DISMISSED` → `Dismissed(Programmatic)`.
//! - **The hosting Activity destroyed** → `OUTCOME_HOST_LOST` →
//!   [`SheetOutcome::HostLost`].
//! - **No resumed Activity** → [`PresentError::NoHost`], synchronously here
//!   or from `showSheet`; an exception building the sheet → `OUTCOME_FAILED`
//!   (a non-Material3 theme, with or without a frust body).
//! - **A frust body without a surface** → `OUTCOME_NO_SURFACE` →
//!   [`wire::no_surface_error`] (see *A frust body*).
//!
//! Detent changes are not outcomes: `BottomSheetCallback.onStateChanged`
//! reports `OUTCOME_DETENT` with the detent's spec index when the user
//! settles the sheet at a different detent, streamed to
//! [`SheetSpec::on_detent`] with the presentation left live. The detent
//! applied at show and a [`select_detent`](SheetHost::select_detent) move are
//! not echoed back. Neither is a tap on an event row
//! ([`SheetSpec::on_row_tap`], `action{i}Event` in the payload): the button
//! reports `OUTCOME_ROW` with its spec index, streamed to that row's
//! listener, and the sheet stays up — an alert the listener presents is
//! shown above it (`android_alert`'s *Over a sheet*).
//!
//! Every terminal path above takes an alert still shown over the sheet down
//! first, reported `OUTCOME_CANCELLED` before the sheet's own outcome (the
//! presenter's `cancelAlertOver`; the [`SheetSender`] this arm resolves
//! through asks the same of the alert arm, as a backstop).
//!
//! # A displaced presentation
//!
//! As in the alert arm: an abandoned presentation's resolver is resolved
//! (and discarded) as [`install_live`] displaces it — a sheet is accepted
//! only with neither slot live, so a parked alert is abandoned too and goes
//! the same way — and `showSheet` takes their dialogs down first.
//!
//! # `unsafe`
//!
//! None — the raw FFI boundary is `android_host`'s exported
//! `nativeOnOutcome`.

// Built on the host only for its tests (`super`'s `mod` line): the JNI half
// below is Android-only.
#[cfg(not(any(target_os = "android", test)))]
compile_error!("the Android sheet arm targets Android only");

#[cfg(target_os = "android")]
use std::sync::{Arc, Mutex};

#[cfg(target_os = "android")]
use jni::objects::{JClass, JObject, JValue};
#[cfg(target_os = "android")]
use jni::refs::Global;
#[cfg(target_os = "android")]
use jni::sys::jlong;
#[cfg(target_os = "android")]
use jni::{Env, jni_sig, jni_str};

#[cfg(target_os = "android")]
use super::android_host::{
    LiveKind, Stream, has_resumed_activity, install_live, jni_call, sheet_resolver, take_live,
    take_stale, with_presenter,
};
#[cfg(target_os = "android")]
use super::{Detent, SheetHost, SheetSender};
use super::{PresentError, SheetSpec, wire};

/// The host probes [`admit`] asks before a sheet is parked — the JNI calls on
/// Android ([`JniProbe`]), a fake in the host tests.
trait Probe {
    /// `FrustNativePresenter.hasResumedActivity()`.
    fn has_resumed_activity(&mut self) -> Result<bool, PresentError>;
    /// `FrustNativePresenter.hostsSurfaces()`.
    fn hosts_surfaces(&mut self) -> Result<bool, PresentError>;
}

/// Whether `spec` may be shown now: a resumed Activity to present over
/// ([`PresentError::NoHost`] without one) and, for a sheet whose body is a
/// frust view, a shell serving hosted surfaces (module doc's *A frust body*).
/// A plain sheet never asks the second probe.
fn admit(spec: &SheetSpec, probe: &mut impl Probe) -> Result<(), PresentError> {
    if !probe.has_resumed_activity()? {
        return Err(PresentError::NoHost);
    }
    if spec.hosted_surface.is_some() && !probe.hosts_surfaces()? {
        log::warn!(
            "frust-native-widgets: a sheet with a frust body was refused: the app's frust \
             Android shell serves no hosted surfaces"
        );
        return Err(wire::no_surface_error(wire::SURFACE_NO_SHELL));
    }
    Ok(())
}

/// [`Probe`] over the presenter's JNI members.
#[cfg(target_os = "android")]
struct JniProbe<'a, 'local> {
    env: &'a mut Env<'local>,
    class: &'a Global<JClass<'static>>,
}

#[cfg(target_os = "android")]
impl Probe for JniProbe<'_, '_> {
    fn has_resumed_activity(&mut self) -> Result<bool, PresentError> {
        has_resumed_activity(self.env, self.class)
    }

    fn hosts_surfaces(&mut self) -> Result<bool, PresentError> {
        let class = self.class;
        jni_call(self.env, "FrustNativePresenter.hostsSurfaces", |env| {
            env.call_static_method(class, jni_str!("hostsSurfaces"), jni_sig!("()Z"), &[])?
                .z()
        })
    }
}

#[cfg(target_os = "android")]
/// The live sheet's generation and detents — what
/// [`select_detent`](SheetHost::select_detent) turns a [`Detent`] into a
/// spec index with. Superseded by the next sheet and cleared when `showSheet`
/// fails; a stale entry is harmless, the generation filters it. (It stays
/// outside the live entry, which lives in the unscoped `android_host`.)
static DETENTS: Mutex<Option<(u64, Vec<Detent>)>> = Mutex::new(None);

/// The spec index of `detent` in presentation `generation`'s detents.
#[cfg(target_os = "android")]
fn detent_index(generation: u64, detent: Detent) -> Option<usize> {
    let detents = DETENTS.lock().unwrap_or_else(|p| p.into_inner());
    match detents.as_ref() {
        Some((live, detents)) if *live == generation => detents.iter().position(|d| *d == detent),
        _ => None,
    }
}

/// Forget `generation`'s detents (a newer sheet's entry is left alone).
#[cfg(target_os = "android")]
fn clear_detents(generation: u64) {
    let mut detents = DETENTS.lock().unwrap_or_else(|p| p.into_inner());
    if detents
        .as_ref()
        .is_some_and(|(live, _)| *live == generation)
    {
        *detents = None;
    }
}

/// The Android host: `super::SheetHost` over `BottomSheetDialog`.
#[cfg(target_os = "android")]
pub(crate) struct Host;

#[cfg(target_os = "android")]
impl SheetHost for Host {
    fn show_sheet(spec: SheetSpec, tx: SheetSender, generation: u64) -> Result<(), PresentError> {
        with_presenter(|env, class| admit(&spec, &mut JniProbe { env, class }))?;
        let action_ids = spec.content.actions.iter().map(|a| a.id.clone()).collect();
        *DETENTS.lock().unwrap_or_else(|p| p.into_inner()) =
            Some((generation, spec.detents.clone()));
        let stream = sheet_stream(&spec);
        let resolve = sheet_resolver(tx, action_ids);
        let displaced = install_live(LiveKind::Sheet, generation, resolve, stream);
        // Discarded on arrival: their receivers are already gone.
        for stale in take_stale(LiveKind::Alert, None)
            .into_iter()
            .chain(displaced)
        {
            stale(wire::OUTCOME_DISMISSED, -1);
        }
        let json = wire::sheet_json(&spec);
        let image = spec.content.image.as_deref();
        let result =
            with_presenter(|env, class| call_show_sheet(env, class, generation, &json, image));
        if result.is_err() {
            // `showSheet` never ran: nothing will resolve the parked entry.
            drop(take_live(generation));
            clear_detents(generation);
        }
        result
    }

    fn dismiss(generation: u64) {
        let result = with_presenter(|env, class| {
            jni_call(env, "FrustNativePresenter.dismissSheet", |env| {
                env.call_static_method(
                    class,
                    jni_str!("dismissSheet"),
                    jni_sig!("(J)V"),
                    &[JValue::Long(generation as jlong)],
                )?
                .v()
            })
        });
        if let Err(err) = result {
            log::warn!(
                "frust-native-widgets: FrustNativePresenter.dismissSheet({generation}) failed: {err}"
            );
        }
    }

    fn select_detent(generation: u64, detent: Detent) {
        let Some(index) = detent_index(generation, detent).and_then(|i| i32::try_from(i).ok())
        else {
            log::warn!(
                "frust-native-widgets: select_detent({detent:?}) ignored: not one of the sheet's \
                 detents"
            );
            return;
        };
        let result = with_presenter(|env, class| {
            jni_call(env, "FrustNativePresenter.selectSheetDetent", |env| {
                env.call_static_method(
                    class,
                    jni_str!("selectSheetDetent"),
                    jni_sig!("(JI)V"),
                    &[JValue::Long(generation as jlong), JValue::Int(index)],
                )?
                .v()
            })
        });
        if let Err(err) = result {
            log::warn!(
                "frust-native-widgets: FrustNativePresenter.selectSheetDetent({generation}) \
                 failed: {err}"
            );
        }
    }
}

/// The [`Stream`] a sheet's non-terminal reports go to: `OUTCOME_DETENT` to
/// its [`SheetSpec::on_detent`] listener, `OUTCOME_ROW` to the tapped row's
/// [`SheetSpec::on_row_tap`] listener. `None` when the spec has neither.
#[cfg(target_os = "android")]
fn sheet_stream(spec: &SheetSpec) -> Option<Stream> {
    let on_detent = spec.detent_listener();
    let rows: Vec<_> = (0..spec.content.actions.len())
        .map(|index| spec.row_listener(index))
        .collect();
    if on_detent.is_none() && rows.iter().all(Option::is_none) {
        return None;
    }
    let detents = spec.detents.clone();
    Some(Arc::new(move |code: i32, index: i32| {
        if code == wire::OUTCOME_ROW {
            let listener = usize::try_from(index)
                .ok()
                .and_then(|index| rows.get(index))
                .and_then(Option::as_ref);
            match listener {
                Some(listener) => listener(),
                None => log::warn!(
                    "frust-native-widgets: sheet row report {index} names no event row — dropped"
                ),
            }
            return;
        }
        match (wire::detent_at(index, &detents), on_detent.as_ref()) {
            (Some(detent), Some(listener)) => listener(detent),
            (Some(_), None) => {}
            (None, _) => log::warn!(
                "frust-native-widgets: sheet detent report {index} is out of range — dropped"
            ),
        }
    }))
}

/// `FrustNativePresenter.showSheet(generation, specJson, image)` — see the
/// module doc's contract table. `generation` crosses as the same 64 bits
/// (`android_alert`'s `showAlert` call explains the cast).
#[cfg(target_os = "android")]
fn call_show_sheet(
    env: &mut Env<'_>,
    class: &Global<JClass<'static>>,
    generation: u64,
    json: &str,
    image: Option<&[u8]>,
) -> Result<(), PresentError> {
    jni_call(env, "FrustNativePresenter.showSheet", |env| {
        let json = env.new_string(json)?;
        let image: JObject = match image {
            Some(bytes) => env.byte_array_from_slice(bytes)?.into(),
            None => JObject::null(),
        };
        env.call_static_method(
            class,
            jni_str!("showSheet"),
            jni_sig!("(JLjava/lang/String;[B)V"),
            &[
                JValue::Long(generation as jlong),
                JValue::Object(&json),
                JValue::Object(&image),
            ],
        )?
        .v()
    })
}

/// The arm's target-neutral rules, run on the host: the request a sheet with
/// a frust body is admitted with, and the outcomes it resolves to.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::present::{DismissReason, SheetContent, SheetOutcome};

    /// A scripted [`Probe`] that counts what [`admit`] asked.
    struct FakeProbe {
        resumed: Result<bool, PresentError>,
        surfaces: Result<bool, PresentError>,
        asked_resumed: usize,
        asked_surfaces: usize,
    }

    impl FakeProbe {
        fn new(resumed: bool, surfaces: bool) -> Self {
            Self {
                resumed: Ok(resumed),
                surfaces: Ok(surfaces),
                asked_resumed: 0,
                asked_surfaces: 0,
            }
        }
    }

    impl Probe for FakeProbe {
        fn has_resumed_activity(&mut self) -> Result<bool, PresentError> {
            self.asked_resumed += 1;
            self.resumed.clone()
        }

        fn hosts_surfaces(&mut self) -> Result<bool, PresentError> {
            self.asked_surfaces += 1;
            self.surfaces.clone()
        }
    }

    fn plain() -> SheetSpec {
        SheetSpec::new(SheetContent::new().with_title("Frust content, native sheet"))
    }

    /// [`plain`] with a frust body, as `show_native_sheet_view` marks it.
    fn with_body() -> SheetSpec {
        let mut spec = plain();
        spec.hosted_surface = Some(7);
        spec
    }

    #[test]
    fn a_plain_sheet_never_asks_for_hosted_surfaces() {
        let mut probe = FakeProbe::new(true, false);
        assert_eq!(admit(&plain(), &mut probe), Ok(()));
        assert_eq!(probe.asked_resumed, 1);
        assert_eq!(
            probe.asked_surfaces, 0,
            "no behaviour change for a plain sheet"
        );
    }

    #[test]
    fn a_frust_body_is_admitted_when_the_shell_hosts_surfaces() {
        let mut probe = FakeProbe::new(true, true);
        assert_eq!(admit(&with_body(), &mut probe), Ok(()));
        assert_eq!((probe.asked_resumed, probe.asked_surfaces), (1, 1));
    }

    #[test]
    fn a_frust_body_without_shell_support_is_refused_before_anything_is_parked() {
        let mut probe = FakeProbe::new(true, false);
        let refused = admit(&with_body(), &mut probe);
        assert_eq!(refused, Err(wire::no_surface_error(wire::SURFACE_NO_SHELL)));
        let Err(PresentError::Platform(message)) = refused else {
            panic!("a platform error, got {refused:?}");
        };
        assert!(
            message.contains("serves no hosted surfaces"),
            "names the missing support: {message}"
        );
    }

    #[test]
    fn no_resumed_activity_is_no_host_before_the_surface_probe() {
        let mut probe = FakeProbe::new(false, true);
        assert_eq!(admit(&with_body(), &mut probe), Err(PresentError::NoHost));
        assert_eq!(probe.asked_surfaces, 0);
    }

    #[test]
    fn a_failing_probe_is_the_refusal() {
        let jni = PresentError::Platform("jni".to_string());
        let mut probe = FakeProbe::new(true, true);
        probe.resumed = Err(jni.clone());
        assert_eq!(admit(&with_body(), &mut probe), Err(jni.clone()));
        assert_eq!(probe.asked_surfaces, 0);

        let mut probe = FakeProbe::new(true, true);
        probe.surfaces = Err(jni.clone());
        assert_eq!(admit(&with_body(), &mut probe), Err(jni));
    }

    #[test]
    fn the_request_names_the_body_surface_and_no_rows() {
        let json = wire::sheet_json(&with_body());
        assert!(json.contains("\"title\":\"Frust content, native sheet\""));
        assert!(json.contains("\"actionCount\":0"));
        assert!(json.ends_with(",\"hostedSurface\":7}"), "{json}");
        assert!(!wire::sheet_json(&plain()).contains("hostedSurface"));
    }

    #[test]
    fn a_frust_body_sheet_resolves_like_a_plain_sheet() {
        // A body sheet has no action rows: its parked resolver holds no ids.
        let ids: [String; 0] = [];
        assert_eq!(
            wire::sheet_outcome(wire::OUTCOME_CANCELLED, -1, &ids),
            Ok(SheetOutcome::Dismissed(DismissReason::User))
        );
        assert_eq!(
            wire::sheet_outcome(wire::OUTCOME_DISMISSED, -1, &ids),
            Ok(SheetOutcome::Dismissed(DismissReason::Programmatic))
        );
        assert_eq!(
            wire::sheet_outcome(wire::OUTCOME_HOST_LOST, -1, &ids),
            Ok(SheetOutcome::HostLost)
        );
        assert_eq!(
            wire::sheet_outcome(wire::OUTCOME_NO_HOST, -1, &ids),
            Err(PresentError::NoHost)
        );
        assert!(matches!(
            wire::sheet_outcome(wire::OUTCOME_ACTION, 0, &ids),
            Err(PresentError::Platform(_))
        ));
    }

    #[test]
    fn a_body_surface_that_never_appears_is_a_platform_error_naming_the_bound() {
        let ids: [String; 0] = [];
        let timed_out =
            wire::sheet_outcome(wire::OUTCOME_NO_SURFACE, wire::SURFACE_TIMED_OUT, &ids);
        let Err(PresentError::Platform(message)) = &timed_out else {
            panic!("a platform error, got {timed_out:?}");
        };
        assert!(
            message.contains(&format!("{} ms", wire::HOSTED_SURFACE_WAIT_MS)),
            "names the bound: {message}"
        );
        assert_eq!(
            wire::sheet_outcome(wire::OUTCOME_NO_SURFACE, wire::SURFACE_NO_SHELL, &ids),
            Err(wire::no_surface_error(wire::SURFACE_NO_SHELL)),
            "the show-time check reports what admit refuses with"
        );
        assert!(matches!(
            wire::sheet_outcome(wire::OUTCOME_NO_SURFACE, 5, &ids),
            Err(PresentError::Platform(message)) if message.contains("reason 5")
        ));
    }
}
