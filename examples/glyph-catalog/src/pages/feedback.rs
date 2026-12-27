//! Feedback section — status/feedback widgets from the `frust_glyph`
//! catalog: badges, count pills and status dots, removable tags, alerts (and
//! one with an action and a close mark), status bars (one segment opens a
//! popover), toast triggers (string and typed), and the three
//! loader/placeholder shapes.
//!
//! # Page-local state
//!
//! This page's file-scope contract is `src/pages/feedback.rs`
//! only — `CatalogState` (owned by `src/lib.rs`'s scaffold) can't grow
//! a tags field for this page's removable-tags demo. Instead the whole page
//! body is a nested [`frust::component`] with its **own** retained local
//! state (the tags `Vec` signal), mirroring `examples/huddle`'s
//! `ui::toast::ToastOverlay` shape: a small `Component` capturing just the
//! outer handle it needs (here, `CatalogState::toasts`, so a toast button can
//! append to the same [`glyph::toast_host`] queue the shell mounts) and
//! owning everything else itself. See `docs/ARCHITECTURE.md`'s Component
//! state boundary.
//!
//! # Toast variant caveat
//!
//! [`glyph::toast_host`]'s v1 contract (`plugins/glyph/src/
//! toast.rs`) takes a plain `Vec<String>` queue and always plays each entry
//! as a [`glyph::ToastVariant::Plain`] toast — there is no way to thread a
//! variant through the shared string queue today. The five buttons below
//! still push a distinctly-worded message per [`glyph::ToastVariant`] (so the
//! FIFO/one-at-a-time/auto-dismiss behavior is visible for each trigger), but
//! every one renders with the same accent-colored dot — a documented
//! framework-API gap, not a bug in this page.
//!
//! The typed toasts below do carry a variant: they go through the shell's
//! second host, [`glyph::toast_host_with`], fed by
//! [`CatalogState::typed_toasts`] (the page captures that list and
//! [`CatalogState::toast_note`], where an action press is recorded).

use frust::{
    Axis, ButtonStyle, Component, CrossAxisAlignment, EdgeInsets, FlexChild, FlexView, Get,
    GetUntracked, NavigatorController, Padding, PopResult, RwSignal, Set, SizedBox, StatusPalette,
    Theme, Update, View, button, column, component, keyed, row, text, use_context,
};
// Re-anchored onto `frust_glyph` under the old `glyph` local name (this
// file's own dense `glyph::` call-site prefix predates the plugin split) —
// keeps every call site below unchanged.
use frust_glyph as glyph;

use crate::{CatalogState, TypedToast};

/// See the page-fn contract in [`crate::pages`]. Hands the shared toast queues
/// into a nested [`FeedbackPage`] component that owns everything else locally
/// (see the [module docs](self)).
pub fn page(state: &CatalogState) -> impl View<CatalogState> {
    component(FeedbackPage {
        toasts: state.toasts,
        typed_toasts: state.typed_toasts,
        toast_note: state.toast_note,
        toast_seq: state.toast_seq,
        nav: state.nav.clone(),
    })
}

/// Config for the nested feedback-demo component (see the [module docs](self)).
struct FeedbackPage {
    /// The shell's shared toast queue ([`CatalogState::toasts`]), captured so
    /// this page's toast buttons append to the one [`glyph::toast_host`] the
    /// shell mounts.
    toasts: RwSignal<Vec<String>>,
    /// The shell's typed toast list ([`CatalogState::typed_toasts`]).
    typed_toasts: RwSignal<Vec<TypedToast>>,
    /// The last typed-toast action ([`CatalogState::toast_note`]).
    toast_note: RwSignal<String>,
    /// The shell's typed toast id counter ([`CatalogState::toast_seq`]), so
    /// ids stay unique when this page is remounted.
    toast_seq: RwSignal<u32>,
    /// The app navigator, so a status segment's popover opens over the page.
    nav: NavigatorController<CatalogState>,
}

