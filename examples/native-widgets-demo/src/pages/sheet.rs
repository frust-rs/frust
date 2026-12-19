//! **Sheet** — the native page sheet through `show_native_sheet_into`: a
//! request answered by exactly one [`SheetOutcome`], its content a
//! constrained native schema (title, message, image, up to three action rows —
//! never frust widgets), themed from the active frust [`Theme`].
//!
//! Variants: medium + large with a grabber (the default), a non-dismissible
//! sheet (no swipe-down — only a row or a programmatic dismiss ends it), a
//! custom 0.4 detent (iOS 16+; iOS 15 falls back to the nearest system
//! detent, logged), and a programmatic run that expands to large after 1 s
//! and dismisses after 3 s through the returned `SheetHandle`. User detent
//! drags stream through `on_detent` into the detent readout; they are never
//! outcomes.
//!
//! **Alert over a sheet**: a sheet whose destructive "Stop sharing…" row is
//! an event (`SheetSpec::on_row_tap`), not an outcome — its tap opens a
//! confirmation alert above the sheet, which stays up. The readout lists
//! every resolution in arrival order (each presentation must appear once),
//! and the refusals the tap probes while the two are up: a second sheet, a
//! second alert, and a sheet while the alert is up, each `Busy`. A second
//! trigger dismisses the sheet under the alert 3 s after the alert opens:
//! the alert must resolve `Cancelled` before the sheet.
//!
//! **Frust content in a native sheet**: `show_native_sheet_view` opens a
//! sheet whose native grabber and title sit above a frust body — a line of
//! shared app state (the taps and the last tapped row, also read out on this
//! page), a frust text field, a frust `Done` button that closes the sheet
//! through its `SheetHandle`, and 30 rows, each with a `Tap` button, with a
//! second text field after the third row: near the bottom of the body at the
//! medium detent, so the keyboard covers it unless the body gives way. The
//! whole body scrolls, so it keeps the focused field above the keyboard (its
//! caret reveal) once the sheet shrinks the body to the area the keyboard
//! leaves. Dragged down at its top, the body moves the sheet; dragged up
//! below the large detent, it expands the sheet first. The body is the
//! [`FrustSheetBody`] component, mounted under
//! the `native_sheet_host` the app places at its root; the readout under the
//! button shows the last outcome. Android only for now (the
//! `BottomSheetDialog` parents the shell's hosted surface); every other
//! target reports `Unsupported`.
//!
//! iOS/iPadOS present `UISheetPresentationController`; Android presents a
//! Material `BottomSheetDialog`: Medium is half height (ratio 0.5), Large is
//! expanded, `Custom(f)` is half-ratio `f`. Only ONE half ratio is draggable
//! at a time (the others are reachable through `select_detent`);
//! `largest_undimmed` and `scrolling_expands` are ignored on Android; detent
//! changes still stream to `on_detent`. macOS and every Linux/Windows desktop
//! preview refuse with `PresentError::Unsupported`, which the status line
//! reports - the designed behavior there, not a failure. An iPad in regular
//! width presents a centered form sheet that ignores detents (see the plugin
//! README). Zero native slots at rest.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use frust::{
    AnyView, ButtonStyle, Color, Component, CrossAxisAlignment, EdgeInsets, FlexChild, Get,
    GetUntracked, Padding, ScrollView, Set, SizedBox, Theme, View, button, column, component,
    inflexible, row, scroll_view, text, text_input,
};
use frust_native_widgets::{
    ActionRole, AlertSpec, Detent, PresentError, Presentation, SheetContent, SheetHandle,
    SheetOutcome, SheetSpec, show_native_alert, show_native_sheet, show_native_sheet_view,
};

use crate::push_toast;

use super::alerts::note_outcome;
use super::common::{
    S, block, bump, caption, demo_image_bytes, gap, label, local_sig, page_column, page_header,
    readout, theme,
};

/// This page's index in [`SECTION_LABELS`](crate::SECTION_LABELS).
const SECTION: usize = 5;

/// The native class backing a sheet on this target.
const SHEET_CLASS: &str = if cfg!(target_os = "android") {
    "BottomSheetDialog"
} else if cfg!(target_os = "ios") {
    "UISheetPresentationController"
} else {
    "nothing (Unsupported)"
};

