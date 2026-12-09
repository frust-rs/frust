//! Per-pod layout skipping, proven against the layout audit.
//!
//! A `RenderRoot` returns a clean pod's recorded size without calling its
//! `layout`, so a widget that changes what its layout reads without signalling
//! dirty (a rebuild `LAYOUT`, a paint `request_layout`, a consumed event) lays
//! out stale. `RenderRoot::set_layout_audit` catches exactly that: after the
//! skipping pass it runs a forced full pass and counts every pod whose geometry
//! differs. Every scenario below runs with the audit on and asserts it found
//! nothing; the harness also names the offending widget types, by replaying the
//! audit's two passes itself, so a regression points at its widget.
//!
//! Covered: the animated-height widgets `docs/REVIEW_FOCUS.md` names for this
//! crate — the accordion's reveal and the app bar's connection banner — plus
//! the staggered reveal and the tab strip (and an accordion whose header
//! carries leading, count and trailing slots; the `glyph_list_row` height does
//! not animate, so it has no entry), each under both motion settings and
//! through every open/close flip, the landing frames included. With the `chat`
//! feature, every chat component whose height follows its state too.
//!
//! The workbench components are covered the same way, each driven through the
//! state its layout reads: the rail (selection, badge, item count), tab chips
//! (chips closing, selection), key caps (chord parts), the count pill and
//! status dot (count, size), the section header (count, trailing slot), the
//! search field (value, clear button), the action alert (body, action), the
//! app bar's info banner with its action, the status bar (segments), the
//! docked panel (open and closed, Push and Overlay behind a scrim), the table
//! (rows, sort, selection), the stepper (value), the two-pane scaffold (list
//! and detail panes), the hover tooltip and the avatar's status and corner
//! badge. The modal-shaped ones are mounted bare, one at a time: the command
//! palette (items, highlight, preview, footer), the side sheet (body,
//! footer, side), the menu (shortcut items) and the typed toast host (cards
//! arriving and leaving).

use std::any::Any;
use std::collections::HashMap;

use frust::authoring::text::TextContext;
use frust::authoring::{AnyView, DiscardScene, PaintOutcome, PaintScene, WidgetId, any};
use frust::{SizedBox, Theme, column};
use frust_core::{FrameTime, RenderRoot};
use frust_glyph::{BannerVariant, accordion, app_bar, banner_spec, glyph_reveal, tabs};
use kurbo::{Point, Rect, Size};

// ---------------------------------------------------------------------------
// The audit harness.
// ---------------------------------------------------------------------------

/// One frame's interval, in nanoseconds (60 Hz).
const FRAME_NS: u64 = 16_666_667;

/// A pod's geometry as the audit compares it: origin relative to its parent,
/// and size.
type Geometry = HashMap<WidgetId, (&'static str, Point, Size)>;

fn geometry<S: 'static>(root: &RenderRoot<S, AnyView<S>>) -> Geometry {
    let nodes = root.inspect();
    let origins: HashMap<WidgetId, Point> =
        nodes.iter().map(|n| (n.id, n.bounds.origin())).collect();
    nodes
        .into_iter()
        .map(|n| {
            let parent = n
                .parent
                .and_then(|p| origins.get(&p).copied())
                .unwrap_or(Point::ZERO);
            let origin = Point::new(n.bounds.x0 - parent.x, n.bounds.y0 - parent.y);
            (n.id, (n.type_name, origin, n.bounds.size()))
        })
        .collect()
}

/// The app's view function, as the harness holds it.
type ViewFn<S> = Box<dyn FnMut(&mut S) -> AnyView<S>>;

/// A mounted view driven frame by frame with the layout audit on.
struct Audit<S: 'static> {
    root: RenderRoot<S, AnyView<S>>,
    view: ViewFn<S>,
    state: S,
    text: TextContext,
    window: Size,
    now: u64,
    /// `type_name` of every pod the replayed audit found stale.
    offenders: Vec<&'static str>,
}

