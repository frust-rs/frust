//! Overlays: the modal family (dialog, alert-dialog, sheet, drawer, command
//! dialog), each mounted the primary documented way — pushed as a
//! transparent navigator page through `overlay::show_*` from a trigger
//! button's `on_press`, never built from the render path itself. A `show_*`
//! call's `build` closure is an `impl Fn() -> AnyView<AppState>` the
//! navigator re-invokes on every rebuild while the page stays pushed, **not**
//! a value captured once at push time. Every trigger here except the command
//! palette hands that closure fully static content (labels, descriptions,
//! controller clones for its own pop callbacks), so re-invoking it is a
//! no-op in practice — a fresh, identical `AnyView` each pass. The command
//! dialog's search field is the one live-edited control: because the closure
//! never receives `&AppState` to read from directly, its builder instead
//! reads the current text from a shared cell owned by `State::command_query`
//! on every invocation (see `current_command_query`) — a `String` closed
//! over above the closure would freeze at whatever it held when the button
//! was pressed, fighting every keystroke back to that snapshot.
//!
//! Every dismissal here **animates out**: the modal host stages the exit,
//! reversing whatever entrance it played (a fade-zoom for the centered panels,
//! the edge slide for a sheet or drawer), and only pops the navigator page once
//! the ramp settles. Nothing on this page wires that up — `show_*` installs the
//! close hook itself.
//!
//! The navigator is this page's outermost view and the trigger list scrolls
//! inside its root page: a pushed modal page inherits the navigator's own
//! constraints, so those have to be the page slot's bounded ones.

use std::cell::RefCell;
use std::rc::Rc;

use frust::authoring::{DismissCause, DismissDecision};
use frust::{
    Column, Component, EdgeInsets, NavigatorController, Padding, PopResult, SizedBox, View, column,
    component, navigator, row, scroll_view, text,
};
use frust_shadcn::{
    ButtonVariant, DrawerSide, SheetSide, alert_dialog, alert_dialog_action, alert_dialog_cancel,
    alert_dialog_description, alert_dialog_footer, alert_dialog_header, alert_dialog_title, button,
    command, command_dialog, command_item, dialog, dialog_description, dialog_footer,
    dialog_header, dialog_title, drawer, drawer_description, drawer_footer, drawer_header,
    drawer_title, input, label, sheet, sheet_description, sheet_footer, sheet_header, sheet_title,
    show_alert_dialog, show_command_dialog, show_dialog, show_drawer, show_sheet, switch,
};

use crate::AppState;

/// The values the page's root view shows, which the page, its toggles and the
/// pushed dialogs all write.
#[derive(Clone)]
pub struct Live {
    pub last_result: String,
    /// The page-side Composer field, which holds focus before the draft
    /// dialog opens.
    pub composer: String,
    pub veto_on: bool,
    pub escape_first: bool,
    pub return_focus: bool,
    /// The last dismiss attempt, as the readout prints it.
    pub last_dismiss: String,
}

/// [`Live`] behind a shared cell. The navigator calls its root builder once and
/// never refreshes it, so the root page is a [`Component`] whose own state is
/// this handle and whose `build` re-reads it on every rebuild; the dialogs
/// (which write through `&mut AppState`) hold the same cell via
/// [`State::live`].
pub type Shared = Rc<RefCell<Live>>;

pub struct State {
    pub controller: NavigatorController<AppState>,
    /// The command palette's search text, held behind a shared cell (not a
    /// plain `String`) because the pushed dialog page's builder — an
    /// `impl Fn() -> AnyView<AppState>` the navigator re-invokes on every
    /// rebuild — never receives `&State` itself. Owning the cell here, in
    /// `State`, is what lets it survive: a cell created fresh inside `page`
    /// (which itself re-runs every rebuild) would reset to empty on the very
    /// next pass. Cleared when an item is selected and when the dialog is
    /// dismissed, so the next open starts blank.
    pub command_query: Rc<RefCell<String>>,
    /// The draft dialog's text, behind a shared cell for the same reason as
    /// `command_query`: the dialog builder never receives `&State`.
    pub draft: Rc<RefCell<String>>,
    /// What the root page shows: the toggles, the Composer, the readouts.
    pub live: Shared,
}