/// The custom detent's fraction of the available height.
const CUSTOM_DETENT: f64 = 0.4;

/// When the programmatic run expands to [`Detent::Large`].
const EXPAND_AFTER: Duration = Duration::from_secs(1);
/// When the programmatic run dismisses, counted from the expand.
const DISMISS_AFTER_EXPAND: Duration = Duration::from_secs(2);

/// How long the forced run leaves the alert up before dismissing the sheet
/// under it.
const DISMISS_UNDER_ALERT_AFTER: Duration = Duration::from_secs(3);

local_sig!(outcome_sig, Option<SheetOutcome>, None);
local_sig!(status_sig, String, "No request yet.".to_string());
local_sig!(detent_sig, String, "(none reported)".to_string());
local_sig!(confirm_status_sig, String, "No request yet.".to_string());
local_sig!(confirm_order_sig, Vec<String>, Vec::new());
local_sig!(confirm_probe_sig, String, "(not probed yet)".to_string());
local_sig!(confirm_sheet_sig, Option<SheetHandle>, None);
// The frust-content sheet: its handle while it is up, the app state its body
// and this page share, and its last outcome.
local_sig!(frust_sheet_handle_sig, Option<SheetHandle>, None);
local_sig!(frust_sheet_taps_sig, u32, 0);
local_sig!(frust_sheet_last_sig, String, "(none)".to_string());
local_sig!(frust_sheet_field_sig, String, String::new());
local_sig!(
    frust_sheet_outcome_sig,
    String,
    "Last outcome: (none yet)".to_string()
);

local_sig!(frust_sheet_lower_field_sig, String, String::new());

/// Rows in the frust-content sheet's list.
const FRUST_SHEET_ROWS: usize = 30;
/// The height of one list row.
const FRUST_SHEET_ROW_HEIGHT: f64 = 52.0;
/// Rows above the sheet's second text field: enough to put it near the bottom
/// of the body at the medium detent.
const FRUST_SHEET_ROWS_ABOVE_LOWER_FIELD: usize = 3;

/// One of the frust-content sheet's rows: its label and a `Tap` button that
/// writes the page's shared state.
fn frust_sheet_row(number: usize, ink: Color) -> impl View<()> {
    SizedBox(None, Some(FRUST_SHEET_ROW_HEIGHT)).child(Padding(
        EdgeInsets::symmetric(16.0, 6.0),
        row()
            .flex(1, text(format!("Frust row {number}")).size(15.0).color(ink))
            .child(
                button("Tap", move |_: &mut ()| {
                    bump(frust_sheet_taps_sig());
                    frust_sheet_last_sig().set(format!("row {number}"));
                })
                .style(ButtonStyle::Secondary)
                .small(),
            )
            .cross_axis(CrossAxisAlignment::Center),
    ))
}

/// The frust-content sheet's body: the shared state line, a text field, a
/// `Done` button and [`FRUST_SHEET_ROWS`] rows with a second text field after
/// the first [`FRUST_SHEET_ROWS_ABOVE_LOWER_FIELD`], all in one vertical
/// scroll, whose caret reveal keeps a focused field above the keyboard once
/// the sheet gives the body only the area the keyboard leaves. Its state is
/// `()`, as a sheet body's is; everything it shows or changes lives in this
/// page's signals, read here and written only from its handlers. Built on the
/// UI thread by `native_sheet_host`, again on every rebuild while the sheet is
/// up.
struct FrustSheetBody;

