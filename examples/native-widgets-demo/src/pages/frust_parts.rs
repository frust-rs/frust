//! **Frust parts** — a Lab page pushed as a detail page (a LARGE native title)
//! that puts five frust-drawn parts inside the native scaffold, so the phone
//! gates can walk each combination:
//!
//! 1. beUI [`pull_to_refresh`] under the large title, fed the scroll view's
//!    own overscroll (the faithful route, see its module docs); a refresh
//!    holds the flag for [`REFRESH_HOLD`] through a [`Timer`] and bumps a
//!    visible counter;
//! 2. a beUI grouped list of [`SWITCH_ROWS`] rows, each ending in a
//!    `native_switch` bound to page state, scrolling with the body;
//! 3. a beUI [`bottom_sheet`] mounted in a `Stack` over the body;
//! 4. a text field and, as the LAST row of the scroll, a masked beUI field
//!    that does not invite the password manager;
//! 5. a frust-drawn action bar pinned under the scroll view, on the bottom
//!    safe-area inset and the keyboard, showing the two insets it sees.
//!
//! beUI parts are used without `frust_beui::install`: the app keeps Glyph.
//!
//! # Back closes the sheet, not the page
//!
//! A sheet mounted in a `Stack` gets no back press of its own (limitation
//! `beui-stack-modal-no-back-press`), and a [`BackFallback`] ranks after
//! every navigator, so on a pushed page the Lab navigator would take the press
//! and pop the page. [`open`] therefore pushes the page with a `can_pop` cell
//! that reads `false` while the sheet is up and a `dismiss_signal` the
//! navigator bumps instead of popping; this page's next build sees the bump
//! and shows the sheet closed. The page still installs a `back_fallback` that
//! closes the sheet, which is what answers the press wherever the page is not
//! above a navigator root (the headless tests mount it bare).
//!
//! # The action bar and the insets
//!
//! The bar is wrapped in `safe_area(..).top(false).keyboard(true)`: its bottom
//! pad is the larger of the bottom padding and the keyboard inset the body
//! still sees, so it sits above the bottom inset at rest and on the keyboard
//! while it is up. Inside `native_scaffold` the body is already resized above
//! the keyboard (`resize_to_avoid_keyboard`, on by default), so the body sees
//! no keyboard inset and the wrapper adds nothing twice; [`INSETS_CASE`] says
//! which case applies on this platform, and the bar prints the live
//! `window_insets()` values ([`InsetReadout`]) for the gate to read.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use frust::authoring::text::{TextContext, TextLayout, TextStyle};
use frust::authoring::{
    BoxConstraints, Brush, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent,
    LayoutCtx, PaintCtx, PaintScene, Point, Role, SemanticsCtx, Size, View, Widget, build_child,
    rebuild_child, route_event_single, teardown_child,
};
use frust::time::{Duration, Timer};
use frust::{
    AnyView, Axis, BackFallback, ButtonStyle, Color, CrossAxisAlignment, EdgeInsets, FlexChild,
    FlexView, Get, GetUntracked, Padding, PushOptions, ScrollInfo, Set, SizedBox, Theme, Update,
    any, back_fallback, button, column, container, flexible, inflexible, safe_area, scroll_view,
    stack,
};
use frust_beui::components::bottom_sheet::bottom_sheet;
use frust_beui::components::grouped_list::{grouped_list, list_row};
use frust_beui::components::input::input;
use frust_beui::components::pull_to_refresh::pull_to_refresh;
use frust_native_widgets::{live_slot_count, native_switch};

use super::common::{
    PLATFORM, S, anchor_probe, bump, caption, chip, gap, label, live_refresh, local_sig, readout,
    theme,
};
use crate::{DetailRoute, Tab, push_toast};

/// The page's bar title, shown large, and the route it is pushed with.
pub const TITLE: &str = "Frust parts";

/// The page's deep-link slug: `native-widgets-demo://section/frust-parts`.
pub const SLUG: &str = "frust-parts";

/// The one-line summary the Lab list and this page show.
pub const SUMMARY: &str = "Frust-drawn parts inside the native scaffold: pull-to-refresh under the \
     large title, native switch rows, a bottom sheet, a masked field and a bottom action bar.";

/// The rows of the switch list, top to bottom; each ends in a native switch.
pub const SWITCH_ROWS: [&str; 8] = [
    "Wi-Fi",
    "Bluetooth",
    "Airplane mode",
    "Notifications",
    "Location",
    "Background refresh",
    "Haptics",
    "Reduce motion",
];