impl<S: 'static> Audit<S> {
    fn new(state: S, theme: Theme, view: impl FnMut(&mut S) -> AnyView<S> + 'static) -> Self {
        let mut audit = Audit {
            root: RenderRoot::new(),
            view: Box::new(view),
            state,
            text: TextContext::new(),
            window: Size::new(400.0, 600.0),
            now: 0,
            offenders: Vec::new(),
        };
        audit.root.set_theme(Box::new(theme));
        audit
    }

    /// The audit's own two passes, replayed so the offenders can be named: the
    /// skipping pass with the audit off, a snapshot, then the audited layout —
    /// whose skipping pass now finds every pod clean, so it is exactly the
    /// forced pass — and a second snapshot to compare.
    fn layout(&mut self) {
        self.root.set_layout_audit(false);
        self.root
            .layout_with_text(self.window, &mut self.text as &mut dyn Any);
        let skipped = geometry(&self.root);
        self.root.set_layout_audit(true);
        self.root
            .layout_with_text(self.window, &mut self.text as &mut dyn Any);
        for (id, (name, origin, size)) in geometry(&self.root) {
            if let Some((_, was_origin, was_size)) = skipped.get(&id) {
                let moved = (origin - *was_origin).hypot() > 1e-3
                    || (size.width - was_size.width).abs() > 1e-3
                    || (size.height - was_size.height).abs() > 1e-3;
                if moved {
                    self.offenders.push(name);
                }
            }
        }
    }

    fn paint(&mut self, scene: &mut dyn PaintScene) -> PaintOutcome {
        let outcome = self.root.paint(scene, FrameTime::from_nanos(self.now));
        self.now += FRAME_NS;
        outcome
    }

    /// A frame the app's state may have changed for: rebuild, layout, paint.
    fn frame(&mut self) -> PaintOutcome {
        self.root.rebuild(&mut self.view, &mut self.state);
        self.layout();
        self.paint(&mut DiscardScene)
    }

    /// A frame nothing rebuilt for (an animation tick, a paint-driven change).
    fn tick(&mut self) -> PaintOutcome {
        self.layout();
        self.paint(&mut DiscardScene)
    }

    /// Tick until nothing owes a frame, then twice more.
    fn settle(&mut self) {
        for _ in 0..600 {
            if !self.tick().needs_frame {
                break;
            }
        }
        self.tick();
        self.tick();
    }

    fn assert_clean(&self, scenario: &str) {
        assert!(
            self.offenders.is_empty(),
            "{scenario}: stale layout under skipping in {:?}",
            self.offenders
        );
        assert_eq!(
            self.root.layout_audit_mismatches(),
            0,
            "{scenario}: the layout audit reported mismatches"
        );
    }
}

fn light() -> Theme {
    frust_glyph::baseline()
}

fn reduced() -> Theme {
    let mut theme = frust_glyph::baseline();
    theme.motion.reduce_motion = true;
    theme
}

fn both_motions() -> [Theme; 2] {
    [light(), reduced()]
}

#[derive(Default)]
struct Screen {
    open: bool,
    banner: Option<BannerVariant>,
    tab: usize,
}

fn screen(state: &mut Screen) -> AnyView<Screen> {
    let banner = state
        .banner
        .map(|variant| banner_spec("Connection lost — retrying", variant));
    any(column()
        .child(app_bar::<Screen>("Inbox").banner(banner))
        .child(
            accordion("Details", SizedBox(Some(240.0), Some(120.0)))
                .open(state.open)
                .on_toggle(|state: &mut Screen| state.open = !state.open),
        )
        .child(
            accordion("Devices", SizedBox(Some(240.0), Some(80.0)))
                .open(state.open)
                .leading(SizedBox(Some(20.0), Some(20.0)))
                .count("12")
                .trailing(SizedBox(Some(40.0), Some(28.0)))
                .on_toggle(|state: &mut Screen| state.open = !state.open),
        )
        .child(
            glyph_reveal((
                SizedBox(Some(200.0), Some(24.0)),
                SizedBox(Some(200.0), Some(24.0)),
                SizedBox(Some(200.0), Some(24.0)),
            ))
            .expanded(state.open),
        )
        .child(tabs(
            vec![
                "All".to_string(),
                "Unread".to_string(),
                "Flagged items".to_string(),
            ],
            state.tab,
            |state: &mut Screen, tab| state.tab = tab,
        ))
        .child(SizedBox(Some(100.0), Some(20.0))))
}