impl Component for FrustSheetBody {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let ink = theme().scheme().on_surface;
        let shared = format!(
            "Shared app state: {} taps, last {}",
            frust_sheet_taps_sig().get(),
            frust_sheet_last_sig().get()
        );
        let head = column()
            .child(text(shared).size(13.0).color(ink))
            .child(SizedBox(None, Some(8.0)))
            .child(
                text_input(
                    frust_sheet_field_sig().get(),
                    |_: &mut (), value: String| frust_sheet_field_sig().set(value),
                )
                .placeholder("A frust text field"),
            )
            .child(SizedBox(None, Some(8.0)))
            .child(
                button("Done", |_: &mut ()| {
                    if let Some(handle) = frust_sheet_handle_sig().get_untracked() {
                        handle.dismiss();
                    }
                })
                .style(ButtonStyle::Primary),
            )
            .cross_axis(CrossAxisAlignment::Stretch);
        let lower_field = Padding(
            EdgeInsets::symmetric(16.0, 8.0),
            text_input(
                frust_sheet_lower_field_sig().get(),
                |_: &mut (), value: String| frust_sheet_lower_field_sig().set(value),
            )
            .placeholder("A second frust text field"),
        );
        let rows_above: Vec<_> = (1..=FRUST_SHEET_ROWS_ABOVE_LOWER_FIELD)
            .map(|number| frust_sheet_row(number, ink))
            .collect();
        let rows_below: Vec<_> = (FRUST_SHEET_ROWS_ABOVE_LOWER_FIELD + 1..=FRUST_SHEET_ROWS)
            .map(|number| frust_sheet_row(number, ink))
            .collect();
        sheet_scroll(
            column()
                .child(Padding(EdgeInsets::symmetric(16.0, 4.0), head))
                .children(rows_above)
                .child(lower_field)
                .children(rows_below)
                .cross_axis(CrossAxisAlignment::Stretch),
        )
    }
}

/// The frust sheet body's scroll: at its top (or end) a drag moves the sheet
/// instead of stretching the list.
fn sheet_scroll(content: impl View<()>) -> ScrollView<()> {
    scroll_view(content).yield_drag_at_edge()
}

/// Present the frust-content sheet — title, medium and large detents, the
/// grabber, and a [`FrustSheetBody`] body — and write its one outcome into
/// the readout under the button. The handle is kept while the sheet is up,
/// for the body's `Done` button.
fn present_frust_sheet(state: &S, theme: &Theme) {
    let mut spec = SheetSpec::new(SheetContent::new().with_title("Frust content, native sheet"))
        .with_theme(theme)
        .with_detents([Detent::Medium, Detent::Large]);
    spec.grabber = true;
    // Send + Sync: the body captures nothing; it reads the page's signals.
    let presentation = show_native_sheet_view(spec, || component(FrustSheetBody));
    let handle = presentation.sheet_handle();
    frust_sheet_handle_sig().set(handle);
    frust_sheet_outcome_sig().set(if handle.is_some() {
        "Last outcome: (the sheet is up)".to_string()
    } else {
        "Last outcome: (waiting)".to_string()
    });
    let (tab, unseen) = (state.tab, state.unseen_outcomes);
    frust::spawn_local(async move {
        let line = match presentation.await {
            Ok(outcome) => {
                note_outcome(tab, unseen);
                format!("Last outcome: {outcome:?}")
            }
            Err(PresentError::Unsupported) => "Last outcome: Unsupported \u{2014} a frust \
                                               body is Android-only for now (designed)"
                .to_string(),
            Err(err) => format!("Last outcome: refused: {err}"),
        };
        frust_sheet_handle_sig().set(None);
        frust_sheet_outcome_sig().set(line);
    });
}

/// The shared content: title, message, the demo image and three action rows.
fn content() -> SheetContent {
    SheetContent::new()
        .with_title("Share draft")
        .with_message("Anyone with the link can read it. Drag the grabber to change detents.")
        .with_image(demo_image_bytes())
        .with_action("copy", "Copy link", ActionRole::Default)
        .with_action("stop", "Stop sharing", ActionRole::Destructive)
        .with_action("close", "Close", ActionRole::Cancel)
}

/// A sheet spec over [`content`], themed from `theme`, streaming user detent
/// changes into the detent readout.
fn base_spec(theme: &Theme) -> SheetSpec {
    SheetSpec::new(content())
        .with_theme(theme)
        .on_detent(|detent| detent_sig().set(format!("{detent:?}")))
}