/// The native slots this page publishes at rest with its whole body visible:
/// one per switch row. Nothing else on the page is native.
pub const SLOTS_AT_REST: usize = SWITCH_ROWS.len();

/// How long a refresh holds the indicator up.
pub const REFRESH_HOLD: Duration = Duration::from_millis(1500);

/// The [`anchor_probe`] key of the action bar's own box (inside its safe
/// area): where the bar is drawn, for the keyboard tests.
pub const BAR_KEY: &str = "frust-parts.bar";

/// The [`anchor_probe`] key of the masked field.
pub const API_KEY_KEY: &str = "frust-parts.api-key";

/// The open-sheet button's label.
pub const OPEN_SHEET: &str = "Open sheet";

/// The sheet's sentence starts with this, then quotes the masked field's length.
pub const SHEET_SENTENCE: &str = "The API key field holds";

/// The bar's primary and secondary buttons.
pub const BAR_PRIMARY: &str = "Save changes";
/// See [`BAR_PRIMARY`].
pub const BAR_SECONDARY: &str = "Discard notes";

/// The native switch's slot size: wide enough for the Android `Switch`
/// graphic, which it draws at the right of its frame.
const SWITCH_SIZE: (f64, f64) = (64.0, 32.0);

/// The bar's padding around its content.
const BAR_PAD: f64 = 12.0;

/// The height kept free at the top of the bar for the [`InsetReadout`] line.
const READOUT_LINE: f64 = 16.0;

/// The [`InsetReadout`] line's font size.
const READOUT_SIZE: f32 = 11.0;

/// Which inset case applies to the bar on this platform (see the module docs).
pub const INSETS_CASE: &str = if cfg!(target_os = "android") {
    "Android: the host ends the surface above the native bottom bars and the scaffold resizes \
     the body above the keyboard, so the bar should read bottom padding 0 and keyboard 0 in \
     both states: its safe area adds nothing and the bar sits directly on what is below the body."
} else if cfg!(target_os = "ios") {
    "iOS: the body runs to the bottom edge under the bars (the tab bar hides on a pushed page), \
     and the safe area reports what covers it, the home indicator at least, so the bar pads by \
     that bottom inset at rest; with the keyboard up the scaffold resizes the body and drops the \
     padding the keyboard covers, so keyboard reads 0 and nothing is padded twice."
} else {
    "Fallback chrome (this build): the frust-drawn bars consume the bottom inset and the \
     scaffold resizes the body above the keyboard, so both read 0 here. Outside a resizing \
     scaffold the same safe_area(..).keyboard(true) pads by the keyboard and lifts the bar onto it."
};

// ---------------------------------------------------------------------------
// Page state
// ---------------------------------------------------------------------------

/// The switches' seeded state: every other row on.
const SEEDED_SWITCHES: [bool; SWITCH_ROWS.len()] =
    [true, false, true, false, true, false, false, false];

local_sig!(switches_sig, [bool; SWITCH_ROWS.len()], SEEDED_SWITCHES);
local_sig!(refreshing_sig, bool, false);
local_sig!(refresh_count_sig, u32, 0);
local_sig!(overscroll_sig, f64, 0.0);
local_sig!(scroll_offset_sig, f64, 0.0);
local_sig!(sheet_open_sig, bool, false);
local_sig!(notes_sig, String, String::new());
local_sig!(api_key_sig, String, String::new());

/// The non-reactive handles shared by the push, the page and its back
/// handling (see the module docs).
struct SheetGate {
    /// Handed to the push as `can_pop`: `false` while the sheet is up.
    can_pop: Rc<Cell<bool>>,
    /// Handed to the push as `dismiss_signal`: the navigator bumps it for a
    /// back press it refused to pop.
    back: Rc<Cell<u64>>,
    /// [`Self::back`] when the sheet last opened: a later bump closed it.
    opened_at: Cell<u64>,
    /// Closes the sheet on a back press no navigator claims.
    fallback: BackFallback,
    /// The running refresh's timer; replacing it cancels the old one.
    refresh_timer: RefCell<Option<Timer>>,
}

frust::thread_slot! {
    static GATE: Rc<SheetGate> = Rc::new(SheetGate {
        can_pop: Rc::new(Cell::new(true)),
        back: Rc::new(Cell::new(0)),
        opened_at: Cell::new(0),
        fallback: BackFallback::new(|| sheet_shown(false), close_sheet),
        refresh_timer: RefCell::new(None),
    });
}