impl Default for State {
    fn default() -> Self {
        Self {
            controller: NavigatorController::new(),
            command_query: Rc::new(RefCell::new(String::new())),
            draft: Rc::new(RefCell::new(String::new())),
            live: Rc::new(RefCell::new(Live {
                last_result: "(nothing dismissed yet)".to_string(),
                composer: String::new(),
                veto_on: true,
                escape_first: false,
                return_focus: true,
                last_dismiss: "last: none yet".to_string(),
            })),
        }
    }
}

/// The command palette's live-read seam: the search text a freshly invoked
/// dialog builder should show, taken from the shared handle rather than a
/// value captured once when the button that opened it was pressed. Called
/// from inside the builder body on every invocation (never above it), so a
/// character typed since the last invocation — written back into the same
/// handle by `command`'s `on_query_change` — is visible on the very next one.
fn current_command_query(handle: &Rc<RefCell<String>>) -> String {
    handle.borrow().clone()
}

/// Empty the shared command-query handle. Both the item-select and the
/// dialog-dismiss paths call this, so re-opening the palette always starts
/// from a blank field rather than whatever was last typed.
fn clear_command_query(handle: &Rc<RefCell<String>>) {
    handle.borrow_mut().clear();
}

fn gap<S: 'static>() -> impl View<S> {
    SizedBox(None, Some(12.0))
}

fn hgap<S: 'static>() -> impl View<S> {
    SizedBox(Some(8.0), None)
}

/// Record `result` (via `PopResult::take::<&str>`-style tagging) as the last
/// overlay outcome, so a person driving the desktop gate can see the
/// callback actually ran.
fn record(label: &'static str) -> impl Fn(&mut AppState, PopResult) {
    move |s: &mut AppState, result: PopResult| {
        let confirmed = result.take::<bool>();
        s.overlays.live.borrow_mut().last_result = format!("{label}: {confirmed:?}");
    }
}

/// The draft dialog's veto: keep it open while the draft has text, and only
/// when the page's veto toggle was on as the dialog was built.
fn draft_decision(veto_on: bool, draft: &str) -> DismissDecision {
    if veto_on && !draft.is_empty() {
        DismissDecision::Keep
    } else {
        DismissDecision::Dismiss
    }
}

/// The readout line for one dismiss attempt, e.g. `last: Backdrop, kept`.
fn dismiss_readout(cause: DismissCause, decision: DismissDecision) -> String {
    let outcome = match decision {
        DismissDecision::Keep => "kept",
        _ => "dismissed",
    };
    format!("last: {cause:?}, {outcome}")
}

/// A labelled toggle: the switch, named for assistive tech, and its text.
fn toggle<S: 'static>(
    text_label: &'static str,
    checked: bool,
    on_change: impl Fn(&mut S, bool) + 'static,
) -> impl View<S> {
    row()
        .child(switch(checked, on_change).label(text_label))
        .child(hgap())
        .child(text(text_label).size(14.0))
}