/// Present `spec`, clearing the last outcome. An accepted request reads
/// "presented" at once; a refusal resolves on the next task-queue pump and
/// replaces it. The outcome is awaited on the UI task queue, written into this
/// page's signal and counted for the Dialogs badge when another tab is
/// showing. Returns the handle when shown.
fn present_sheet(state: &S, what: &str, spec: SheetSpec) -> Option<SheetHandle> {
    outcome_sig().set(None);
    detent_sig().set("(none reported)".to_string());
    let presentation = show_native_sheet(spec);
    let handle = presentation.sheet_handle();
    if handle.is_some() {
        status_sig().set(format!("{what}: presented"));
    }
    let (tab, unseen) = (state.tab, state.unseen_outcomes);
    let what = what.to_string();
    frust::spawn_local(async move {
        match presentation.await {
            Ok(outcome) => {
                outcome_sig().set(Some(outcome));
                note_outcome(tab, unseen);
            }
            Err(PresentError::Unsupported) => status_sig().set(format!(
                "{what}: Unsupported \u{2014} native sheets are iOS/iPadOS/Android only (designed)"
            )),
            Err(err) => status_sig().set(format!("{what}: refused: {err}")),
        }
    });
    handle
}

/// A readable line for the last outcome.
fn describe_outcome(outcome: Option<&SheetOutcome>) -> String {
    match outcome {
        None => "Outcome: (none yet)".to_string(),
        Some(SheetOutcome::Action(id)) => format!("Outcome: Action(\"{id}\")"),
        Some(SheetOutcome::Dismissed(reason)) => format!("Outcome: Dismissed({reason:?})"),
        Some(SheetOutcome::HostLost) => "Outcome: HostLost".to_string(),
    }
}

/// The confirm sheet's content: "Stop sharing…" is the event row whose tap
/// opens the confirmation alert; the other two rows end the sheet.
fn confirm_content() -> SheetContent {
    SheetContent::new()
        .with_title("Shared draft")
        .with_message("Stop sharing asks first: its confirmation opens over this sheet.")
        .with_action("copy", "Copy link", ActionRole::Default)
        .with_action("stop", "Stop sharing\u{2026}", ActionRole::Destructive)
        .with_action("close", "Close", ActionRole::Cancel)
}

/// Record one resolution, in arrival order.
fn note_resolution(line: String) {
    let mut order = confirm_order_sig().get_untracked();
    order.push(line);
    confirm_order_sig().set(order);
}

/// What a request the demo expects to be refused answered: its error, read
/// without waiting (a refused presentation is already resolved).
fn refusal<T>(mut presentation: Presentation<T>) -> String {
    if presentation.handle().is_some() {
        // Not expected: a refused request has no handle.
        return "ACCEPTED (expected a refusal)".to_string();
    }
    match Pin::new(&mut presentation).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(Err(PresentError::Busy)) => "Busy".to_string(),
        Poll::Ready(Err(err)) => format!("{err}"),
        Poll::Ready(Ok(_)) | Poll::Pending => "no answer".to_string(),
    }
}

/// A minimal sheet for the refusal probes — never shown.
fn probe_sheet() -> SheetSpec {
    SheetSpec::new(SheetContent::new().with_title("Probe"))
}

/// A minimal alert for the refusal probes — never shown.
fn probe_alert() -> AlertSpec {
    AlertSpec::new("Probe", "").with_action("ok", "OK", ActionRole::Default)
}

/// The "Stop sharing…" row's tap, on the platform's main thread with the
/// sheet still up: probe a second sheet, open the confirmation over the
/// sheet, probe a second alert and a sheet while the alert is up, and — for
/// the forced run — dismiss the sheet under the alert after
/// [`DISMISS_UNDER_ALERT_AFTER`].
fn confirm_over_sheet(dismiss_sheet_under_alert: bool) {
    let second_sheet = refusal(show_native_sheet(probe_sheet()));
    let presentation = show_native_alert(
        AlertSpec::new(
            "Stop sharing?",
            "People with the link lose access. The sheet stays open behind this alert.",
        )
        .with_action("keep", "Keep sharing", ActionRole::Cancel)
        .with_action("stop", "Stop sharing", ActionRole::Destructive),
    );
    let second_alert = refusal(show_native_alert(probe_alert()));
    let sheet_over_alert = refusal(show_native_sheet(probe_sheet()));
    confirm_probe_sig().set(format!(
        "Probes: second sheet {second_sheet} \u{b7} second alert {second_alert} \u{b7} sheet \
         while the alert is up {sheet_over_alert}"
    ));
    let accepted = presentation.handle().is_some();
    confirm_status_sig().set(if accepted {
        "Confirmation: presented over the sheet".to_string()
    } else {
        "Confirmation: refused".to_string()
    });
    frust::spawn_local(async move {
        match presentation.await {
            Ok(outcome) => note_resolution(format!("alert {outcome:?}")),
            Err(err) => note_resolution(format!("alert refused: {err}")),
        }
    });
    if accepted && dismiss_sheet_under_alert {
        frust::spawn_local(async move {
            match frust::spawn_blocking(|| std::thread::sleep(DISMISS_UNDER_ALERT_AFTER)).await {
                Ok(()) => {
                    if let Some(handle) = confirm_sheet_sig().get_untracked() {
                        handle.dismiss();
                    }
                }
                Err(join_err) => log::warn!(
                    "native-widgets-demo sheet: dismiss-under-alert timer panicked: {join_err}"
                ),
            }
        });
    }
}