#[test]
fn the_animated_height_widgets_stay_laid_out() {
    for theme in both_motions() {
        let mut audit = Audit::new(Screen::default(), theme, screen);
        audit.frame();
        audit.settle();
        let steps = [
            (true, Some(BannerVariant::Warning), 1),
            (false, Some(BannerVariant::Success), 2),
            (true, None, 0),
            (false, None, 1),
        ];
        for (open, banner, tab) in steps {
            audit.state.open = open;
            audit.state.banner = banner;
            audit.state.tab = tab;
            audit.frame();
            audit.settle();
        }
        audit.assert_clean("app bar banner + accordion + reveal + tabs");
    }
}

#[test]
fn a_flip_mid_flight_stays_laid_out() {
    for theme in both_motions() {
        let mut audit = Audit::new(Screen::default(), theme, screen);
        audit.frame();
        audit.settle();
        // Reverse each animation a few frames in, before it lands.
        for (open, banner) in [
            (true, Some(BannerVariant::Warning)),
            (false, None),
            (true, Some(BannerVariant::Success)),
        ] {
            audit.state.open = open;
            audit.state.banner = banner;
            audit.frame();
            audit.tick();
            audit.tick();
        }
        audit.settle();
        audit.assert_clean("mid-flight reversals");
    }
}

// ---------------------------------------------------------------------------
// The workbench components.
// ---------------------------------------------------------------------------

mod workbench {
    use frust::authoring::{AnyView, any};
    use frust::{SizedBox, column, icons, row, text};
    use frust_glyph::{
        AlertVariant, BadgeVariant, BannerVariant, GlyphDockMode, GlyphSheetSide, PaletteItem,
        TableSort, ToastVariant, alert_with, app_bar, avatar, banner_spec, command_palette,
        count_pill_n, glyph_docked, glyph_kbd_chord, glyph_menu, glyph_rail, glyph_search_field,
        glyph_side_sheet, glyph_status_bar, glyph_stepper, glyph_table, glyph_two_pane, menu_item,
        menu_separator, pane_section, rail_item, section_header, status_dot, status_segment,
        tab_chip, tab_chips, table_column, table_text, toast_host_with, toast_spec, tooltip,
    };

    use super::{Audit, Rect, Size, both_motions};

    /// Every state below derives from one step counter.
    #[derive(Default)]
    struct Bench {
        step: usize,
    }

    fn on(step: usize) -> bool {
        step % 2 == 1
    }