/// Retained local state: the captured toast handles plus the page-local
/// demo state (the removable tags, the action alert, the toast counter).
struct FeedbackState {
    toasts: RwSignal<Vec<String>>,
    typed_toasts: RwSignal<Vec<TypedToast>>,
    toast_note: RwSignal<String>,
    /// Numbers each typed toast ([`CatalogState::toast_seq`]).
    toast_seq: RwSignal<u32>,
    tags: RwSignal<Vec<String>>,
    /// Whether the action alert is showing (its close mark hides it).
    alert_shown: RwSignal<bool>,
    /// What the action alert's Renew button last did.
    alert_note: RwSignal<String>,
}

impl Component for FeedbackPage {
    type State = FeedbackState;

    fn init(&self) -> FeedbackState {
        FeedbackState {
            toasts: self.toasts,
            typed_toasts: self.typed_toasts,
            toast_note: self.toast_note,
            alert_shown: RwSignal::new(true),
            alert_note: RwSignal::new(String::new()),
            toast_seq: self.toast_seq,
            tags: RwSignal::new(vec![
                "rust".to_string(),
                "gpu".to_string(),
                "reactive".to_string(),
            ]),
        }
    }

    fn build(&self, state: &mut FeedbackState) -> impl View<FeedbackState> {
        let theme = use_context::<Theme>().unwrap_or_else(glyph::baseline);
        // The usage bars' fill: the theme's own below 75%, warning from there,
        // error from 90%.
        let usage_fill = |value: f64| match value {
            v if v >= 0.9 => Some(theme.scheme().error),
            v if v >= 0.75 => theme
                .extension::<StatusPalette>()
                .map(|p| p.colors(theme.brightness).warning),
            _ => None,
        };
        let nav = self.nav.clone();
        let column = column()
            .child(section_title("Badges"))
            .child(v_gap(10.0))
            .child(badges_row())
            .child(v_gap(28.0))
            .child(section_title("Count pills and status dots"))
            .child(v_gap(10.0))
            .child(pills_and_dots())
            .child(v_gap(28.0))
            .child(section_title("Tags"))
            .child(v_gap(10.0))
            .child(tags_row(state))
            .child(v_gap(10.0))
            .child(slot_tags_row())
            .child(v_gap(28.0))
            .child(section_title("Alerts"))
            .child(v_gap(10.0))
            .child(alerts_column())
            .child(v_gap(8.0))
            .child(action_alert(state))
            .child(v_gap(28.0))
            .child(section_title("Status bar"))
            .child(v_gap(10.0))
            .child(status_bar_demo())
            .child(v_gap(10.0))
            .child(glyph::glyph_status_bar(vec![
                glyph::status_segment("3 problems")
                    .leading(glyph::status_dot(glyph::BadgeVariant::Warning).size(6.0))
                    .on_press_at(move |_: &mut FeedbackState, segment| {
                        glyph::show_glyph_popover(
                            &nav,
                            move || {
                                glyph::glyph_popover(
                                    segment,
                                    column()
                                        .child(text("2 warnings in src/lib.rs").size(12.0))
                                        .child(v_gap(4.0))
                                        .child(text("1 warning in build.rs").size(12.0)),
                                )
                                .max_width(240.0)
                                .semantics_label("Problems popover")
                            },
                            |_: &mut CatalogState, _: PopResult| {},
                        );
                    }),
                glyph::status_segment("press it for a popover").muted(true),
            ]))
            .child(v_gap(28.0))
            .child(section_title("Toasts"))
            .child(v_gap(10.0))
            .child(toasts_row(state))
            .child(v_gap(16.0))
            .child(typed_toasts_row(state))
            .child(v_gap(28.0))
            .child(section_title("Loaders"))
            .child(v_gap(10.0))
            .child(loaders_column())
            .child(v_gap(20.0))
            .child(text("Progress fill by threshold (75%, 90%)").size(12.0))
            .child(v_gap(6.0))
            .child(glyph::progress(0.8).fill_color(usage_fill(0.8)))
            .child(v_gap(8.0))
            .child(glyph::progress(0.95).fill_color(usage_fill(0.95)))
            .cross_axis(CrossAxisAlignment::Start);

        Padding(EdgeInsets::all(16.0), column)
    }
}