/// Present the confirm sheet, clearing the last run's readout. Its outcome is
/// awaited on the UI task queue, recorded in arrival order and counted for
/// the Dialogs badge when another tab is showing.
fn present_confirm_sheet(state: &S, theme: &Theme, dismiss_sheet_under_alert: bool) {
    confirm_order_sig().set(Vec::new());
    confirm_probe_sig().set("(not probed yet)".to_string());
    let spec = SheetSpec::new(confirm_content())
        .with_theme(theme)
        .on_row_tap("stop", move || {
            confirm_over_sheet(dismiss_sheet_under_alert)
        });
    let presentation = show_native_sheet(spec);
    let handle = presentation.sheet_handle();
    confirm_sheet_sig().set(handle);
    if handle.is_some() {
        confirm_status_sig().set("Sheet: presented".to_string());
    }
    let (tab, unseen) = (state.tab, state.unseen_outcomes);
    frust::spawn_local(async move {
        match presentation.await {
            Ok(outcome) => {
                note_resolution(format!("sheet {outcome:?}"));
                note_outcome(tab, unseen);
            }
            Err(PresentError::Unsupported) => confirm_status_sig().set(
                "Sheet: Unsupported \u{2014} native sheets are iOS/iPadOS/Android only (designed)"
                    .to_string(),
            ),
            Err(err) => confirm_status_sig().set(format!("Sheet: refused: {err}")),
        }
        confirm_sheet_sig().set(None);
    });
}

/// One trigger block: a heading, a caption and a button.
fn trigger(
    title: &str,
    note: &str,
    button_label: &str,
    handler: impl Fn(&mut S) + 'static,
) -> frust::FlexChild<S> {
    block(vec![
        inflexible(label(title)),
        gap(4.0),
        inflexible(caption(note)),
        gap(6.0),
        inflexible(button(button_label, handler)),
    ])
}

/// The deep-link slug of this section: the anchor its tab scrolls to.
pub const ANCHOR: &str = "Sheet";

