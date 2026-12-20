//! **View sheets** — `show_native_sheet_view`: a native sheet (grabber, title,
//! medium and large detents) whose body is frust content. Three sheets, one
//! trigger each, so a gate can walk the cases a view sheet has:
//!
//! * **Form** — two frust text fields (the second obscured) and a `Save`
//!   button that stores both values and closes the sheet through its
//!   [`SheetHandle`]; the page behind reads the saved pair out.
//! * **List** — [`LIST_ROWS`] rows, each with a `Tap row N` button; a tap
//!   updates a readout inside the sheet and the same line on the page. The
//!   whole body is one [`sheet_scroll`], so a drag at its edge moves the
//!   sheet and a focused field is kept above the keyboard.
//! * **Plain** — a text block and a `Close` button, no scroll view: a drag on
//!   it always belongs to the sheet.
//!
//! Every control carries its own text as the accessibility label (buttons)
//! or an explicit `label` (fields), and each sheet has a `Last outcome` line.
//! Only one view sheet can be open at a time and the app places one
//! `native_sheet_host`. Android presents these today; every other target
//! resolves `Unsupported`, which the outcome line spells out instead of
//! failing silently.

use frust::{
    ButtonStyle, Color, Component, CrossAxisAlignment, EdgeInsets, FlexChild, Get, GetUntracked,
    Padding, ScrollView, Set, SizedBox, Theme, View, button, column, component, inflexible, row,
    scroll_view, text, text_input,
};
use frust_native_widgets::{
    Detent, PresentError, SheetContent, SheetHandle, SheetOutcome, SheetSpec,
    show_native_sheet_view,
};

use super::alerts::note_outcome;
use super::common::{S, block, bump, caption, gap, label, local_sig, readout, theme};

/// Rows in the list sheet.
const LIST_ROWS: usize = 40;
/// The height of one list row.
const ROW_HEIGHT: f64 = 52.0;

/// Which of the three view sheets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Form,
    List,
    Plain,
}

impl Kind {
    /// The sheet's native title.
    fn title(self) -> &'static str {
        match self {
            Kind::Form => "Form sheet",
            Kind::List => "List sheet",
            Kind::Plain => "Plain sheet",
        }
    }

    /// The trigger button's text.
    fn trigger_label(self) -> &'static str {
        match self {
            Kind::Form => "Show form sheet",
            Kind::List => "Show list sheet",
            Kind::Plain => "Show plain sheet",
        }
    }

    /// The outcome readout for this sheet.
    fn outcome(self) -> frust::RwSignal<String> {
        match self {
            Kind::Form => form_outcome_sig(),
            Kind::List => list_outcome_sig(),
            Kind::Plain => plain_outcome_sig(),
        }
    }
}

// The handle of the sheet that is up (only one at a time), each sheet's last
// outcome, and the state the bodies share with the page behind them.
local_sig!(handle_sig, Option<SheetHandle>, None);
local_sig!(form_outcome_sig, String, outcome_none());
local_sig!(list_outcome_sig, String, outcome_none());
local_sig!(plain_outcome_sig, String, outcome_none());
local_sig!(name_sig, String, String::new());
local_sig!(secret_sig, String, String::new());
local_sig!(saved_sig, Option<(String, String)>, None);
local_sig!(taps_sig, u32, 0);
local_sig!(last_row_sig, Option<usize>, None);

fn outcome_none() -> String {
    "Last outcome: (none yet)".to_string()
}

/// The list sheet's tap readout, shown inside the sheet and on the page.
fn tap_line(taps: u32, last: Option<usize>) -> String {
    match last {
        Some(row) => format!("List taps: {taps}, last row {row}"),
        None => format!("List taps: {taps}, last row (none)"),
    }
}

/// The form's saved pair as the page reads it out.
fn saved_line(saved: Option<&(String, String)>) -> String {
    match saved {
        Some((name, secret)) => format!("Saved name \"{name}\", secret \"{secret}\""),
        None => "Saved: (nothing yet)".to_string(),
    }
}

/// The one outcome line a presentation's resolution reads as.
fn outcome_line(result: &Result<SheetOutcome, PresentError>) -> String {
    match result {
        Ok(outcome) => format!("Last outcome: {outcome:?}"),
        Err(PresentError::Unsupported) => "Last outcome: Unsupported \u{2014} a frust body is \
                                           Android and iOS only (designed)"
            .to_string(),
        Err(err) => format!("Last outcome: refused: {err}"),
    }
}