    fn screen(state: &mut Bench) -> AnyView<Bench> {
        let step = state.step;
        let rail = glyph_rail(
            (0..3 + step % 2)
                .map(|i| {
                    let item = rail_item::<Bench>(format!("item {i}")).icon(icons::HOME);
                    if i == 0 {
                        item.badge((step * 7).to_string())
                    } else {
                        item
                    }
                })
                .collect(),
        )
        .selected(Some(step % 3))
        .on_select(|_: &mut Bench, _| {});
        let chips = tab_chips(
            (0..4 - step % 3)
                .map(|i| {
                    let chip = tab_chip::<Bench>(format!("tab {i}")).closable(true);
                    if i == 0 && on(step) {
                        chip.status(status_dot(BadgeVariant::Success))
                    } else {
                        chip
                    }
                })
                .collect(),
        )
        .selected((!on(step)).then_some(0))
        .show_index(on(step))
        .on_select(|_: &mut Bench, _| {})
        .on_close(|_: &mut Bench, _| {});
        let parts: Vec<String> = if on(step) {
            vec!["Ctrl".into(), "Shift".into(), "K".into()]
        } else {
            vec!["K".into()]
        };
        let mut header = section_header::<Bench>("Sessions").count(step.to_string());
        if on(step) {
            header = header.trailing(SizedBox(Some(40.0), Some(28.0)));
        }
        let mut alert = alert_with::<Bench>(
            AlertVariant::Warning,
            "Certificate",
            "expires soon ".repeat(1 + step),
        )
        .on_dismiss(|_: &mut Bench| {});
        if on(step) {
            alert = alert.action(SizedBox(Some(60.0), Some(28.0)));
        }
        let mut bar = app_bar::<Bench>("Inbox").banner(
            on(step).then(|| banner_spec("A newer layout is available", BannerVariant::Info)),
        );
        if on(step) {
            bar = bar.banner_action("Dismiss", |_: &mut Bench| {});
        }
        let segments = (0..2 + step % 3)
            .map(|i| {
                status_segment::<Bench>(format!("segment {i} {}", "x".repeat(step)))
                    .priority(i as u8)
            })
            .collect();
        let docked_push = glyph_docked(
            SizedBox(Some(120.0), Some(60.0)),
            SizedBox(Some(80.0), Some(60.0)),
        )
        .open(on(step))
        .width(160.0)
        .min_content_width(120.0)
        .on_request_close(|_: &mut Bench| {});
        let docked_overlay = glyph_docked(
            SizedBox(Some(120.0), Some(60.0)),
            SizedBox(Some(80.0), Some(60.0)),
        )
        .open(on(step))
        .width(160.0)
        .mode(GlyphDockMode::Overlay)
        .scrim(true)
        .on_request_close(|_: &mut Bench| {});
        let rows = 3 + step;
        let table = glyph_table(
            vec![
                table_column("Name").sortable(true),
                table_column("CPU").numeric().sortable(true),
            ],
            rows,
            |row, column| table_text::<Bench>(format!("{row}:{column}")),
        )
        .sort(on(step).then_some((1, TableSort::Descending)))
        .selected(Some(step % rows))
        .on_select(|_: &mut Bench, _| {});
        let pane = glyph_two_pane(
            vec![
                pane_section("General").group("App").detail("on"),
                pane_section("Keys")
                    .group("Security")
                    .badge(step.to_string()),
                pane_section("Sessions").group("Security"),
            ],
            SizedBox(Some(100.0), Some(40.0 + step as f64 * 10.0)),
        )
        .selected(on(step).then_some(step % 3))
        .on_select(|_: &mut Bench, _| {})
        .on_back(|_: &mut Bench| {});
        any(column()
            .child(SizedBox(None, Some(200.0)).child(row().child(rail)))
            .child(chips)
            .child(glyph_kbd_chord(parts))
            .child(
                row()
                    .child(count_pill_n(step as u32 * 40).max(99))
                    .child(status_dot(BadgeVariant::Warning).size(6.0 + (step % 3) as f64 * 2.0))
                    .child(
                        avatar("ed")
                            .status(BadgeVariant::Success)
                            .corner_badge(if on(step) {
                                step.to_string()
                            } else {
                                String::new()
                            }),
                    ),
            )
            .child(header)
            .child(
                glyph_search_field("x".repeat(step), |_: &mut Bench, _| {})
                    .clearable(true)
                    .trailing(SizedBox(Some(24.0), Some(20.0))),
            )
            .child(alert)
            .child(bar)
            .child(glyph_status_bar(segments).trailing(vec![status_segment("Ln 1")]))
            .child(SizedBox(None, Some(80.0)).child(docked_push))
            .child(SizedBox(None, Some(80.0)).child(docked_overlay))
            .child(SizedBox(None, Some(140.0)).child(table))
            .child(
                glyph_stepper::<Bench>(step as f64 * 11.0)
                    .range(0.0, 1000.0)
                    .unit("pt")
                    .on_change(|_: &mut Bench, _| {}),
            )
            .child(SizedBox(None, Some(220.0)).child(pane))
            .child(tooltip(SizedBox(Some(80.0), Some(30.0)), "Settings").hover(true))
            .child(SizedBox(Some(100.0), Some(20.0))))
    }

    #[test]
    fn the_workbench_components_stay_laid_out() {
        for theme in both_motions() {
            let mut audit = Audit::new(Bench::default(), theme, screen);
            audit.window = Size::new(400.0, 2400.0);
            audit.frame();
            audit.settle();
            for step in [1, 2, 3, 4, 5, 0] {
                audit.state.step = step;
                audit.frame();
                audit.settle();
            }
            audit.assert_clean("workbench components");
        }
    }