/// The draft dialog section: a Composer field and an `Open dialog` button on
/// the page, three toggles read when the dialog is built, and a readout of
/// the last dismiss attempt.
fn draft_section(
    controller: &NavigatorController<AppState>,
    draft: &Rc<RefCell<String>>,
    state: &Live,
) -> impl View<Shared> {
    let controller = controller.clone();
    let draft = draft.clone();
    column()
        .child(text("Draft dialog").size(16.0))
        .child(SizedBox(None, Some(8.0)))
        .child(crate::nav::caption(
            "Type in Composer, Tab to the button and press Enter, then type a \
             draft. With the veto on, Escape, the scrim and a back press keep \
             the dialog while the draft has text; Discard always closes it. \
             The toggles are read when the dialog is built.",
        ))
        .child(SizedBox(None, Some(8.0)))
        .child(toggle(
            "Veto while draft is non-empty",
            state.veto_on,
            |s: &mut Shared, on| s.borrow_mut().veto_on = on,
        ))
        .child(SizedBox(None, Some(6.0)))
        .child(toggle(
            "Escape leaves the field first",
            state.escape_first,
            |s: &mut Shared, on| s.borrow_mut().escape_first = on,
        ))
        .child(SizedBox(None, Some(6.0)))
        .child(toggle(
            "Return focus on close",
            state.return_focus,
            |s: &mut Shared, on| s.borrow_mut().return_focus = on,
        ))
        .child(gap())
        .child(label("Composer"))
        .child(SizedBox(None, Some(6.0)))
        .child(
            row()
                .child(SizedBox(Some(260.0), None).child(input(
                    state.composer.clone(),
                    |s: &mut Shared, v: String| s.borrow_mut().composer = v,
                )))
                .child(hgap())
                .child(button("Open dialog", move |s: &mut Shared| {
                    let (veto_on, escape_first, return_focus) = {
                        let live = s.borrow();
                        (live.veto_on, live.escape_first, live.return_focus)
                    };
                    let read_handle = draft.clone();
                    let discard_ctrl = controller.clone();
                    show_dialog(
                        &controller,
                        move || {
                            let discard_ctrl = discard_ctrl.clone();
                            let draft = read_handle.borrow().clone();
                            dialog((
                                dialog_header(vec![
                                    dialog_title("Draft"),
                                    dialog_description("Escape keeps this open while it has text."),
                                ]),
                                label("Draft"),
                                input(draft, |s: &mut AppState, v: String| {
                                    *s.overlays.draft.borrow_mut() = v;
                                }),
                                dialog_footer(vec![
                                    button("Discard", move |s: &mut AppState| {
                                        s.overlays.draft.borrow_mut().clear();
                                        discard_ctrl.pop_with_result(PopResult::of(true));
                                    })
                                    .variant(ButtonVariant::Outline),
                                ]),
                            ))
                            .on_dismiss_request(move |s: &mut AppState, cause| {
                                let decision = draft_decision(veto_on, &s.overlays.draft.borrow());
                                s.overlays.live.borrow_mut().last_dismiss =
                                    dismiss_readout(cause, decision);
                                decision
                            })
                            .escape_leaves_field_first(escape_first)
                            .return_focus(return_focus)
                        },
                        record("draft_dialog"),
                    );
                })),
        )
        .child(SizedBox(None, Some(8.0)))
        .child(crate::nav::caption(state.last_dismiss.clone()))
}

/// A trigger that pushes a sheet pinned to `side`.
fn sheet_trigger(
    label: &'static str,
    controller: &NavigatorController<AppState>,
    side: SheetSide,
) -> impl View<Shared> {
    let controller = controller.clone();
    button(label, move |_: &mut Shared| {
        show_sheet(
            &controller,
            move || {
                sheet(vec![
                    sheet_header(vec![
                        sheet_title(format!("{label} sheet")),
                        sheet_description(
                            "Dismiss it and watch the panel slide back out the \
                                 edge it came from before the page pops.",
                        ),
                    ]),
                    sheet_footer(vec![text("Escape, the scrim, or the X.")]),
                ])
                .side(side)
            },
            record("sheet"),
        );
    })
    .variant(ButtonVariant::Outline)
}