/// A section heading label (15px, themed `on_surface` — no hardcoded color).
fn section_title<State: 'static>(label: &str) -> impl View<State> {
    text(label.to_string()).size(15.0)
}

/// A vertical spacer of `height` logical px.
fn v_gap<State: 'static>(height: f64) -> impl View<State> {
    SizedBox(None, Some(height))
}

/// A horizontal spacer of `width` logical px.
fn h_gap<State: 'static>(width: f64) -> impl View<State> {
    SizedBox(Some(width), None)
}

// ---------------------------------------------------------------------
// Badges — Success/Warning/Error (dotted), Neutral, Accent.
// ---------------------------------------------------------------------

fn badges_row<State: 'static>() -> impl View<State> {
    row()
        .child(glyph::badge("connected", glyph::BadgeVariant::Success).dot(true))
        .child(h_gap(8.0))
        .child(glyph::badge("degraded", glyph::BadgeVariant::Warning).dot(true))
        .child(h_gap(8.0))
        .child(glyph::badge("offline", glyph::BadgeVariant::Error).dot(true))
        .child(h_gap(8.0))
        .child(glyph::badge("active", glyph::BadgeVariant::Info))
        .child(h_gap(8.0))
        .child(glyph::badge("read-only", glyph::BadgeVariant::Neutral))
        .child(h_gap(8.0))
        .child(glyph::badge("v0.44.1", glyph::BadgeVariant::Accent))
}

// ---------------------------------------------------------------------
// Count pills and status dots — the compact marks badges do not cover.
// ---------------------------------------------------------------------

fn pills_and_dots<State: 'static>() -> impl View<State> {
    column()
        .child(
            row()
                .child(glyph::count_pill_n(3))
                .child(h_gap(8.0))
                .child(glyph::count_pill_n(128).max(99))
                .child(h_gap(8.0))
                .child(glyph::count_pill_n(7).variant(glyph::BadgeVariant::Error))
                .child(h_gap(8.0))
                .child(glyph::count_pill("new").variant(glyph::BadgeVariant::Accent))
                .child(h_gap(8.0))
                .child(glyph::count_pill_n(12).muted(true))
                .cross_axis(CrossAxisAlignment::Center),
        )
        .child(v_gap(12.0))
        .child(
            row()
                .child(glyph::status_dot(glyph::BadgeVariant::Success).label("online"))
                .child(h_gap(14.0))
                .child(
                    glyph::status_dot(glyph::BadgeVariant::Warning)
                        .halo(true)
                        .label("degraded"),
                )
                .child(h_gap(14.0))
                .child(
                    glyph::status_dot(glyph::BadgeVariant::Error)
                        .ring(true)
                        .label("offline"),
                )
                .child(h_gap(14.0))
                .child(
                    glyph::status_dot(glyph::BadgeVariant::Info)
                        .size(10.0)
                        .pulse(true)
                        .label("syncing"),
                )
                .cross_axis(CrossAxisAlignment::Center),
        )
        .child(v_gap(6.0))
        .child(text("128 caps at 99+; the info dot pulses unless motion is reduced.").size(11.0))
}

// ---------------------------------------------------------------------
// Tags — removable, backed by `FeedbackState::tags`.
// ---------------------------------------------------------------------