    #[test]
    fn a_workbench_flip_mid_flight_stays_laid_out() {
        for theme in both_motions() {
            let mut audit = Audit::new(Bench::default(), theme, screen);
            audit.window = Size::new(400.0, 2400.0);
            audit.frame();
            audit.settle();
            for step in [1, 0, 1, 2, 3] {
                audit.state.step = step;
                audit.frame();
                audit.tick();
                audit.tick();
            }
            audit.settle();
            audit.assert_clean("workbench mid-flight reversals");
        }
    }

    /// Which bare modal-shaped component a [`Modal`] screen mounts.
    #[derive(Clone, Copy)]
    enum Kind {
        Palette,
        SideSheet,
        Menu,
        Toasts,
    }

    struct Modal {
        kind: Kind,
        step: usize,
    }

    fn modal(state: &mut Modal) -> AnyView<Modal> {
        let step = state.step;
        match state.kind {
            Kind::Palette => {
                let items: Vec<PaletteItem> = (0..2 + step)
                    .map(|i| {
                        PaletteItem::new(format!("row {i}"))
                            .group(if i % 2 == 0 { "Even" } else { "Odd" })
                            .glyph("$")
                            .detail("detail")
                            .hint_keys(vec!["⌘".into(), i.to_string()])
                            .enabled(i != 1)
                    })
                    .collect();
                let mut palette =
                    command_palette(items, |_: &mut Modal, _| {}, |_: &mut Modal, _| {})
                        .query("r".repeat(step))
                        .highlighted(step % 2)
                        .on_highlight(|_: &mut Modal, _| {})
                        .max_height(300.0 + step as f64 * 20.0)
                        .width(380.0)
                        .footer(SizedBox(Some(100.0), Some(16.0 + step as f64)))
                        .empty(text("none"));
                if on(step) {
                    palette = palette
                        .preview(SizedBox(Some(100.0), Some(60.0)))
                        .preview_width(120.0);
                }
                any(palette)
            }
            Kind::SideSheet => {
                let mut sheet = glyph_side_sheet(
                    "Settings",
                    SizedBox(Some(100.0), Some(40.0 + step as f64 * 30.0)),
                )
                .max_width(240.0 + step as f64 * 10.0)
                .side(if on(step) {
                    GlyphSheetSide::Leading
                } else {
                    GlyphSheetSide::Trailing
                })
                .drag_to_close(true);
                if on(step) {
                    sheet = sheet.footer(SizedBox(Some(80.0), Some(28.0)));
                }
                any(sheet)
            }
            Kind::Menu => {
                let mut entries = vec![menu_item("Rename").shortcut("F2"), menu_separator()];
                for i in 0..1 + step {
                    entries.push(
                        menu_item(format!("Item {i}"))
                            .shortcut_parts(vec!["⌘".into(), i.to_string()]),
                    );
                }
                any(glyph_menu(Rect::new(20.0, 20.0, 60.0, 40.0), entries)
                    .max_width(200.0 + step as f64 * 20.0))
            }
            Kind::Toasts => any(column().child(
                SizedBox(Some(380.0), Some(400.0)).child(
                    toast_host_with(
                        (0..step % 3)
                            .map(|i| {
                                let spec = toast_spec::<Modal>(format!("message {i}"))
                                    .id(i.to_string())
                                    .variant(ToastVariant::Success)
                                    .sticky();
                                if i == 0 {
                                    spec.title("Build finished")
                                        .action("Logs", |_: &mut Modal| {})
                                        .primary_action("Deploy", |_: &mut Modal| {})
                                } else {
                                    spec
                                }
                            })
                            .collect(),
                    )
                    .max_visible(2),
                ),
            )),
        }
    }