/// The section body, without a page header: the rows the Dialogs tab stacks
/// under its own section header. See the [module docs](self).
pub fn section(state: &S) -> Vec<FlexChild<S>> {
    // Copy handle, cheap to move into the programmatic run's timers below —
    // see their `Err(join_err)` arms.
    let toasts = state.toasts;
    let outcome = outcome_sig().get();
    let status = status_sig().get();
    let detent = detent_sig().get();
    // Captured at build: an event handler runs outside the build pass, where
    // no theme context is provided.
    let active = theme();

    let readouts = block(vec![
        inflexible(label("Readout")),
        gap(4.0),
        inflexible(readout(format!("Last request: {status}"))),
        inflexible(readout(describe_outcome(outcome.as_ref()))),
        inflexible(readout(format!("Last user detent: {detent}"))),
    ]);

    let arms = block(vec![
        inflexible(label("Per-platform arm")),
        gap(4.0),
        inflexible(caption(format!(
            "iOS/iPadOS UISheetPresentationController \u{b7} Android BottomSheetDialog \u{b7} \
             macOS and desktop previews Unsupported \u{2014} here: {}.",
            SHEET_CLASS
        ))),
        gap(2.0),
        inflexible(caption(
            "Android: Medium = half height (ratio 0.5), Large = expanded, Custom(f) = half \
             ratio f. Only one half ratio is draggable at a time (others via select_detent); \
             largest_undimmed and scrolling_expands are ignored; detent changes still stream \
             to the readout below.",
        )),
    ]);

    let t1 = active.clone();
    let standard = trigger(
        "Medium + large, grabber",
        "The default spec: resting at medium, draggable to large, swipe down to dismiss.",
        "Show sheet",
        move |state: &mut S| {
            present_sheet(
                state,
                "Medium + large",
                base_spec(&t1).with_detents([Detent::Medium, Detent::Large]),
            );
        },
    );

    let t2 = active.clone();
    let non_dismissible = trigger(
        "Non-dismissible",
        "No swipe-down: only an action row ends it.",
        "Show non-dismissible sheet",
        move |state: &mut S| {
            present_sheet(
                state,
                "Non-dismissible",
                base_spec(&t2).with_dismissible(false),
            );
        },
    );

    let t3 = active.clone();
    let custom = trigger(
        "Custom 0.4 detent",
        "Opens at 40% height with large available. iOS 16+; iOS 15 uses the nearest of \
         medium/large.",
        "Show 0.4 sheet",
        move |state: &mut S| {
            present_sheet(
                state,
                "Custom 0.4",
                base_spec(&t3)
                    .with_detents([Detent::Custom(CUSTOM_DETENT), Detent::Large])
                    .with_selected(Detent::Custom(CUSTOM_DETENT)),
            );
        },
    );

    let t7 = active.clone();
    let frust_sheet = block(vec![
        inflexible(label("Frust content in a native sheet")),
        gap(4.0),
        inflexible(caption(
            "show_native_sheet_view: the native grabber and title above a frust body \u{2014} \
             shared state, a text field, a Done button and 30 rows to scroll and tap, with a \
             second text field after row 3. Drag the grabber between medium and large; the body \
             follows the sheet's height and gives way to the keyboard. Android only for now.",
        )),
        gap(6.0),
        inflexible(button("Show frust-content sheet", move |state: &mut S| {
            present_frust_sheet(state, &t7)
        })),
        gap(4.0),
        inflexible(readout(frust_sheet_outcome_sig().get())),
        inflexible(readout(format!(
            "Shared app state: {} taps, last {}, field \"{}\"",
            frust_sheet_taps_sig().get(),
            frust_sheet_last_sig().get(),
            frust_sheet_field_sig().get()
        ))),
    ]);

    let t5 = active.clone();
    let confirm = trigger(
        "Alert over a sheet",
        "\"Stop sharing\u{2026}\" keeps the sheet up and opens a confirmation above it; \
         confirm or cancel it, then close the sheet. Each resolution is listed once, in order.",
        "Show sheet with a confirmation",
        move |state: &mut S| present_confirm_sheet(state, &t5, false),
    );

    let t6 = active.clone();
    let confirm_forced = trigger(
        "Sheet dismissed under its alert",
        "As above, but 3 s after the confirmation opens the app dismisses the sheet: the alert \
         must resolve Cancelled first, then the sheet Dismissed(Programmatic).",
        "Show, confirm, dismiss the sheet",
        move |state: &mut S| present_confirm_sheet(state, &t6, true),
    );

    let confirm_order = confirm_order_sig().get();
    let confirm_readouts = block(vec![
        inflexible(label("Alert over a sheet \u{2014} readout")),
        gap(4.0),
        inflexible(readout(format!(
            "Last request: {}",
            confirm_status_sig().get()
        ))),
        inflexible(readout(if confirm_order.is_empty() {
            "Resolved: (none yet)".to_string()
        } else {
            format!("Resolved, in order: {}", confirm_order.join(" \u{2192} "))
        })),
        inflexible(readout(confirm_probe_sig().get())),
    ]);

    let t4 = active;
    let programmatic = trigger(
        "Programmatic control",
        "Presents at medium, expands to large after 1 s (select_detent), then dismisses after \
         2 s more: the outcome must read Dismissed(Programmatic).",
        "Show, expand, dismiss",
        move |state: &mut S| {
            let Some(handle) = present_sheet(state, "Programmatic", base_spec(&t4)) else {
                return;
            };
            frust::spawn_local(async move {
                // Match each join `Result` and surface a failure rather than
                // silently dropping it (`examples/playground`'s `camera.rs`
                // convention); an expand-timer failure skips the dismiss
                // timer too, since the sheet's detent state is now unknown.
                match frust::spawn_blocking(|| std::thread::sleep(EXPAND_AFTER)).await {
                    Ok(()) => handle.select_detent(Detent::Large),
                    Err(join_err) => {
                        log::warn!(
                            "native-widgets-demo sheet: programmatic expand timer panicked: \
                             {join_err}"
                        );
                        push_toast(
                            toasts,
                            "Sheet: programmatic expand timer failed".to_string(),
                        );
                        return;
                    }
                }
                match frust::spawn_blocking(|| std::thread::sleep(DISMISS_AFTER_EXPAND)).await {
                    Ok(()) => handle.dismiss(),
                    Err(join_err) => {
                        log::warn!(
                            "native-widgets-demo sheet: programmatic dismiss timer panicked: \
                             {join_err}"
                        );
                        push_toast(
                            toasts,
                            "Sheet: programmatic dismiss timer failed".to_string(),
                        );
                    }
                }
            });
        },
    );

    vec![
        readouts,
        arms,
        frust_sheet,
        standard,
        non_dismissible,
        custom,
        programmatic,
        confirm_readouts,
        confirm,
        confirm_forced,
    ]
}