/// Renders the live `tags` list as a keyed row (each label is its own key —
/// unique per the demo's fixed starting set — so a removal reconciles by
/// identity rather than position, per `docs/CODE_STANDARDS.md`'s Interaction
/// Semantics "keyed lists" rule).
fn tags_row(state: &FeedbackState) -> impl View<FeedbackState> {
    let labels = state.tags.get();

    let children: Vec<FlexChild<FeedbackState>> = labels
        .iter()
        .map(|label| {
            let remove_label = label.clone();
            keyed(
                label.clone(),
                Padding(
                    EdgeInsets {
                        left: 0.0,
                        top: 0.0,
                        right: 8.0,
                        bottom: 0.0,
                    },
                    glyph::tag(label.clone()).on_remove(move |state: &mut FeedbackState| {
                        state.tags.update(|v| v.retain(|t| t != &remove_label));
                    }),
                ),
            )
        })
        .collect();

    FlexView::new(Axis::Horizontal, children)
}

/// Tags with the newer slots: a leading 16 px box, and a secondary dim label.
fn slot_tags_row<State: 'static>() -> impl View<State> {
    row()
        .child(glyph::tag("pixel-5").leading(SizedBox(Some(16.0), Some(16.0))))
        .child(h_gap(8.0))
        .child(glyph::tag("build").secondary("2m ago"))
        .child(h_gap(8.0))
        .child(
            glyph::tag("deploy")
                .leading(SizedBox(Some(16.0), Some(16.0)))
                .secondary("prod"),
        )
}

// ---------------------------------------------------------------------
// Alerts — all 4 variants; default icon glyphs already match the reference
// build exactly (i / ✓ / ! / ×, see `glyph::alert`'s `default_icon`).
// ---------------------------------------------------------------------

fn alerts_column<State: 'static>() -> impl View<State> {
    column()
        .child(glyph::alert(
            glyph::AlertVariant::Info,
            "Heads up",
            "A new workspace layout is available in settings.",
        ))
        .child(v_gap(8.0))
        .child(glyph::alert(
            glyph::AlertVariant::Success,
            "Saved",
            "Your changes have been saved.",
        ))
        .child(v_gap(8.0))
        .child(glyph::alert(
            glyph::AlertVariant::Warning,
            "Low disk space",
            "Free up space soon to avoid interruptions.",
        ))
        .child(v_gap(8.0))
        .child(glyph::alert(
            glyph::AlertVariant::Error,
            "Sync failed",
            "Check your connection and try again.",
        ))
}

/// `alert_with`: a warning carrying a Renew action and a close mark. The
/// close mark hides it (the app stops building it); a button brings it back.
fn action_alert(state: &FeedbackState) -> impl View<FeedbackState> {
    let note = state.alert_note.get();
    let shown = state.alert_shown.get();
    let mut col = column();
    if shown {
        col = col.child(
            glyph::alert_with(
                glyph::AlertVariant::Warning,
                "Certificate expires in 6 days",
                "Renew it before the gateway starts refusing connections.",
            )
            .action(
                button("Renew", |state: &mut FeedbackState| {
                    state.alert_note.set("Renewal requested.".to_string());
                })
                .style(ButtonStyle::Secondary)
                .small(),
            )
            .on_dismiss(|state: &mut FeedbackState| state.alert_shown.set(false)),
        );
    } else {
        col = col.child(
            button(
                "Show the action alert again",
                |state: &mut FeedbackState| {
                    state.alert_shown.set(true);
                    state.alert_note.set(String::new());
                },
            )
            .style(ButtonStyle::Ghost)
            .small(),
        );
    }
    col.child(v_gap(4.0)).child(
        text(if note.is_empty() {
            "The action moves below the body when the alert is narrower than 400 px.".to_string()
        } else {
            note
        })
        .size(11.0),
    )
}

// ---------------------------------------------------------------------
// Status bar — a filled mode segment, plain segments, trailing controls.
// ---------------------------------------------------------------------

fn status_bar_demo<State: 'static>() -> impl View<State> {
    glyph::glyph_status_bar(vec![
        glyph::status_segment::<State>("NORMAL").filled(glyph::BadgeVariant::Accent),
        glyph::status_segment("main")
            .leading(glyph::status_dot(glyph::BadgeVariant::Success).size(6.0))
            .priority(2),
        glyph::status_segment("src/lib.rs").muted(true).priority(1),
    ])
    .trailing(vec![
        glyph::status_segment("Ln 12, Col 4"),
        glyph::status_segment("UTF-8").muted(true).priority(1),
    ])
}