/// This thread's [`SheetGate`].
fn gate() -> Rc<SheetGate> {
    GATE.get()
}

/// Whether the sheet is up: opened, and no back press closed it since.
/// `tracked` subscribes the caller (a build) to the open flag.
fn sheet_shown(tracked: bool) -> bool {
    let open = if tracked {
        sheet_open_sig().get()
    } else {
        sheet_open_sig().get_untracked()
    };
    let gate = gate();
    open && gate.back.get() == gate.opened_at.get()
}

/// Open the sheet — an event handler's write.
fn open_sheet() {
    let gate = gate();
    gate.opened_at.set(gate.back.get());
    gate.can_pop.set(false);
    sheet_open_sig().set(true);
}

/// Close the sheet — an event handler's (or the back fallback's) write.
fn close_sheet() {
    gate().can_pop.set(true);
    if sheet_open_sig().get_untracked() {
        sheet_open_sig().set(false);
    }
}

/// A pull released past the threshold: raise the flag for [`REFRESH_HOLD`]
/// and count the refresh. The timer runs on the UI thread.
fn start_refresh() {
    refreshing_sig().set(true);
    bump(refresh_count_sig());
    let timer = Timer::unowned(REFRESH_HOLD, || refreshing_sig().set(false));
    gate().refresh_timer.replace(Some(timer));
}

/// The masked field's length, in characters.
fn api_key_len() -> usize {
    api_key_sig().get().chars().count()
}

// ---------------------------------------------------------------------------
// Push
// ---------------------------------------------------------------------------

/// Whether the Lab navigator already shows this page.
fn showing(state: &S) -> bool {
    state.route(Tab::Lab).depth() > 1
        && state
            .route(Tab::Lab)
            .current()
            .as_ref()
            .and_then(DetailRoute::from_location)
            .is_some_and(|route| route.title == TITLE)
}

/// Push this page onto the Lab navigator (the Lab list's row and the
/// `frust-parts` deep link), unless it is already there. The sheet starts
/// closed. Event-handler or router writes only.
pub fn open(state: &S) {
    if showing(state) {
        return;
    }
    close_sheet();
    let gate = gate();
    let route = DetailRoute::new(TITLE, "");
    let handles = state.clone();
    state.nav(Tab::Lab).push_with_options(
        move || page(&handles),
        PushOptions::opaque()
            .route(route.location())
            .can_pop(Rc::clone(&gate.can_pop))
            .dismiss_signal(Rc::clone(&gate.back)),
    );
}

// ---------------------------------------------------------------------------
// The page
// ---------------------------------------------------------------------------

/// The page body, without its route: see the module docs. Its scroll view is
/// the shell's detail scroll, which the scaffold mirrors; on iOS the large
/// title collapses with it.
// erasure: keep page-fn contract: a pushed page is an AnyView, mounted as one by the smoke tests
pub fn page(state: &S) -> AnyView<S> {
    let gate = gate();
    let shown = sheet_shown(true);
    // The navigator reads the cell live: keep it in step with what is drawn.
    gate.can_pop.set(!shown);

    let scroller = scroll_view(
        safe_area(Padding(
            EdgeInsets::all(16.0),
            FlexView::new(Axis::Vertical, body()).cross_axis(CrossAxisAlignment::Stretch),
        ))
        .bottom(false),
    )
    .controller(state.detail_scroll.clone())
    .on_scroll(|_: &mut S, info: ScrollInfo| {
        let pull = overscroll_sig();
        if pull.get_untracked() != info.overscroll {
            pull.set(info.overscroll);
        }
        // The pull's direct-drag route arms only at the top of the page.
        let offset = scroll_offset_sig();
        if offset.get_untracked() != info.offset {
            offset.set(info.offset);
        }
    });
    let pulled = pull_to_refresh(scroller, |_: &mut S| start_refresh())
        .refreshing(refreshing_sig().get())
        .overscroll(overscroll_sig().get())
        .scroll_offset(scroll_offset_sig().get());

    let layout = column()
        .push(flexible(1, pulled))
        .child(action_bar())
        .cross_axis(CrossAxisAlignment::Stretch);

    any(stack()
        .child(back_fallback(
            &gate.fallback,
            SizedBox(Some(f64::INFINITY), Some(f64::INFINITY)).child(layout),
        ))
        .child(sheet(shown)))
}