/// The body's scroll: at its top (or end) a drag moves the sheet instead of
/// stretching the list.
fn sheet_scroll(content: impl View<()>) -> ScrollView<()> {
    scroll_view(content).yield_drag_at_edge()
}

/// Close the sheet that is up, if any.
fn close_sheet() {
    if let Some(handle) = handle_sig().get_untracked() {
        handle.dismiss();
    }
}

/// The form's `Save`: store both field values for the page behind, then close
/// the sheet through `handle`, which resolves it `Dismissed(Programmatic)`.
fn save(handle: Option<SheetHandle>) {
    saved_sig().set(Some((
        name_sig().get_untracked(),
        secret_sig().get_untracked(),
    )));
    if let Some(handle) = handle {
        handle.dismiss();
    }
}

/// The form sheet's body: two text fields, the second obscured, and `Save`.
struct FormBody;

impl Component for FormBody {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let ink = theme().scheme().on_surface;
        sheet_scroll(Padding(
            EdgeInsets::symmetric(16.0, 8.0),
            column()
                .child(text("Form body: two fields and Save").size(13.0).color(ink))
                .child(SizedBox(None, Some(8.0)))
                .child(
                    text_input(name_sig().get(), |_: &mut (), value: String| {
                        name_sig().set(value)
                    })
                    .label("Form name")
                    .placeholder("Name"),
                )
                .child(SizedBox(None, Some(8.0)))
                .child(
                    text_input(secret_sig().get(), |_: &mut (), value: String| {
                        secret_sig().set(value)
                    })
                    .label("Form secret")
                    .placeholder("Secret")
                    .obscured(true),
                )
                .child(SizedBox(None, Some(12.0)))
                .child(
                    button("Save", |_: &mut ()| save(handle_sig().get_untracked()))
                        .style(ButtonStyle::Primary),
                )
                .cross_axis(CrossAxisAlignment::Stretch),
        ))
    }
}

/// One list row: its label and a `Tap row N` button writing the shared state.
fn list_row(number: usize, ink: Color) -> impl View<()> {
    SizedBox(None, Some(ROW_HEIGHT)).child(Padding(
        EdgeInsets::symmetric(16.0, 6.0),
        row()
            .flex(1, text(format!("List row {number}")).size(15.0).color(ink))
            .child(
                button(format!("Tap row {number}"), move |_: &mut ()| {
                    bump(taps_sig());
                    last_row_sig().set(Some(number));
                })
                .style(ButtonStyle::Secondary)
                .small(),
            )
            .cross_axis(CrossAxisAlignment::Center),
    ))
}

/// The list sheet's body: the tap readout, then [`LIST_ROWS`] rows, all in one
/// [`sheet_scroll`].
struct ListBody;

impl Component for ListBody {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let ink = theme().scheme().on_surface;
        let rows: Vec<_> = (1..=LIST_ROWS).map(|n| list_row(n, ink)).collect();
        sheet_scroll(
            column()
                .child(Padding(
                    EdgeInsets::symmetric(16.0, 8.0),
                    text(format!(
                        "In sheet: {}",
                        tap_line(taps_sig().get(), last_row_sig().get())
                    ))
                    .size(13.0)
                    .color(ink),
                ))
                .children(rows)
                .cross_axis(CrossAxisAlignment::Stretch),
        )
    }
}

/// The plain sheet's body: a text block and `Close`, no scroll view.
struct PlainBody;

impl Component for PlainBody {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let ink = theme().scheme().on_surface;
        Padding(
            EdgeInsets::symmetric(16.0, 12.0),
            column()
                .child(
                    text(
                        "Plain body: a text block and a Close button. There is no scroll view, \
                         so a drag anywhere on it moves the sheet.",
                    )
                    .size(15.0)
                    .color(ink),
                )
                .child(SizedBox(None, Some(12.0)))
                .child(button("Close", |_: &mut ()| close_sheet()).style(ButtonStyle::Primary))
                .cross_axis(CrossAxisAlignment::Stretch),
        )
    }
}