// ---------------------------------------------------------------------
// Toasts — one trigger button per `ToastVariant`, all through the shared
// `glyph::toast_host` queue (see the [module docs](self) caveat).
// ---------------------------------------------------------------------

fn toasts_row(state: &FeedbackState) -> impl View<FeedbackState> {
    let toasts = state.toasts;

    let trigger = move |message: &'static str| {
        move |_: &mut FeedbackState| {
            toasts.update(|queue| glyph::show(queue, message));
        }
    };

    column()
        .child(
            row()
                .child(button("Plain", trigger("Plain notification")))
                .child(h_gap(8.0))
                .child(button("Info", trigger("Info: sync started")))
                .child(h_gap(8.0))
                .child(button("Success", trigger("Success: export complete")))
                .child(h_gap(8.0))
                .child(button("Warning", trigger("Warning: approaching quota")))
                .child(h_gap(8.0))
                .child(button("Error", trigger("Error: upload failed")))
                .cross_axis(CrossAxisAlignment::Center),
        )
        .child(v_gap(8.0))
        .child(text("Toasts play one at a time (FIFO) and auto-dismiss after 2.4s.").size(11.0))
}

/// Typed toasts through the shell's `toast_host_with`: a timed one per press,
/// and a sticky one with two actions whose press is echoed below.
fn typed_toasts_row(state: &FeedbackState) -> impl View<FeedbackState> {
    let note = state.toast_note.get();
    let raise = |state: &mut FeedbackState, toast: TypedToast| {
        state.typed_toasts.update(|list| {
            list.retain(|t| t.id != toast.id);
            list.push(toast);
        });
    };
    column()
        .child(
            row()
                .child(button("Timed info", move |state: &mut FeedbackState| {
                    let n = state.toast_seq.get_untracked() + 1;
                    state.toast_seq.set(n);
                    let mut toast =
                        TypedToast::new(format!("feedback-{n}"), "Sync finished: 24 files");
                    toast.variant = glyph::ToastVariant::Info;
                    raise(state, toast);
                }))
                .child(h_gap(8.0))
                .child(button(
                    "Sticky with actions",
                    move |state: &mut FeedbackState| {
                        let n = state.toast_seq.get_untracked() + 1;
                        state.toast_seq.set(n);
                        raise(
                            state,
                            TypedToast {
                                id: format!("feedback-{n}"),
                                title: Some("Deploy waiting".to_string()),
                                message: "production · approve to continue".to_string(),
                                variant: glyph::ToastVariant::Warning,
                                sticky: true,
                                actions: vec!["Details".to_string()],
                                primary: Some("Approve".to_string()),
                            },
                        );
                    },
                ))
                .cross_axis(CrossAxisAlignment::Center),
        )
        .child(v_gap(8.0))
        .child(
            text(if note.is_empty() {
                "Typed toasts (toast_host_with) stack two deep at the bottom right.".to_string()
            } else {
                format!("Last toast action: {note}")
            })
            .size(11.0),
        )
}

// ---------------------------------------------------------------------
// Loaders — progress bar, skeleton block, dots loader.
// ---------------------------------------------------------------------

fn loaders_column<State: 'static>() -> impl View<State> {
    column()
        .child(text("Progress (65%)".to_string()).size(12.0))
        .child(v_gap(6.0))
        .child(glyph::progress(0.65))
        .child(v_gap(20.0))
        .child(text("Skeleton".to_string()).size(12.0))
        .child(v_gap(6.0))
        .child(glyph::skeleton(220.0, 16.0))
        .child(v_gap(20.0))
        .child(text("Dots loader".to_string()).size(12.0))
        .child(v_gap(6.0))
        .child(glyph::dots_loader())
}