/// The scroll content, top to bottom; the masked field is the last row.
fn body() -> Vec<FlexChild<S>> {
    let mut rows = vec![
        inflexible(caption(SUMMARY)),
        gap(6.0),
        inflexible(caption(format!("This build: {PLATFORM}."))),
        gap(6.0),
        inflexible(caption(INSETS_CASE)),
        gap(8.0),
    ];
    rows.extend(live_slots());
    rows.extend([gap(12.0), refresh_readout(), gap(16.0)]);
    rows.extend(switch_list());
    rows.extend([
        gap(16.0),
        inflexible(label("Bottom sheet")),
        gap(4.0),
        inflexible(caption(
            "A beUI bottom sheet mounted in a Stack over the body. Back closes it and leaves \
             the page; a drag down or a tap on the scrim dismisses it.",
        )),
        gap(8.0),
        inflexible(button(OPEN_SHEET, |_: &mut S| open_sheet()).style(ButtonStyle::Primary)),
        gap(16.0),
        inflexible(label("Fields")),
        gap(4.0),
        inflexible(caption(
            "The masked field is the last row: focusing it scrolls it above the bar and the \
             keyboard. It is not a password, so it does not invite the password manager.",
        )),
        gap(8.0),
        inflexible(
            input(notes_sig().get(), |_: &mut S, value| notes_sig().set(value))
                .label("Notes")
                .placeholder("Anything worth keeping"),
        ),
        gap(12.0),
        inflexible(anchor_probe(
            API_KEY_KEY,
            input(api_key_sig().get(), |_: &mut S, value| {
                api_key_sig().set(value)
            })
            .label("API key")
            .placeholder("sk-...")
            .password(true)
            .password_autofill(false),
        )),
    ]);
    rows
}

/// The live native-slot count against this page's at-rest count, and its
/// re-read chip (see [`super::common::live_readout`]).
fn live_slots() -> Vec<FlexChild<S>> {
    let _ = live_refresh().get();
    let expected = if cfg!(any(
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    )) {
        SLOTS_AT_REST
    } else {
        0
    };
    vec![
        inflexible(readout(format!(
            "Live native slots (process): {} \u{2014} expected at rest here: {expected}",
            live_slot_count()
        ))),
        gap(4.0),
        inflexible(chip("Re-read live count", |_: &mut S| bump(live_refresh()))),
    ]
}

/// The pull-to-refresh readout: the count, and the flag while it is up.
fn refresh_readout() -> FlexChild<S> {
    let count = refresh_count_sig().get();
    let status = if refreshing_sig().get() {
        "refreshing"
    } else {
        "idle"
    };
    inflexible(readout(format!(
        "Refreshed {count} times \u{b7} {status} \u{b7} pull down from the top to refresh"
    )))
}

/// The grouped list: one row per [`SWITCH_ROWS`] entry, each ending in a
/// native switch on the page's switch state, then how many are on.
fn switch_list() -> Vec<FlexChild<S>> {
    let switches = switches_sig().get();
    let rows = SWITCH_ROWS.iter().enumerate().map(|(index, title)| {
        list_row(*title).trailing(
            native_switch(switches[index])
                .content_description(*title)
                .size(SWITCH_SIZE.0, SWITCH_SIZE.1)
                .on_toggle(move |requested| {
                    switches_sig().update(|all| all[index] = requested);
                }),
        )
    });
    let on = switches.iter().filter(|on| **on).count();
    vec![
        inflexible(label("Native switches in a scrolling list")),
        gap(8.0),
        inflexible(grouped_list(rows)),
        gap(6.0),
        inflexible(readout(format!(
            "On: {on} of {} switches",
            SWITCH_ROWS.len()
        ))),
    ]
}

/// The bottom sheet, open while `shown`: a sentence quoting the masked
/// field's length, a short list and two full-width buttons.
fn sheet(shown: bool) -> impl View<S> {
    let length = api_key_len();
    let bullets = [
        "Mounted in the page's own Stack, inside the body.",
        "Back closes it; the page stays.",
        "Its content keeps clear of the bottom inset.",
    ];
    let mut children = vec![
        inflexible(readout(format!(
            "{SHEET_SENTENCE} {length} characters; the sheet never shows them."
        ))),
        gap(10.0),
    ];
    for line in bullets {
        children.push(inflexible(readout(format!("\u{2022} {line}"))));
        children.push(gap(4.0));
    }
    children.extend([
        gap(12.0),
        inflexible(button("Done", |_: &mut S| close_sheet()).style(ButtonStyle::Primary)),
        gap(8.0),
        inflexible(
            button("Clear API key", |_: &mut S| {
                api_key_sig().set(String::new());
                close_sheet();
            })
            .style(ButtonStyle::Secondary),
        ),
    ]);
    let content =
        safe_area(FlexView::new(Axis::Vertical, children).cross_axis(CrossAxisAlignment::Stretch))
            .top(false);
    bottom_sheet(content)
        .title("About these parts")
        .open(shown)
        .on_open_change(|_: &mut S, open: bool| {
            if !open {
                close_sheet();
            }
        })
}