/// A trigger that pushes a drawer pinned to `side`.
fn drawer_trigger(
    label: &'static str,
    controller: &NavigatorController<AppState>,
    side: DrawerSide,
) -> impl View<Shared> {
    let controller = controller.clone();
    button(label, move |_: &mut Shared| {
        show_drawer(
            &controller,
            move || {
                drawer(
                    side,
                    vec![
                        drawer_header(vec![
                            drawer_title(format!("{label} drawer")),
                            drawer_description(
                                "Drag the panel toward its edge: past the halfway \
                                     point (or with a flick) it keeps going and closes; \
                                     short of it, it springs back open.",
                            ),
                        ]),
                        drawer_footer(vec![text(
                            "Only a bottom drawer draws the handle \u{2014} every \
                                 side drags.",
                        )]),
                    ],
                )
            },
            record("drawer"),
        );
    })
    .variant(ButtonVariant::Outline)
}

pub fn page(state: &mut State) -> impl View<AppState> + use<> {
    let controller = state.controller.clone();
    let command_query = state.command_query.clone();
    let draft = state.draft.clone();
    let live = state.live.clone();
    let root_controller = controller.clone();
    navigator(&controller, move || {
        component(OverlaysPage {
            controller: root_controller.clone(),
            command_query: command_query.clone(),
            draft: draft.clone(),
            live: live.clone(),
        })
    })
}

/// The root page: every trigger and the draft section, as a [`Component`] over
/// the shared [`Live`] cell so each rebuild reads current values.
struct OverlaysPage {
    controller: NavigatorController<AppState>,
    command_query: Rc<RefCell<String>>,
    draft: Rc<RefCell<String>>,
    live: Shared,
}

impl Component for OverlaysPage {
    type State = Shared;

    fn init(&self) -> Shared {
        self.live.clone()
    }