/// The whole section as a standalone page: its [`page_header`] then
/// [`section`]. Kept for [`super::current`] and the headless gate tests; the
/// Dialogs tab stacks [`section`] under its own section header instead.
pub fn page(state: &S) -> AnyView<S> {
    let mut children = vec![page_header(SECTION)];
    children.extend(section(state));
    page_column(children)
}

/// What a drag over the frust sheet body's scroll reports from the hosted
/// pass: the `scroll_consumed` the Android shell returns to the hosted view
/// (times the density). Past frust's slop, a move that consumed nothing is
/// the view's cue to hand the drag to the sheet.
#[cfg(test)]
mod tests {
    use super::*;
    use frust::ScrollController;
    use frust_core::{
        BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, FrameTime,
        HostedSurface, HostedSurfaceId, InputEvent, LayoutCtx, OverlayEventKind, PaintCtx,
        PaintScene, PointerButton, PointerEvent, PointerPhase, RenderRoot, TOUCH_SLOP, Widget,
    };
    use kurbo::{Point, Size};

    const WINDOW: Size = Size::new(390.0, 400.0);
    /// 40 rows of [`FRUST_SHEET_ROW_HEIGHT`]: 2080 px of content in a 400 px body.
    const ROWS: usize = 40;
    const PRESS: Point = Point::new(100.0, 200.0);
    const TRAVEL: f64 = 120.0;

    struct NullScene;

    impl PaintScene for NullScene {
        fn fill_rect(&mut self, _origin: Point, _size: Size, _color: Color) {}
        fn draw_text(&mut self, _origin: Point, _text: &str) {}
    }

    /// The root: the body inside a hosted surface, every event forwarded.
    struct HostedRoot(ChildPod);

    impl Widget for HostedRoot {
        fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            self.0.layout_child(ctx, &bc.loosen());
            bc.max()
        }

        fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
            self.0.paint_child(ctx, scene);
        }

        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            self.0.event_child(ctx, event)
        }
    }

    /// Rows in [`sheet_scroll`], or the same rows with no scroll at all.
    #[derive(Clone)]
    struct Body {
        id: HostedSurfaceId,
        scroll: Option<ScrollController>,
    }

    impl View<()> for Body {
        type Element = HostedRoot;

        fn build(&self, ctx: &mut BuildCtx<'_>) -> HostedRoot {
            let rows: Vec<_> = (0..ROWS)
                .map(|_| SizedBox(None, Some(FRUST_SHEET_ROW_HEIGHT)))
                .collect();
            let content = column()
                .children(rows)
                .cross_axis(CrossAxisAlignment::Stretch);
            let body: Box<dyn Widget> = match &self.scroll {
                Some(c) => Box::new(sheet_scroll(content).controller(c.clone()).build(ctx)),
                None => Box::new(content.build(ctx)),
            };
            HostedRoot(ChildPod::new(Box::new(HostedSurface::new(self.id, body))))
        }

        fn rebuild(&self, _: &Self, _: &mut HostedRoot, _: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }

    struct Sheet {
        root: RenderRoot<(), Body>,
        body: Body,
        clock_ms: f64,
    }

    impl Sheet {
        fn new(scroll: Option<ScrollController>) -> Self {
            let body = Body {
                id: HostedSurfaceId::next(),
                scroll,
            };
            let mut sheet = Self {
                root: RenderRoot::new(),
                body,
                clock_ms: 0.0,
            };
            sheet.frame();
            assert!(
                sheet
                    .root
                    .report_hosted_surface(sheet.body.id, Some(WINDOW), true)
            );
            sheet.settle();
            sheet
        }

        fn frame(&mut self) {
            let body = self.body.clone();
            self.root
                .rebuild(&mut move |_: &mut ()| body.clone(), &mut ());
            self.root.layout(WINDOW);
            self.root.paint(
                &mut NullScene,
                FrameTime::from_nanos((self.clock_ms * 1e6) as u64),
            );
            self.clock_ms += 16.0;
        }

        fn settle(&mut self) {
            for _ in 0..3 {
                self.frame();
                self.root.event(&mut (), &InputEvent::Housekeeping);
            }
        }

        /// One hosted contact at surface-local `y`, as `hosted_pointer_event`
        /// builds it; returns the pass's consumed vertical scroll.
        fn touch(&mut self, phase: PointerPhase, y: f64) -> f64 {
            let event = self.body.id.event(OverlayEventKind::Pointer(PointerEvent {
                phase,
                position: Point::new(PRESS.x, y),
                button: PointerButton::Primary,
            }));
            self.root.event(&mut (), &event).scroll_consumed.y
        }

        /// A drag of `dy` finger px from [`PRESS`] in 10 px moves: what each
        /// move consumed once the travel before it had passed frust's slop.
        fn drag(&mut self, dy: f64) -> Vec<f64> {
            let steps = (dy.abs() / 10.0) as usize;
            let mut past_slop = Vec::new();
            assert_eq!(self.touch(PointerPhase::Down, PRESS.y), 0.0);
            self.frame();
            let mut last = PRESS.y;
            for step in 1..=steps {
                let y = PRESS.y + dy * step as f64 / steps as f64;
                let consumed = self.touch(PointerPhase::Move, y);
                if (last - PRESS.y).abs() > TOUCH_SLOP {
                    past_slop.push(consumed);
                }
                last = y;
                self.frame();
            }
            assert_eq!(self.touch(PointerPhase::Up, last), 0.0);
            self.settle();
            past_slop
        }
    }

    fn scrolled_to(place: impl Fn(&ScrollController)) -> Sheet {
        let controller = ScrollController::new();
        let mut sheet = Sheet::new(Some(controller.clone()));
        place(&controller);
        sheet.settle();
        sheet
    }

    #[test]
    fn a_drag_in_the_middle_of_the_list_is_frusts_both_ways() {
        let mut sheet = scrolled_to(|c| c.jump_to(600.0));
        let down = sheet.drag(TRAVEL);
        assert!(
            !down.is_empty() && down.iter().all(|&c| c < 0.0),
            "{down:?}"
        );
        let up = sheet.drag(-TRAVEL);
        assert!(!up.is_empty() && up.iter().all(|&c| c > 0.0), "{up:?}");
    }

    #[test]
    fn a_list_at_its_top_dragged_down_consumes_nothing() {
        let mut sheet = scrolled_to(|c| c.jump_to(0.0));
        let down = sheet.drag(TRAVEL);
        assert!(
            !down.is_empty() && down.iter().all(|&c| c == 0.0),
            "{down:?}"
        );
    }

    #[test]
    fn a_list_at_its_end_dragged_up_consumes_nothing() {
        let mut sheet = scrolled_to(ScrollController::jump_to_end);
        let up = sheet.drag(-TRAVEL);
        assert!(!up.is_empty() && up.iter().all(|&c| c == 0.0), "{up:?}");
    }

    #[test]
    fn a_body_with_no_scroll_consumes_nothing_either_way() {
        let mut sheet = Sheet::new(None);
        for travel in [TRAVEL, -TRAVEL] {
            let moves = sheet.drag(travel);
            assert!(
                !moves.is_empty() && moves.iter().all(|&c| c == 0.0),
                "{moves:?}"
            );
        }
    }
}