/// The frust-drawn action bar: the inset readout line, then a primary and a
/// secondary full-width button, stacked; held above the bottom inset and the
/// keyboard by its safe area.
fn action_bar() -> impl View<S> {
    let theme = theme();
    let scheme = theme.scheme();
    let buttons = column()
        .child(SizedBox(None, Some(READOUT_LINE)))
        .push(gap(8.0))
        .child(
            button(BAR_PRIMARY, |s: &mut S| {
                push_toast(s.toasts, "Changes saved".to_string())
            })
            .style(ButtonStyle::Primary),
        )
        .push(gap(8.0))
        .child(
            button(BAR_SECONDARY, |s: &mut S| {
                notes_sig().set(String::new());
                push_toast(s.toasts, "Notes discarded".to_string());
            })
            .style(ButtonStyle::Secondary),
        )
        .cross_axis(CrossAxisAlignment::Stretch);
    InsetReadout {
        child: safe_area(anchor_probe(
            BAR_KEY,
            container(Padding(EdgeInsets::all(BAR_PAD), buttons))
                .fill(scheme.surface_container)
                .border(scheme.outline_variant, 1.0),
        ))
        .top(false)
        .keyboard(true),
    }
}

// ---------------------------------------------------------------------------
// InsetReadout — the live window insets, printed on the bar
// ---------------------------------------------------------------------------

/// The readout line for `bottom` padding and `keyboard` inset.
pub fn inset_line(bottom: f64, keyboard: f64) -> String {
    format!("window_insets(): bottom padding {bottom:.0} \u{b7} keyboard {keyboard:.0}")
}

/// Wraps the bar's safe area and prints, over the line the bar keeps free at
/// its top, the bottom padding and keyboard inset this wrapper sees: what the
/// safe area inside is about to apply, which it then consumes from the bar.
/// Read at layout, so an inset push re-prints it with no rebuild.
struct InsetReadout<V> {
    child: V,
}

/// The retained widget for an [`InsetReadout`].
struct InsetReadoutWidget {
    child: ChildPod,
    line: String,
    ink: Color,
    left: f64,
    layout: Option<TextLayout>,
}

impl<V: View<S>> View<S> for InsetReadout<V> {
    type Element = InsetReadoutWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> InsetReadoutWidget {
        InsetReadoutWidget {
            child: build_child(&self.child, ctx),
            line: String::new(),
            ink: Color::BLACK,
            left: 0.0,
            layout: None,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut InsetReadoutWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut InsetReadoutWidget, ctx: &mut BuildCtx<'_>) {
        teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl Widget for InsetReadoutWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let insets = ctx.window_insets();
        let line = inset_line(insets.view_padding.bottom, insets.view_insets.bottom);
        let ink = Theme::from_layout_ctx(ctx).map_or_else(
            || theme().scheme().on_surface_variant,
            |t| t.scheme().on_surface_variant,
        );
        self.left = insets.padding().left;
        if self.layout.is_none() || line != self.line || ink != self.ink {
            let width = bc.max().width - 2.0 * BAR_PAD - self.left;
            let width = (width.is_finite() && width > 0.0).then_some(width as f32);
            let style = TextStyle::new(READOUT_SIZE, ink);
            self.layout = Some(
                ctx.text_context::<TextContext>()
                    .layout(&line, &style, width),
            );
            self.line = line;
            self.ink = ink;
        }
        self.child.set_origin(Point::ZERO);
        self.child.layout_child(ctx, bc)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.child.paint_child(ctx, scene);
        if let Some(layout) = &self.layout {
            let origin = ctx.origin();
            let at = Point::new(origin.x + self.left + BAR_PAD, origin.y + BAR_PAD);
            for mut run in layout.to_scene_runs(at) {
                run.brush = Brush::Solid(self.ink);
                scene.draw_glyph_run(run);
            }
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let line = self.line.clone();
        ctx.push_node(Role::Label, |node| node.set_value(line));
        self.child.semantics_child(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        visitor(&self.child);
    }
}