/// The spec every view sheet shares: its native title, medium and large
/// detents and the grabber.
fn spec_for(kind: Kind, theme: &Theme) -> SheetSpec {
    let mut spec = SheetSpec::new(SheetContent::new().with_title(kind.title()))
        .with_theme(theme)
        .with_detents([Detent::Medium, Detent::Large]);
    spec.grabber = true;
    spec
}

/// Present `kind`'s sheet and write its one outcome into that sheet's
/// readout. The handle is kept while the sheet is up, for the body's own
/// closing button.
fn present(state: &S, kind: Kind, theme: &Theme) {
    let spec = spec_for(kind, theme);
    // Send + Sync: the bodies capture nothing; they read this page's signals.
    let presentation = match kind {
        Kind::Form => show_native_sheet_view(spec, || component(FormBody)),
        Kind::List => show_native_sheet_view(spec, || component(ListBody)),
        Kind::Plain => show_native_sheet_view(spec, || component(PlainBody)),
    };
    let handle = presentation.sheet_handle();
    handle_sig().set(handle);
    kind.outcome().set(if handle.is_some() {
        "Last outcome: (the sheet is up)".to_string()
    } else {
        "Last outcome: (waiting)".to_string()
    });
    let (tab, unseen) = (state.tab, state.unseen_outcomes);
    frust::spawn_local(async move {
        let result = presentation.await;
        if result.is_ok() {
            note_outcome(tab, unseen);
        }
        handle_sig().set(None);
        kind.outcome().set(outcome_line(&result));
    });
}

/// One trigger block: a caption, the button, and the sheet's outcome line.
fn trigger(state_theme: Theme, kind: Kind, note: &str, extra: Vec<FlexChild<S>>) -> FlexChild<S> {
    let mut children = vec![
        inflexible(label(kind.title())),
        gap(4.0),
        inflexible(caption(note.to_string())),
        gap(6.0),
        inflexible(button(kind.trigger_label(), move |state: &mut S| {
            present(state, kind, &state_theme)
        })),
        gap(4.0),
        inflexible(readout(format!(
            "{}: {}",
            kind.title(),
            kind.outcome().get()
        ))),
    ];
    children.extend(extra);
    block(children)
}