    #[test]
    fn the_bare_modal_components_stay_laid_out() {
        for kind in [Kind::Palette, Kind::SideSheet, Kind::Menu, Kind::Toasts] {
            for theme in both_motions() {
                let mut audit = Audit::new(Modal { kind, step: 0 }, theme, modal);
                audit.frame();
                audit.settle();
                for step in [1, 2, 3, 0] {
                    audit.state.step = step;
                    audit.frame();
                    audit.settle();
                }
                audit.assert_clean("bare modal components");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The chat family: every component whose height follows its state, and the
// approval card's paint-driven relayout when its deadline passes.
// ---------------------------------------------------------------------------

#[cfg(feature = "chat")]
mod chat {
    use std::time::Duration;

    use frust::authoring::{AnyView, any};
    use frust::column;
    use frust_glyph::chat::{
        ApprovalDeadline, ApprovalOption, ApprovalOptionKind, ChatRole, DiffInput, PlanEntry,
        PlanEntryStatus, ToolKind, ToolStatus, approval_card, code_block, composer, diff_view,
        markdown, message_row, notice_row, plan_block, tool_call, usage_meter,
    };

    use super::{Audit, DiscardScene, Size, both_motions};

    #[derive(Default)]
    struct Chat {
        step: usize,
        deadline: Option<ApprovalDeadline>,
    }

    fn numbered(n: usize) -> String {
        (1..=n).map(|i| format!("line {i}\n")).collect()
    }

    fn options() -> Vec<ApprovalOption> {
        [
            ("yes", ApprovalOptionKind::AllowOnce),
            ("no", ApprovalOptionKind::RejectOnce),
        ]
        .map(|(id, kind)| ApprovalOption {
            id: id.to_owned(),
            label: id.to_owned(),
            kind,
        })
        .to_vec()
    }

    fn screen(state: &mut Chat) -> AnyView<Chat> {
        let on = state.step % 2 == 1;
        let lines = 4 + state.step * 3;
        let entries: Vec<PlanEntry> = (0..=state.step)
            .map(|i| PlanEntry {
                text: format!("step {i}"),
                status: PlanEntryStatus::Pending,
            })
            .collect();
        let old = numbered(30);
        let edit = DiffInput {
            path: "a.rs".to_owned(),
            new_text: old.replace("line 3\n", "changed\n"),
            old_text: Some(old),
        };
        let mut card = approval_card("Run it?", options()).busy(on);
        if let Some(deadline) = &state.deadline {
            card = card.expires(deadline.clone());
        }
        let mut input = composer(numbered(state.step));
        if on {
            input = input.disabled("busy");
        }
        let status = if on {
            ToolStatus::InProgress
        } else {
            ToolStatus::Completed
        };
        any(column()
            .child(
                message_row(ChatRole::Thought, "thinking it through")
                    .thought_open(on)
                    .on_thought_toggle(|_: &mut Chat| {}),
            )
            .child(markdown(numbered(state.step + 1)).streaming(!on))
            .child(
                code_block(numbered(lines))
                    .max_visible_lines(3)
                    .expanded(on)
                    .on_toggle(|_: &mut Chat| {}),
            )
            .child(
                diff_view(edit)
                    .collapse_above(2)
                    .expanded(on)
                    .on_toggle(|_: &mut Chat| {}),
            )
            .child(
                tool_call(ToolKind::Execute, "cargo test", status)
                    .open(on)
                    .content(numbered(lines)),
            )
            .child(plan_block(entries))
            .child(notice_row("Waiting for approval").working(on))
            .child(usage_meter(state.step as u64 * 40, 100))
            .child(card)
            .child(input))
    }

    /// A frame, then enough ticks for every paint-driven change to land; the
    /// dots loaders never settle, so no `settle()`.
    fn step(audit: &mut Audit<Chat>) {
        audit.frame();
        for _ in 0..4 {
            audit.tick();
        }
    }

    #[test]
    fn the_chat_components_stay_laid_out() {
        for theme in both_motions() {
            let mut audit = Audit::new(Chat::default(), theme, screen);
            audit.window = Size::new(400.0, 4000.0);
            step(&mut audit);
            for next in 1..6 {
                audit.state.step = next;
                step(&mut audit);
            }
            audit.state.deadline = Some(ApprovalDeadline::after(Duration::from_millis(300)));
            audit.state.step = 0;
            step(&mut audit);
            std::thread::sleep(Duration::from_millis(350));
            // Paint first, as a shell's frame does after the deadline passes:
            // the card notices, requests layout, and the next pass relays it.
            audit.paint(&mut DiscardScene);
            audit.tick();
            audit.tick();
            audit.assert_clean("chat components");
        }
    }
}