    fn build(&self, live: &mut Shared) -> impl View<Shared> {
        let root_controller = self.controller.clone();
        let dialog_ctrl = root_controller.clone();
        let alert_ctrl = root_controller.clone();
        let command_ctrl = root_controller.clone();
        let scroll_sheet_ctrl = root_controller.clone();
        let bare_sheet_ctrl = root_controller.clone();
        let snap_ctrl = root_controller.clone();
        let command_query = self.command_query.clone();
        let snapshot = live.borrow().clone();
        let last_result = snapshot.last_result.clone();

        // The scroll slot is *inside* the navigator's root page, never around
        // the navigator: a pushed modal page is laid out under the navigator's
        // own constraints, and a scroll view's infinite max height would
        // collapse every panel it hosts to nothing.
        scroll_view(Padding(
            EdgeInsets::all(24.0),
            column()
                .child(row().child(text("Overlays").size(24.0)))
                .child(SizedBox(None, Some(16.0)))
                .child(text(format!("Last result: {last_result}")).size(14.0))
                .child(SizedBox(None, Some(8.0)))
                .child(crate::nav::caption(
                    "Watch every dismissal, not just every opening: the panel plays its \
                 entrance in reverse (fade + zoom for the centered ones, the edge \
                 slide for sheets and drawers) and the scrim fades down with it \
                 before the navigator page pops. Under reduced motion it closes \
                 outright instead.",
                ))
                .child(gap())
                // --- The centered family ---
                .child(text("Dialogs").size(16.0))
                .child(SizedBox(None, Some(8.0)))
                .child(
                    row()
                        .child(button("Open Dialog", move |_: &mut Shared| {
                            let cancel_ctrl = dialog_ctrl.clone();
                            show_dialog(
                                &dialog_ctrl,
                                move || {
                                    let cancel_ctrl = cancel_ctrl.clone();
                                    dialog(vec![
                                        dialog_header(vec![
                                            dialog_title("Delete project?"),
                                            dialog_description("This action cannot be undone."),
                                        ]),
                                        dialog_footer(vec![
                                            button("Cancel", move |_: &mut AppState| {
                                                cancel_ctrl.pop()
                                            })
                                            .variant(ButtonVariant::Outline),
                                        ]),
                                    ])
                                },
                                record("dialog"),
                            );
                        }))
                        .child(hgap())
                        .child(button("Open Alert Dialog", move |_: &mut Shared| {
                            let action_ctrl = alert_ctrl.clone();
                            let cancel_ctrl = alert_ctrl.clone();
                            show_alert_dialog(
                                &alert_ctrl,
                                move || {
                                    let action_ctrl = action_ctrl.clone();
                                    let cancel_ctrl = cancel_ctrl.clone();
                                    alert_dialog(vec![
                                        alert_dialog_header(vec![
                                            alert_dialog_title("Are you absolutely sure?"),
                                            alert_dialog_description(
                                                "This will permanently delete the selected item.",
                                            ),
                                        ]),
                                        alert_dialog_footer(vec![
                                            alert_dialog_cancel(
                                                button("Cancel", move |_: &mut AppState| {
                                                    cancel_ctrl
                                                        .pop_with_result(PopResult::of(false));
                                                })
                                                .variant(ButtonVariant::Outline),
                                            ),
                                            alert_dialog_action(
                                                button("Continue", move |_: &mut AppState| {
                                                    action_ctrl
                                                        .pop_with_result(PopResult::of(true));
                                                })
                                                .variant(ButtonVariant::Destructive),
                                            ),
                                        ]),
                                    ])
                                },
                                record("alert_dialog"),
                            );
                        }))
                        .child(hgap())
                        .child(button("Open Command Palette", move |_: &mut Shared| {
                            let select_ctrl = command_ctrl.clone();
                            let read_handle = command_query.clone();
                            show_command_dialog(
                                &command_ctrl,
                                move || {
                                    let select_ctrl = select_ctrl.clone();
                                    // The live read (see `current_command_query`'s own
                                    // doc): the navigator re-invokes this whole
                                    // closure on every rebuild while the palette is
                                    // pushed, so re-reading the handle here (rather
                                    // than closing over a `String` computed once,
                                    // above this closure) is what keeps typed text
                                    // from being fought back to empty every frame.
                                    let query = current_command_query(&read_handle);
                                    command_dialog(command(
                                        vec![
                                            command_item("Calendar").group("Suggestions"),
                                            command_item("Search Emoji").group("Suggestions"),
                                            command_item("Profile")
                                                .group("Settings")
                                                .shortcut("\u{2318}P"),
                                            command_item("Billing")
                                                .group("Settings")
                                                .shortcut("\u{2318}B")
                                                .disabled(true),
                                        ],
                                        query,
                                        |s: &mut AppState, text: String| {
                                            // Written through `&mut AppState` (the
                                            // handle lives at `s.overlays.command_query`,
                                            // not a detached clone), so the edit lands
                                            // on the same cell the next builder
                                            // invocation reads — see `State::command_query`'s
                                            // own doc for why the cell has to live there.
                                            *s.overlays.command_query.borrow_mut() = text;
                                        },
                                        move |s: &mut AppState, index: usize| {
                                            s.overlays.live.borrow_mut().last_result =
                                                format!("command: selected index {index}");
                                            clear_command_query(&s.overlays.command_query);
                                            select_ctrl.pop();
                                        },
                                    ))
                                },
                                |s: &mut AppState, result: PopResult| {
                                    // Covers the scrim/Escape/close-X dismissal path —
                                    // `on_select` above already clears for a
                                    // selection, and this same callback also runs
                                    // when a selection's own `pop()` resolves, so the
                                    // second clear there is a harmless no-op repeat.
                                    clear_command_query(&s.overlays.command_query);
                                    record("command_dialog")(s, result);
                                },
                            );
                        })),
                )
                .child(gap())
                .child(frust_shadcn::separator())
                .child(gap())
                // --- Sheets: four sides plus two content variants ---
                .child(text("Sheets").size(16.0))
                .child(SizedBox(None, Some(8.0)))
                .child(crate::nav::caption(
                    "A sheet is dialog-family, so it does NOT drag: it is dismissed by \
                 the scrim, Escape or its close X, and only then slides out.",
                ))
                .child(SizedBox(None, Some(8.0)))
                .child(
                    row()
                        .child(sheet_trigger("Right", &root_controller, SheetSide::Right))
                        .child(hgap())
                        .child(sheet_trigger("Left", &root_controller, SheetSide::Left))
                        .child(hgap())
                        .child(sheet_trigger("Top", &root_controller, SheetSide::Top))
                        .child(hgap())
                        .child(sheet_trigger("Bottom", &root_controller, SheetSide::Bottom)),
                )
                .child(SizedBox(None, Some(8.0)))
                .child(
                    row()
                        .child(button(
                            "Sheet with scrolling content",
                            move |_: &mut Shared| {
                                show_sheet(
                                    &scroll_sheet_ctrl,
                                    || {
                                        sheet((
                                            sheet_header(vec![
                                                sheet_title("Long content"),
                                                sheet_description(
                                                    "The panel keeps its size; the body scrolls.",
                                                ),
                                            ]),
                                            Padding(
                                                EdgeInsets::all(16.0),
                                                frust::SizedBox::<AppState>(None, Some(320.0))
                                                    .child(scroll_view(Column(
                                                        (1..=40)
                                                            .map(|i| {
                                                                text(format!("Line {i}")).size(13.0)
                                                            })
                                                            .collect::<Vec<_>>(),
                                                    ))),
                                            ),
                                        ))
                                    },
                                    record("sheet_scroll"),
                                );
                            },
                        ))
                        .child(hgap())
                        .child(button(
                            "Sheet without a close button",
                            move |_: &mut Shared| {
                                show_sheet(
                                    &bare_sheet_ctrl,
                                    || {
                                        sheet(vec![
                                    sheet_header(vec![
                                        sheet_title("No X in the corner"),
                                        sheet_description(
                                            "close_button(false) \u{2014} the scrim and Escape \
                                         are the only ways out.",
                                        ),
                                    ]),
                                    sheet_footer(vec![text("Press Escape.")]),
                                ])
                                .close_button(false)
                                    },
                                    record("sheet_bare"),
                                );
                            },
                        )),
                )
                .child(gap())
                .child(frust_shadcn::separator())
                .child(gap())
                // --- Drawers: four directions, drag-to-close, snap points ---
                .child(text("Drawers").size(16.0))
                .child(SizedBox(None, Some(8.0)))
                .child(crate::nav::caption(
                    "A drawer drags. Press the panel (the handle on a bottom drawer, or \
                 anywhere the content does not take the press) and pull it toward its \
                 own edge: the panel follows the pointer and the scrim fades with it. \
                 Release past the halfway point, or flick it, and the exit ramp \
                 continues from wherever the drag left it; release short of it and it \
                 springs back. Catching a closing drawer cancels its dismissal.",
                ))
                .child(SizedBox(None, Some(8.0)))
                .child(
                    row()
                        .child(drawer_trigger(
                            "Bottom",
                            &root_controller,
                            DrawerSide::Bottom,
                        ))
                        .child(hgap())
                        .child(drawer_trigger("Top", &root_controller, DrawerSide::Top))
                        .child(hgap())
                        .child(drawer_trigger("Left", &root_controller, DrawerSide::Left))
                        .child(hgap())
                        .child(drawer_trigger("Right", &root_controller, DrawerSide::Right)),
                )
                .child(SizedBox(None, Some(8.0)))
                .child(row().child(button(
                    "Drawer with snap points (40% / 100%)",
                    move |_: &mut Shared| {
                        show_drawer(
                            &snap_ctrl,
                            || {
                                drawer(
                                    DrawerSide::Bottom,
                                    vec![
                                        drawer_header(vec![
                                            drawer_title("Snap points"),
                                            drawer_description(
                                                "It opens at the first point (40% of its \
                                             extent). Drag up to fill it, drag down to \
                                             come back \u{2014} a release snaps to \
                                             whichever resting point is nearest, and \
                                             closed counts as one of them.",
                                            ),
                                        ]),
                                        drawer_footer(vec![text(
                                            "The scrim rides the open fraction, so a \
                                         part-open drawer sits under a lighter scrim.",
                                        )]),
                                    ],
                                )
                                .snap_points(&[0.4, 1.0])
                            },
                            record("drawer_snap"),
                        );
                    },
                )))
                .child(gap())
                .child(frust_shadcn::separator())
                .child(gap())
                .child(draft_section(&root_controller, &self.draft, &snapshot))
                .child(SizedBox(None, Some(24.0))),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // `CommandView`'s own `query` field is private to `frust_shadcn`, so these
    // assert on the shared handle directly rather than on a built view — the
    // same handle `current_command_query`/`clear_command_query` operate on in
    // `page`, exercised here without needing a live window or event loop.

    #[test]
    fn the_read_after_a_write_sees_the_new_value_not_a_frozen_one() {
        // Two clones of one handle, mirroring the shape in `page`: one held by
        // the button's captured `read_handle`, one reachable through
        // `AppState` (`on_query_change`'s `s.overlays.command_query`).
        let owned_by_state = Rc::new(RefCell::new(String::new()));
        let read_handle = owned_by_state.clone();

        assert_eq!(current_command_query(&read_handle), "");

        // The write `on_query_change` performs, through the *other* clone —
        // a captured `String` snapshot could never observe this from the
        // first clone; a shared cell does.
        *owned_by_state.borrow_mut() = "sea".to_string();
        assert_eq!(
            current_command_query(&read_handle),
            "sea",
            "a live read through one clone must see a write made through another"
        );

        *owned_by_state.borrow_mut() = "search".to_string();
        assert_eq!(
            current_command_query(&read_handle),
            "search",
            "a second write must be visible to a second read, not just the first"
        );
    }

    #[test]
    fn clearing_the_handle_empties_the_next_read() {
        let handle = Rc::new(RefCell::new("query text".to_string()));
        assert_eq!(current_command_query(&handle), "query text");

        clear_command_query(&handle);
        assert_eq!(
            current_command_query(&handle),
            "",
            "both the select and the dismiss paths clear through this helper, \
             so re-opening the palette must read empty"
        );
    }

    #[test]
    fn the_draft_veto_keeps_only_a_non_empty_draft_with_the_toggle_on() {
        assert_eq!(draft_decision(true, "hi"), DismissDecision::Keep);
        assert_eq!(draft_decision(true, ""), DismissDecision::Dismiss);
        assert_eq!(draft_decision(false, "hi"), DismissDecision::Dismiss);
    }

    #[test]
    fn the_readout_names_the_cause_and_the_decision() {
        assert_eq!(
            dismiss_readout(DismissCause::Backdrop, DismissDecision::Keep),
            "last: Backdrop, kept"
        );
    }

    #[test]
    fn the_toggles_default_to_veto_on_escape_first_off_return_on() {
        let state = State::default();
        let live = state.live.borrow();
        assert!(live.veto_on && !live.escape_first && live.return_focus);
    }

    #[test]
    fn state_default_starts_with_an_empty_shared_query() {
        let state = State::default();
        assert_eq!(current_command_query(&state.command_query), "");
    }

    // The live-page tests: the real `page` over the real `AppState`, in a
    // tester, with no page revisit between a change and its check.

    use std::time::Duration;

    use frust::accesskit::Toggled;
    use frust::authoring::{ImeEvent, InputEvent, Role, Size};
    use frust::testing::{Tester, find};

    /// Tall enough that the whole page, draft section included, is on screen.
    const PAGE: Size = Size::new(900.0, 2400.0);

    fn page_tester() -> Tester<AppState, impl View<AppState>> {
        Tester::new(
            AppState::default(),
            |s: &mut AppState| page(&mut s.overlays),
            PAGE,
        )
    }

    fn run(tester: &mut Tester<AppState, impl View<AppState>>) {
        for _ in 0..40 {
            tester.pump(Duration::from_millis(16));
        }
    }

    fn toggled(tester: &Tester<AppState, impl View<AppState>>, name: &str) -> Option<Toggled> {
        let found = tester.get_semantics(&find::label(Role::Switch, name));
        let update = tester.semantics();
        let node = update
            .nodes
            .iter()
            .find(|(id, _)| Some(*id) == found.node)
            .map(|(_, n)| n)
            .expect("the switch node is in the tree");
        node.toggled()
    }

    fn flips(name: &str, before: Toggled, after: Toggled) {
        let mut tester = page_tester();
        assert_eq!(toggled(&tester, name), Some(before));
        tester.tap(find::label(Role::Switch, name));
        run(&mut tester);
        assert_eq!(
            toggled(&tester, name),
            Some(after),
            "the switch must show the flipped value without a page revisit"
        );
    }

    #[test]
    fn tapping_return_focus_flips_its_switch() {
        flips("Return focus on close", Toggled::True, Toggled::False);
    }

    #[test]
    fn tapping_the_veto_switch_flips_it() {
        flips(
            "Veto while draft is non-empty",
            Toggled::True,
            Toggled::False,
        );
    }

    #[test]
    fn tapping_escape_first_flips_its_switch() {
        flips(
            "Escape leaves the field first",
            Toggled::False,
            Toggled::True,
        );
    }

    #[test]
    fn a_kept_dismiss_attempt_updates_the_readout() {
        let mut tester = page_tester();
        assert!(tester.texts().iter().any(|t| t == "last: none yet"));

        tester.tap(find::label(Role::Button, "Open dialog"));
        run(&mut tester);
        // Text in the shared draft cell, so the veto has something to keep.
        tester
            .state_mut()
            .overlays
            .draft
            .borrow_mut()
            .push_str("hi");
        run(&mut tester);
        tester.key("Escape");
        run(&mut tester);
        assert!(
            tester.find(&find::label(Role::Button, "Discard")).len() == 1,
            "the veto kept the dialog open"
        );
        // Close it (Discard leaves the readout alone) so the page's own
        // text is the tree again.
        tester.tap(find::label(Role::Button, "Discard"));
        run(&mut tester);

        assert!(
            tester.texts().iter().any(|t| t == "last: Escape, kept"),
            "the readout on the page must show the new attempt: {:?}",
            tester.texts()
        );
    }

    #[test]
    fn text_typed_into_the_composer_is_the_fields_value() {
        let mut tester = page_tester();
        tester.tap(find::role(Role::TextInput));
        run(&mut tester);
        tester.send(&InputEvent::Ime(ImeEvent::Commit("hello".to_string())));
        run(&mut tester);
        assert_eq!(tester.state().overlays.live.borrow().composer, "hello");
        assert!(
            tester
                .find(&find::role(Role::TextInput))
                .iter()
                .any(|m| m.text.as_deref() == Some("hello")),
            "the field must show what was typed: {:?}",
            tester.texts()
        );
    }

    #[test]
    fn the_last_result_line_follows_a_dialog_result() {
        let mut tester = page_tester();
        tester.tap(find::label(Role::Button, "Open dialog"));
        run(&mut tester);
        tester.tap(find::label(Role::Button, "Discard"));
        run(&mut tester);
        assert_eq!(
            tester.state().overlays.live.borrow().last_result,
            "draft_dialog: Some(true)"
        );
        assert!(
            tester
                .texts()
                .iter()
                .any(|t| t == "Last result: draft_dialog: Some(true)"),
            "{:?}",
            tester.texts()
        );
    }
}