/// The three trigger blocks the Dialogs tab stacks under the Sheet section.
pub fn section() -> Vec<FlexChild<S>> {
    let active = theme();
    let saved = saved_sig().get();
    vec![
        inflexible(label("Frust content in a native sheet")),
        trigger(
            active.clone(),
            Kind::Form,
            "Two frust text fields (the second obscured) and Save, which stores both and \
             closes the sheet through its handle.",
            vec![inflexible(readout(saved_line(saved.as_ref())))],
        ),
        trigger(
            active.clone(),
            Kind::List,
            "40 rows to scroll and tap; a drag at the list's edge moves the sheet.",
            vec![inflexible(readout(tap_line(
                taps_sig().get(),
                last_row_sig().get(),
            )))],
        ),
        trigger(
            active,
            Kind::Plain,
            "A text block and a Close button, no scroll view. Android and iOS; other targets \
             report Unsupported.",
            Vec::new(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};

    use super::*;
    use frust::ScrollController;
    use frust_core::{
        BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, FrameTime,
        HostedSurface, HostedSurfaceId, InputEvent, LayoutCtx, OverlayEventKind, PaintCtx,
        PaintScene, PointerButton, PointerEvent, PointerPhase, RenderRoot, TOUCH_SLOP, Widget,
    };
    use frust_native_widgets::{DismissReason, native_sheet_host};
    use kurbo::{Point, Size};

    const WINDOW: Size = Size::new(390.0, 400.0);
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

    /// [`LIST_ROWS`] blank rows in [`sheet_scroll`], or the same rows with no
    /// scroll at all (the plain sheet's shape).
    #[derive(Clone)]
    struct Body {
        id: HostedSurfaceId,
        scroll: Option<ScrollController>,
    }

    impl View<()> for Body {
        type Element = HostedRoot;

        fn build(&self, ctx: &mut BuildCtx<'_>) -> HostedRoot {
            let rows: Vec<_> = (0..LIST_ROWS)
                .map(|_| SizedBox(None, Some(ROW_HEIGHT)))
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
    fn the_plain_body_reports_zero_consumed_scroll_either_way() {
        let mut sheet = Sheet::new(None);
        for travel in [TRAVEL, -TRAVEL] {
            let moves = sheet.drag(travel);
            assert!(
                !moves.is_empty() && moves.iter().all(|&c| c == 0.0),
                "{moves:?}"
            );
        }
    }

    /// The accessibility labels and values the body publishes once laid out.
    fn published<V: View<()>>(view: impl Fn() -> V + 'static) -> Vec<String> {
        let mut root: RenderRoot<(), V> = RenderRoot::new();
        root.rebuild(&mut move |_: &mut ()| view(), &mut ());
        let mut tcx = frust_text::TextContext::new();
        let size = root.layout_with_text(WINDOW, &mut tcx);
        assert!(size.width > 0.0 && size.height > 0.0, "{size:?}");
        root.paint(&mut NullScene, FrameTime::from_nanos(0));
        root.semantics()
            .nodes
            .iter()
            .flat_map(|(_, node)| {
                [
                    node.label().map(str::to_string),
                    node.value().map(str::to_string),
                ]
            })
            .flatten()
            .collect()
    }

    fn contains(texts: &[String], needle: &str) -> bool {
        texts.iter().any(|t| t.contains(needle))
    }

    #[test]
    fn the_form_body_builds_and_labels_its_controls() {
        let texts = published(|| component(FormBody));
        for needle in ["Form name", "Form secret", "Save"] {
            assert!(contains(&texts, needle), "{needle}: {texts:?}");
        }
    }

    #[test]
    fn the_list_body_builds_and_labels_its_rows() {
        let texts = published(|| component(ListBody));
        for needle in ["Tap row 1", "In sheet: List taps"] {
            assert!(contains(&texts, needle), "{needle}: {texts:?}");
        }
    }

    #[test]
    fn the_plain_body_builds_and_labels_its_button() {
        let texts = published(|| component(PlainBody));
        for needle in ["Plain body", "Close"] {
            assert!(contains(&texts, needle), "{needle}: {texts:?}");
        }
    }

    #[test]
    fn save_stores_both_values_for_the_page_behind() {
        name_sig().set("Ada".to_string());
        secret_sig().set("hunter2".to_string());
        saved_sig().set(None);
        assert_eq!(
            saved_line(saved_sig().get_untracked().as_ref()),
            "Saved: (nothing yet)"
        );
        // No sheet is up on a host, so there is no handle to close.
        save(None);
        assert_eq!(
            saved_line(saved_sig().get_untracked().as_ref()),
            "Saved name \"Ada\", secret \"hunter2\""
        );
    }

    #[test]
    fn a_programmatic_dismiss_reads_as_the_save_outcome() {
        let line = outcome_line(&Ok(SheetOutcome::Dismissed(DismissReason::Programmatic)));
        assert_eq!(line, "Last outcome: Dismissed(Programmatic)");
    }

    #[test]
    fn a_tap_updates_the_shared_readout() {
        taps_sig().set(0);
        last_row_sig().set(None);
        assert_eq!(tap_line(0, None), "List taps: 0, last row (none)");
        bump(taps_sig());
        last_row_sig().set(Some(7));
        assert_eq!(
            tap_line(taps_sig().get_untracked(), last_row_sig().get_untracked()),
            "List taps: 1, last row 7"
        );
    }

    /// Where no platform arm hosts a view body, the request resolves
    /// `Unsupported` and the outcome line says so.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[test]
    fn an_unsupported_target_shows_its_message() {
        let mut root: RenderRoot<(), _> = RenderRoot::new();
        root.rebuild(
            &mut |_: &mut ()| native_sheet_host(SizedBox(None, Some(10.0))),
            &mut (),
        );
        root.layout(WINDOW);
        let mut presentation =
            show_native_sheet_view(spec_for(Kind::Plain, &theme()), || component(PlainBody));
        assert!(presentation.sheet_handle().is_none());
        let result = match Pin::new(&mut presentation).poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(result) => result,
            Poll::Pending => panic!("a refused request resolves on its first poll"),
        };
        assert_eq!(result.as_ref().err(), Some(&PresentError::Unsupported));
        let line = outcome_line(&result);
        assert!(line.contains("Unsupported"), "{line}");
        assert!(line.contains("Android and iOS only"), "{line}");
    }
}
