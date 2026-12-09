//! The glyph components that resolve their colours from the installed theme,
//! painted under a theme that is NOT the baseline, never reach for a baseline
//! literal.
//!
//! A "probe" theme is the glyph baseline with every colour this phase reads
//! replaced by a distinct sentinel: the `ColorScheme` roles `primary`,
//! `primary_container`, `on_primary_container`, `on_surface`,
//! `on_surface_variant`, `shadow` and `error` (and `scrim`, so the stage's black scrim cannot be mistaken for its shadow) in both schemes, every field of a `StatusPalette`, and every field of
//! `GlyphInk`. Each case builds one component under the probe, drives it through
//! the public API (a `RenderRoot`, real pointer events and paint clocks), records
//! every solid colour the scene is handed, and asserts that
//!
//! 1. none of the baseline literals the phase removed from themed paint was
//!    recorded (the [`REMOVED_LITERALS`] table), and
//! 2. the sentinels the component should resolve were recorded, so a case that
//!    paints nothing fails.
//!
//! Every case runs under both brightnesses, and under both probes: one with a
//! `StatusPalette` and one without (`Theme::extensions` is a public field, so the
//! palette-less theme is reachable from outside the crate).
//!
//! Left out:
//! - The progress shimmer: its highlight stays white by a ruling, so there is no
//!   literal to catch there.
//! - Pressed or hovered states other than the tool call's pressed wash: no other
//!   case reads a pressed colour this phase changed.
//! - Components the phase did not touch.
//!
//! Gradients and images are ignored by the recorder.
//!
//! The workbench components ([`workbench_cases`]) run the same way, against a
//! wider probe: it also replaces `on_primary`, `on_error`, `tertiary`,
//! `outline`, `outline_variant` and the `surface` roles those components read
//! (`surface`, `surface_dim`, `surface_container`, `surface_container_high`,
//! `surface_container_highest`). Besides the removed literals, each of those
//! cases must paint none of the components' own unthemed fallback colours
//! ([`WORKBENCH_FALLBACKS`]). Covered: the rail, tab chips, key caps, the
//! count pill and status dot, the section header, the search field, the
//! status bar, the docked panel (open, overlaid, behind its scrim), the table
//! (sorted, a row selected), the stepper, the two-pane scaffold (detail pane),
//! the avatar's status dot and corner badge, the action alert, the app bar's
//! info banner with its action, the menu's shortcut caps, the grouped command
//! palette, a typed toast card with actions, and a leading side sheet. The
//! tooltip's hover trigger paints exactly what its long press does, so the
//! tooltip case above covers it. The palette case carries a typed query: the
//! query ink resolves from the theme at layout and is applied at the next
//! rebuild, so the first frame after a theme change can still paint the old
//! ink once. The case therefore lays out, rebuilds, discards what was
//! recorded so far and records fresh frames, where the fallback ink
//! ([`WORKBENCH_FALLBACKS`]) must be absent and the probe's `on_surface` must
//! be present.

use std::any::Any;

use frust::authoring::scene::GlyphRun;
use frust::authoring::text::TextContext;
use frust::authoring::{
    AnyView, BezPath, InputEvent, PaintScene, PointerButton, PointerEvent, PointerPhase, any,
};
use frust::icons;
use frust::{
    Brightness, Color, ColorScheme, SizedBox, StatusColors, StatusPalette, Theme, ThemeExtensions,
    column,
};
use frust_core::{FrameTime, RenderRoot};
use frust_glyph::{
    AlertVariant, BadgeVariant, BannerVariant, GlyphDockMode, GlyphInk, GlyphSheetSide,
    PaletteItem, StatDelta, TableSort, TermLine, ToastVariant, accordion, alert, alert_with,
    app_bar, avatar, badge, banner_spec, card_switcher, command_palette, count_pill_n,
    glyph_docked, glyph_kbd, glyph_kbd_chord, glyph_list, glyph_list_item, glyph_list_row,
    glyph_menu, glyph_rail, glyph_search_field, glyph_side_sheet, glyph_status_bar, glyph_stepper,
    glyph_table, glyph_two_pane, menu_item, pane_section, peer_card, rail_item, section_header,
    stat_card, status_dot, status_segment, tab_chip, tab_chips, table_column, table_text,
    term_block, toast_spec, tooltip,
};
use kurbo::{Point, Rect, Size};
use peniko::Brush;

// ---------------------------------------------------------------------------
// The recording scene.
// ---------------------------------------------------------------------------

/// Every solid colour a scene was handed, in call order.
#[derive(Default)]
struct Recorder {
    colors: Vec<Color>,
}

impl Recorder {
    fn brush(&mut self, brush: &Brush) {
        if let Brush::Solid(color) = brush {
            self.colors.push(*color);
        }
    }
}

impl PaintScene for Recorder {
    fn fill_rect(&mut self, _origin: Point, _size: Size, color: Color) {
        self.colors.push(color);
    }

    fn fill_rounded_rect(&mut self, _origin: Point, _size: Size, _radius: f64, color: Color) {
        self.colors.push(color);
    }

    fn stroke_line(&mut self, _p0: Point, _p1: Point, _width: f64, color: Color) {
        self.colors.push(color);
    }

    fn draw_text(&mut self, _origin: Point, _text: &str) {}

    fn draw_glyph_run(&mut self, run: GlyphRun) {
        self.brush(&run.brush);
    }

    fn draw_shadow(
        &mut self,
        _origin: Point,
        _size: Size,
        _radius: f64,
        _std_dev: f64,
        color: Color,
    ) {
        self.colors.push(color);
    }

    fn fill_rect_brush(&mut self, _origin: Point, _size: Size, brush: &Brush) {
        self.brush(brush);
    }

    fn fill_rounded_rect_brush(
        &mut self,
        _origin: Point,
        _size: Size,
        _radius: f64,
        brush: &Brush,
    ) {
        self.brush(brush);
    }

    fn fill_path(&mut self, _origin: Point, _path: &BezPath, brush: &Brush) {
        self.brush(brush);
    }

    fn stroke_path(&mut self, _origin: Point, _path: &BezPath, _width: f64, brush: &Brush) {
        self.brush(brush);
    }
}

// ---------------------------------------------------------------------------
// The baseline literals the phase removed from themed paint.
// ---------------------------------------------------------------------------

/// One removed literal: an rgb triple, and the alpha it was painted at (`None`
/// matches any alpha).
struct Literal {
    rgb: [u8; 3],
    alpha: Option<f32>,
    /// Which component the literal came from.
    from: &'static str,
}

const fn lit(rgb: [u8; 3], alpha: Option<f32>, from: &'static str) -> Literal {
    Literal { rgb, alpha, from }
}

const REMOVED_LITERALS: &[Literal] = &[
    // term block outline (`TERM_BORDER`).
    lit([0x43, 0x3f, 0x36], None, "term block outline"),
    // term block header dots (`TERM_DOT_*`); also the error badge / stat-card
    // down literals, which no probe case paints.
    lit([0xff, 0x6b, 0x6b], None, "term block error dot"),
    lit([0xf5, 0xc8, 0x60], None, "term block warning dot"),
    lit([0x5f, 0xd8, 0x8f], None, "term block success dot"),
    // tooltip border (`TOOLTIP_BORDER`): white at 0.1.
    lit([0xff, 0xff, 0xff], Some(0.1), "tooltip border"),
    // tooltip shadow base (`TOOLTIP_SHADOW_BASE`), at any alpha.
    lit([0x22, 0x1d, 0x12], None, "tooltip shadow"),
    // badge literals (`BADGE_*`), dark-status.
    lit([0x5f, 0xd8, 0x8f], None, "badge BADGE_SUCCESS_FG"),
    lit([0x1f, 0x31, 0x30], None, "badge BADGE_SUCCESS_BG"),
    lit(
        [0xf5, 0xc8, 0x60],
        None,
        "badge BADGE_WARNING_FG / BADGE_WARNING_BORDER",
    ),
    lit([0x31, 0x2f, 0x2a], None, "badge BADGE_WARNING_BG"),
    lit([0x5e, 0xc8, 0xd8], None, "badge BADGE_INFO_FG"),
    lit([0x20, 0x32, 0x3c], None, "badge BADGE_INFO_BG"),
    // alert literals (`ALERT_*`): same values as the badge's, plus none new.
    // app bar banner literals (`FALLBACK_BANNER_*`): f5c860, 5fd88f (above).
    // stat card up delta (`STAT_UP_FG`): 5fd88f (above).
    // chat `DARK_STATUS.dark`: the success/warning/info and container values
    // (above, same hexes).
    // tool-call pressed wash (`white at 0.06`).
    lit([0xff, 0xff, 0xff], Some(0.06), "tool call pressed wash"),
    // card switcher stage shadow: black at the stage's 0.55 (the scheme's
    // scrim is black at 0.55 too, so the probe replaces `scrim` as well).
    lit([0x00, 0x00, 0x00], Some(0.55), "card switcher shadow"),
];

fn matches(color: Color, literal: &Literal) -> bool {
    let [r, g, b, _] = color.to_rgba8().to_u8_array();
    let alpha_ok = literal
        .alpha
        .is_none_or(|a| (color.components[3] - a).abs() < 0.005);
    [r, g, b] == literal.rgb && alpha_ok
}

// ---------------------------------------------------------------------------
// The probe themes.
// ---------------------------------------------------------------------------

/// Hands out distinct sentinels; none occurs in the baseline (red 0xa0, blue
/// 0x5a never co-occur there).
struct Sentinels(u8);

impl Sentinels {
    fn next(&mut self) -> Color {
        self.0 += 1;
        Color::from_rgb8(0xa0, self.0, 0x5a)
    }

    fn scheme(&mut self, scheme: &mut ColorScheme) {
        scheme.primary = self.next();
        scheme.primary_container = self.next();
        scheme.on_primary_container = self.next();
        scheme.on_surface = self.next();
        // The muted text role: the list row's chevron and the accordion count.
        scheme.on_surface_variant = self.next();
        scheme.shadow = self.next();
        // The stage's backdrop scrim is black at the same 0.55 as its shadow.
        scheme.scrim = self.next();
        scheme.error = self.next();
    }

    /// The further roles the workbench components read.
    fn workbench_scheme(&mut self, scheme: &mut ColorScheme) {
        scheme.on_primary = self.next();
        scheme.on_error = self.next();
        scheme.tertiary = self.next();
        scheme.outline = self.next();
        scheme.outline_variant = self.next();
        scheme.surface = self.next();
        scheme.surface_dim = self.next();
        scheme.surface_container = self.next();
        scheme.surface_container_high = self.next();
        scheme.surface_container_highest = self.next();
    }

    fn status(&mut self) -> StatusColors {
        StatusColors {
            success: self.next(),
            on_success: self.next(),
            success_container: self.next(),
            on_success_container: self.next(),
            warning: self.next(),
            on_warning: self.next(),
            warning_container: self.next(),
            on_warning_container: self.next(),
            info: self.next(),
            on_info: self.next(),
            info_container: self.next(),
            on_info_container: self.next(),
        }
    }

    fn ink(&mut self) -> GlyphInk {
        let mut ink = GlyphInk::default_ink();
        ink.terminal_bg = self.next();
        ink.terminal_head = self.next();
        ink.terminal_fg = self.next();
        ink.terminal_out = self.next();
        ink.terminal_comment = self.next();
        ink.terminal_prompt = self.next();
        ink.terminal_border = self.next();
        ink.terminal_outline = self.next();
        ink.terminal_dot_error = self.next();
        ink.terminal_dot_warning = self.next();
        ink.terminal_dot_success = self.next();
        ink.tooltip_bg = self.next();
        ink.tooltip_fg = self.next();
        ink.tooltip_border = self.next();
        ink.tooltip_shadow = self.next();
        ink
    }
}

/// The glyph baseline with sentinel roles, in `brightness`; with a sentinel
/// `StatusPalette` when `palette`, else with none.
fn probe(brightness: Brightness, palette: bool) -> Theme {
    let mut sentinels = Sentinels(0);
    let mut theme = frust_glyph::baseline().with_brightness(brightness);
    sentinels.scheme(&mut theme.light);
    sentinels.scheme(&mut theme.dark);
    let ink = sentinels.ink();
    let status = StatusPalette {
        light: sentinels.status(),
        dark: sentinels.status(),
    };
    theme.extensions = ThemeExtensions::new();
    theme.extensions.insert(ink);
    if palette {
        theme.extensions.insert(status);
    }
    theme
}

/// [`probe`] with the workbench roles replaced too (see the module docs).
fn workbench_probe(brightness: Brightness, palette: bool) -> Theme {
    let mut theme = probe(brightness, palette);
    // Start past every sentinel `probe` handed out, so none repeats.
    let mut sentinels = Sentinels(0x80);
    sentinels.workbench_scheme(&mut theme.light);
    sentinels.workbench_scheme(&mut theme.dark);
    theme
}

fn is_sentinel(color: Color) -> bool {
    let [r, _, b, _] = color.to_rgba8().to_u8_array();
    r == 0xa0 && b == 0x5a
}

fn same_rgb(a: Color, b: Color) -> bool {
    a.to_rgba8().to_u8_array()[..3] == b.to_rgba8().to_u8_array()[..3]
}

// ---------------------------------------------------------------------------
// The harness.
// ---------------------------------------------------------------------------

type View = fn(&mut ()) -> AnyView<()>;

struct Rig {
    root: RenderRoot<(), AnyView<()>>,
    view: View,
    text: TextContext,
    now_ms: f64,
    recorded: Recorder,
}

impl Rig {
    fn new(theme: Theme, view: View) -> Self {
        let mut rig = Rig {
            root: RenderRoot::new(),
            view,
            text: TextContext::new(),
            now_ms: 0.0,
            recorded: Recorder::default(),
        };
        rig.root.set_theme(Box::new(theme));
        rig.root.rebuild(&mut rig.view, &mut ());
        rig.layout();
        rig
    }

    fn layout(&mut self) {
        self.root
            .layout_with_text(Size::new(400.0, 600.0), &mut self.text as &mut dyn Any);
    }

    /// Advance the paint clock by `ms` and paint one frame into the recording.
    fn paint_after(&mut self, ms: f64) {
        self.now_ms += ms;
        self.layout();
        let nanos = (self.now_ms * 1.0e6) as u64;
        self.root
            .paint(&mut self.recorded, FrameTime::from_nanos(nanos));
    }

    /// The bounds of the mounted view's root widget: every case here is one
    /// component (a widget that wraps its child reports as a boxed trait
    /// object, so its type name cannot be matched).
    fn root_bounds(&self) -> kurbo::Rect {
        self.root
            .inspect()
            .into_iter()
            .next()
            .expect("a mounted root")
            .bounds
    }

    fn pointer(&mut self, phase: PointerPhase, at: Point) {
        self.root.event(
            &mut (),
            &InputEvent::Pointer(PointerEvent {
                phase,
                position: at,
                button: PointerButton::Primary,
            }),
        );
    }
}

/// How a case reaches the state it paints.
type Script = fn(&mut Rig);

fn just_paint(rig: &mut Rig) {
    rig.paint_after(0.0);
    rig.paint_after(16.0);
}

/// Hold a press on the tooltip's child past the long-press threshold, then paint
/// through the enter animation until the bubble is shown.
fn show_tooltip(rig: &mut Rig) {
    rig.paint_after(0.0);
    let at = rig.root_bounds().center();
    rig.pointer(PointerPhase::Down, at);
    for ms in [16.0, 600.0, 100.0, 100.0, 100.0] {
        rig.paint_after(ms);
    }
}

/// Paint the card switcher stage across its open animation.
fn open_stage(rig: &mut Rig) {
    for ms in [0.0, 16.0, 200.0, 300.0, 500.0, 500.0] {
        rig.paint_after(ms);
    }
}

/// Open the palette stage, let the query ink resolved at layout reach the field
/// through one rebuild, then record only the frames painted after that.
fn open_palette_stage(rig: &mut Rig) {
    open_stage(rig);
    rig.root.rebuild(&mut rig.view, &mut ());
    rig.paint_after(16.0);
    rig.recorded.colors.clear();
    rig.paint_after(16.0);
    rig.paint_after(16.0);
}

#[cfg(feature = "chat")]
/// Press (and hold) the tool call's header.
fn press_tool_call(rig: &mut Rig) {
    rig.paint_after(0.0);
    let bounds = rig.root_bounds();
    let at = Point::new(bounds.x0 + 12.0, bounds.y0 + 12.0);
    rig.pointer(PointerPhase::Down, at);
    rig.paint_after(16.0);
    rig.paint_after(16.0);
}

/// What colours a case must record: the theme decides which roles it resolves.
type Expect = fn(&Theme) -> Vec<Color>;

struct Case {
    name: &'static str,
    view: View,
    script: Script,
    expect: Expect,
}

fn scheme(theme: &Theme) -> &ColorScheme {
    theme.scheme()
}

fn status(theme: &Theme) -> Option<&StatusColors> {
    theme
        .extension::<StatusPalette>()
        .map(|s| s.colors(theme.brightness))
}

fn ink(theme: &Theme) -> GlyphInk {
    *theme.extension::<GlyphInk>().expect("the probe's ink")
}

// ---- views -----------------------------------------------------------------

fn term_view(_: &mut ()) -> AnyView<()> {
    any(term_block(vec![
        TermLine::prompt("cargo test"),
        TermLine::output("ok"),
        TermLine::comment("done"),
    ]))
}

fn tooltip_view(_: &mut ()) -> AnyView<()> {
    any(tooltip(SizedBox(Some(80.0), Some(30.0)), "Server settings"))
}

fn badge_success(_: &mut ()) -> AnyView<()> {
    any(badge("live", BadgeVariant::Success))
}
fn badge_warning(_: &mut ()) -> AnyView<()> {
    any(badge("degraded", BadgeVariant::Warning))
}
fn badge_info(_: &mut ()) -> AnyView<()> {
    any(badge("active", BadgeVariant::Info))
}
fn alert_success(_: &mut ()) -> AnyView<()> {
    any(alert(AlertVariant::Success, "Saved", "All changes stored."))
}
fn alert_warning(_: &mut ()) -> AnyView<()> {
    any(alert(
        AlertVariant::Warning,
        "Careful",
        "Disk is almost full.",
    ))
}
fn stat_up(_: &mut ()) -> AnyView<()> {
    any(stat_card("Revenue", "1,204").delta(StatDelta::Up, "12%"))
}
fn banner_warning(_: &mut ()) -> AnyView<()> {
    any(column().child(
        app_bar::<()>("Inbox").banner(Some(banner_spec("Connection lost", BannerVariant::Warning))),
    ))
}
fn banner_success(_: &mut ()) -> AnyView<()> {
    any(column().child(
        app_bar::<()>("Inbox").banner(Some(banner_spec("Reconnected", BannerVariant::Success))),
    ))
}
fn list_row_view(_: &mut ()) -> AnyView<()> {
    any(column().child(
        glyph_list_row::<()>("Pixel 5")
            .sub("Android 14")
            .selected(true)
            .chevron(true),
    ))
}
fn list_selected_view(_: &mut ()) -> AnyView<()> {
    // An empty glyph, so the accent is painted by the check alone.
    any(glyph_list::<()>(vec![
        glyph_list_item("", "Pixel 5").selected(true),
    ]))
}
fn accordion_count_view(_: &mut ()) -> AnyView<()> {
    any(column().child(accordion::<(), _>("Devices", SizedBox(Some(40.0), Some(20.0))).count("12")))
}
fn stage_view(_: &mut ()) -> AnyView<()> {
    any(card_switcher(true, SizedBox(Some(1.0), Some(1.0)))
        .peers((0..3).map(|_| peer_card(SizedBox(Some(1.0), Some(1.0)))))
        .live_index(1)
        .on_close(|_: &mut ()| {}))
}

#[cfg(feature = "chat")]
mod chat_views {
    use super::*;
    use frust_glyph::chat::{
        DiffInput, NoticeTone, ToolKind, ToolStatus, diff_view, notice_row, tool_call,
    };

    pub fn tool(_: &mut ()) -> AnyView<()> {
        any(tool_call::<()>(
            ToolKind::Execute,
            "cargo test",
            ToolStatus::Completed,
        ))
    }

    pub fn notices(_: &mut ()) -> AnyView<()> {
        any(column()
            .child(notice_row::<()>("info").tone(NoticeTone::Info))
            .child(notice_row::<()>("success").tone(NoticeTone::Success))
            .child(notice_row::<()>("warning").tone(NoticeTone::Warning)))
    }

    pub fn added_diff(_: &mut ()) -> AnyView<()> {
        any(diff_view::<()>(DiffInput {
            path: "a.rs".to_owned(),
            old_text: Some("one\ntwo\n".to_owned()),
            new_text: "one\nthree\n".to_owned(),
        }))
    }
}

// ---- the table ---------------------------------------------------------------

fn cases() -> Vec<Case> {
    #[cfg_attr(not(feature = "chat"), allow(unused_mut))]
    let mut cases = vec![
        Case {
            name: "term block",
            view: term_view,
            script: just_paint,
            expect: |t| {
                let i = ink(t);
                vec![
                    i.terminal_outline,
                    i.terminal_dot_error,
                    i.terminal_dot_warning,
                    i.terminal_dot_success,
                ]
            },
        },
        Case {
            name: "tooltip (shown)",
            view: tooltip_view,
            script: show_tooltip,
            expect: |t| {
                let i = ink(t);
                vec![i.tooltip_border, i.tooltip_shadow]
            },
        },
        Case {
            name: "badge Success",
            view: badge_success,
            script: just_paint,
            expect: |t| match status(t) {
                Some(c) => vec![c.success_container, c.success],
                None => vec![scheme(t).primary_container, scheme(t).on_primary_container],
            },
        },
        Case {
            name: "badge Warning",
            view: badge_warning,
            script: just_paint,
            expect: |t| match status(t) {
                Some(c) => vec![c.warning_container, c.warning],
                None => vec![
                    scheme(t).primary_container,
                    scheme(t).on_primary_container,
                    scheme(t).primary,
                ],
            },
        },
        Case {
            name: "badge Info",
            view: badge_info,
            script: just_paint,
            expect: |t| match status(t) {
                Some(c) => vec![c.info_container, c.info],
                None => vec![
                    scheme(t).primary_container,
                    scheme(t).on_primary_container,
                    scheme(t).primary,
                ],
            },
        },
        Case {
            name: "alert Success",
            view: alert_success,
            script: just_paint,
            expect: |t| match status(t) {
                Some(c) => vec![c.success, c.success_container],
                None => vec![scheme(t).primary, scheme(t).primary_container],
            },
        },
        Case {
            name: "alert Warning",
            view: alert_warning,
            script: just_paint,
            expect: |t| match status(t) {
                Some(c) => vec![c.warning, c.warning_container],
                None => vec![scheme(t).primary, scheme(t).primary_container],
            },
        },
        Case {
            name: "stat card Up delta",
            view: stat_up,
            script: just_paint,
            expect: |t| match status(t) {
                Some(c) => vec![c.success],
                None => vec![scheme(t).primary],
            },
        },
        Case {
            name: "app bar Warning banner",
            view: banner_warning,
            script: banner_script,
            expect: |t| match status(t) {
                Some(c) => vec![c.warning],
                None => vec![scheme(t).primary],
            },
        },
        Case {
            name: "app bar Success banner",
            view: banner_success,
            script: banner_script,
            expect: |t| match status(t) {
                Some(c) => vec![c.success],
                None => vec![scheme(t).primary],
            },
        },
        Case {
            name: "list row (selected, chevron)",
            view: list_row_view,
            script: just_paint,
            expect: |t| vec![scheme(t).primary, scheme(t).on_surface_variant],
        },
        Case {
            name: "list item (selected)",
            view: list_selected_view,
            script: just_paint,
            expect: |t| vec![scheme(t).primary, scheme(t).on_surface],
        },
        Case {
            name: "accordion count",
            view: accordion_count_view,
            script: just_paint,
            expect: |t| vec![scheme(t).on_surface_variant, scheme(t).on_surface],
        },
        Case {
            name: "card switcher stage",
            view: stage_view,
            script: open_stage,
            expect: |t| vec![scheme(t).shadow],
        },
    ];
    #[cfg(feature = "chat")]
    cases.extend([
        Case {
            name: "tool call (pressed)",
            view: chat_views::tool,
            script: press_tool_call,
            expect: |t| vec![scheme(t).on_surface],
        },
        Case {
            name: "chat notice rows",
            view: chat_views::notices,
            script: just_paint,
            expect: |t| match status(t) {
                Some(c) => vec![c.info, c.success, c.warning],
                None => vec![scheme(t).primary],
            },
        },
        Case {
            name: "chat diff added row",
            view: chat_views::added_diff,
            script: just_paint,
            expect: |t| match status(t) {
                Some(c) => vec![c.success_container],
                None => vec![scheme(t).primary_container],
            },
        },
    ]);
    cases
}

/// The banner animates in over a few hundred milliseconds.
fn banner_script(rig: &mut Rig) {
    for ms in [0.0, 16.0, 200.0, 400.0, 400.0] {
        rig.paint_after(ms);
    }
}

// ---- the workbench components --------------------------------------------------

/// The workbench components' own unthemed fallback colours. Under the
/// workbench probe every role they stand in for is a sentinel, so painting
/// one of these means a fallback reached themed paint.
const WORKBENCH_FALLBACKS: &[Literal] = &[
    lit([0xf2, 0xea, 0xd9], None, "fallback ink (on_surface)"),
    lit(
        [0xa3, 0x9c, 0x88],
        None,
        "fallback muted ink (on_surface_variant)",
    ),
    lit([0x9a, 0x9c, 0xa6], None, "key cap fallback muted ink"),
    lit([0xff, 0xb6, 0x27], None, "fallback accent (primary)"),
    lit([0x3e, 0x3f, 0x44], None, "fallback outline"),
    lit(
        [0x2a, 0x2d, 0x33],
        None,
        "fallback hairline (outline_variant)",
    ),
    lit([0x6b, 0x65, 0x56], None, "rail fallback muted ink"),
    lit(
        [0x12, 0x14, 0x1a],
        None,
        "fallback surface (rail, avatar ring)",
    ),
    lit([0x0a, 0x0c, 0x11], None, "tab chips fallback selected fill"),
    lit([0x16, 0x1a, 0x23], None, "search field fallback surface"),
    lit([0x1e, 0x24, 0x30], None, "docked panel fallback container"),
    lit([0x1e, 0x23, 0x30], None, "stepper fallback fill"),
    lit([0x27, 0x2d, 0x3d], None, "palette fallback panel surface"),
    lit([0x1a, 0x14, 0x05], None, "fallback on-accent ink"),
    lit([0x10, 0x15, 0x1e], None, "status bar fallback tone ink"),
    lit([0x14, 0x16, 0x1c], None, "count pill fallback on-tone ink"),
];

fn rail_view(_: &mut ()) -> AnyView<()> {
    any(glyph_rail(vec![
        rail_item::<()>("Inbox").icon(icons::HOME).badge("3"),
        rail_item::<()>("Search").icon(icons::SEARCH),
    ])
    .selected(Some(0)))
}
fn tab_chips_view(_: &mut ()) -> AnyView<()> {
    any(tab_chips(vec![
        tab_chip::<()>("main.rs").closable(true),
        tab_chip::<()>("lib.rs"),
    ])
    .selected(Some(0))
    .show_index(true))
}
fn kbd_view(_: &mut ()) -> AnyView<()> {
    any(column()
        .child(glyph_kbd_chord(vec!["⌘".to_string(), "K".to_string()]))
        .child(glyph_kbd("Esc").muted(true)))
}
fn pill_dot_view(_: &mut ()) -> AnyView<()> {
    any(column()
        .child(count_pill_n(3).variant(BadgeVariant::Success))
        .child(count_pill_n(7).variant(BadgeVariant::Error))
        .child(status_dot(BadgeVariant::Warning).halo(true)))
}
fn section_header_view(_: &mut ()) -> AnyView<()> {
    any(column().child(section_header::<()>("Sessions").count("3").divider(true)))
}
fn search_field_view(_: &mut ()) -> AnyView<()> {
    any(column().child(glyph_search_field::<()>("abc", |_, _| {}).clearable(true)))
}
fn status_bar_view(_: &mut ()) -> AnyView<()> {
    any(column().child(glyph_status_bar(vec![
        status_segment::<()>("NORMAL").filled(BadgeVariant::Accent),
        status_segment::<()>("main").filled(BadgeVariant::Success),
        status_segment::<()>("lib.rs").muted(true),
    ])))
}
fn docked_view(_: &mut ()) -> AnyView<()> {
    any(glyph_docked(
        SizedBox(Some(300.0), Some(200.0)),
        SizedBox(Some(200.0), Some(200.0)),
    )
    .open(true)
    .width(200.0)
    .mode(GlyphDockMode::Overlay)
    .scrim(true)
    .on_request_close(|_: &mut ()| {}))
}
fn table_view(_: &mut ()) -> AnyView<()> {
    any(glyph_table(
        vec![
            table_column("Name").sortable(true),
            table_column("CPU").numeric().sortable(true),
        ],
        3,
        |row, column| table_text::<()>(format!("{row}:{column}")).muted(row == 2),
    )
    .sort(Some((0, TableSort::Ascending)))
    .selected(Some(1)))
}
fn stepper_view(_: &mut ()) -> AnyView<()> {
    any(column().child(glyph_stepper::<()>(5.0).range(0.0, 10.0).unit("pt")))
}
fn two_pane_view(_: &mut ()) -> AnyView<()> {
    any(glyph_two_pane(
        vec![
            pane_section("General").group("App"),
            pane_section("Keys").group("Security"),
        ],
        SizedBox(Some(100.0), Some(40.0)),
    )
    .selected(Some(0))
    .on_back(|_: &mut ()| {}))
}
fn avatar_view(_: &mut ()) -> AnyView<()> {
    any(column().child(
        avatar("ed")
            .size(40.0)
            .status(BadgeVariant::Success)
            .corner_badge("3"),
    ))
}
fn action_alert_view(_: &mut ()) -> AnyView<()> {
    any(column().child(
        alert_with::<()>(AlertVariant::Warning, "Careful", "Disk is almost full.")
            .action(SizedBox(Some(60.0), Some(28.0)))
            .on_dismiss(|_: &mut ()| {}),
    ))
}
fn banner_info_view(_: &mut ()) -> AnyView<()> {
    any(column().child(
        app_bar::<()>("Inbox")
            .banner(Some(banner_spec("A newer layout", BannerVariant::Info)))
            .banner_action("Dismiss", |_: &mut ()| {}),
    ))
}
fn menu_view(_: &mut ()) -> AnyView<()> {
    any(glyph_menu(
        Rect::new(20.0, 20.0, 60.0, 40.0),
        vec![
            menu_item("Rename").shortcut("F2"),
            menu_item("Duplicate").shortcut_parts(vec!["⌘".to_string(), "D".to_string()]),
        ],
    ))
}
fn palette_view(_: &mut ()) -> AnyView<()> {
    let emphasised = 0..3;
    any(command_palette::<(), _, _>(
        vec![
            PaletteItem::new("Reopen").icon(icons::REFRESH),
            PaletteItem::new("api-gateway")
                .group("Sessions")
                .glyph("$")
                .detail("main")
                .matches(vec![emphasised]),
            PaletteItem::new("Split pane")
                .group("Panes")
                .hint_keys(vec!["⌘".to_string(), "D".to_string()]),
            PaletteItem::new("Close pane").group("Panes").enabled(false),
        ],
        |_, _| {},
        |_, _| {},
    )
    .query("api")
    .highlighted(1)
    .footer(glyph_kbd("esc")))
}
fn toast_card_view(_: &mut ()) -> AnyView<()> {
    any(column().child(
        toast_spec::<()>("all checks passed")
            .title("Build finished")
            .variant(ToastVariant::Success)
            .sticky()
            .action("Logs", |_: &mut ()| {})
            .primary_action("Deploy", |_: &mut ()| {}),
    ))
}
fn side_sheet_view(_: &mut ()) -> AnyView<()> {
    any(
        glyph_side_sheet::<(), _>("Workspaces", SizedBox(Some(100.0), Some(40.0)))
            .side(GlyphSheetSide::Leading)
            .footer(SizedBox(Some(80.0), Some(28.0))),
    )
}

/// The status tone a badge variant resolves: the palette's role, else the
/// scheme's `primary`.
fn tone(t: &Theme, pick: fn(&StatusColors) -> Color) -> Color {
    status(t).map_or(scheme(t).primary, pick)
}

fn workbench_cases() -> Vec<Case> {
    vec![
        Case {
            name: "rail (selected, badge)",
            view: rail_view,
            script: just_paint,
            expect: |t| {
                let s = scheme(t);
                vec![s.primary, s.on_surface_variant, s.on_primary]
            },
        },
        Case {
            name: "tab chips (selected, closable)",
            view: tab_chips_view,
            script: just_paint,
            expect: |t| {
                let s = scheme(t);
                vec![s.surface_dim, s.primary, s.on_surface, s.outline_variant]
            },
        },
        Case {
            name: "key caps (plain and muted)",
            view: kbd_view,
            script: just_paint,
            expect: |t| vec![scheme(t).on_surface, scheme(t).on_surface_variant],
        },
        Case {
            name: "count pill and status dot",
            view: pill_dot_view,
            script: just_paint,
            expect: |t| {
                vec![
                    tone(t, |c| c.success),
                    tone(t, |c| c.warning),
                    scheme(t).error,
                    scheme(t).on_error,
                ]
            },
        },
        Case {
            name: "section header (count, divider)",
            view: section_header_view,
            script: just_paint,
            expect: |t| vec![scheme(t).on_surface_variant, scheme(t).outline_variant],
        },
        Case {
            name: "search field (clearable)",
            view: search_field_view,
            script: just_paint,
            expect: |t| {
                let s = scheme(t);
                vec![s.surface, s.outline, s.on_surface_variant]
            },
        },
        Case {
            name: "status bar (filled segments)",
            view: status_bar_view,
            script: just_paint,
            expect: |t| match status(t) {
                Some(c) => vec![
                    scheme(t).primary,
                    scheme(t).on_primary,
                    c.success,
                    c.on_success,
                ],
                None => vec![scheme(t).primary, scheme(t).on_primary],
            },
        },
        Case {
            name: "docked panel (overlay, scrim)",
            view: docked_view,
            script: open_stage,
            expect: |t| {
                let s = scheme(t);
                vec![s.surface_container_high, s.outline, s.scrim]
            },
        },
        Case {
            name: "table (sorted, selected)",
            view: table_view,
            script: just_paint,
            expect: |t| {
                let s = scheme(t);
                vec![
                    s.surface_container,
                    s.surface_container_high,
                    s.outline,
                    s.outline_variant,
                    s.primary,
                    s.on_surface,
                    s.on_surface_variant,
                ]
            },
        },
        Case {
            name: "stepper",
            view: stepper_view,
            script: just_paint,
            expect: |t| {
                let s = scheme(t);
                vec![
                    s.surface_container_high,
                    s.outline_variant,
                    s.on_surface,
                    s.on_surface_variant,
                ]
            },
        },
        Case {
            name: "two-pane (detail pane)",
            view: two_pane_view,
            script: just_paint,
            expect: |t| vec![scheme(t).primary],
        },
        Case {
            name: "avatar (status dot, corner badge)",
            view: avatar_view,
            script: just_paint,
            expect: |t| vec![tone(t, |c| c.success), scheme(t).surface, scheme(t).primary],
        },
        Case {
            name: "action alert (Warning)",
            view: action_alert_view,
            script: just_paint,
            expect: |t| match status(t) {
                Some(c) => vec![c.warning, c.warning_container],
                None => vec![scheme(t).primary, scheme(t).primary_container],
            },
        },
        Case {
            name: "app bar Info banner with action",
            view: banner_info_view,
            script: banner_script,
            expect: |t| match status(t) {
                Some(c) => vec![c.info],
                None => vec![scheme(t).tertiary],
            },
        },
        Case {
            name: "menu (shortcut caps)",
            view: menu_view,
            script: open_stage,
            expect: |t| vec![scheme(t).on_surface, scheme(t).on_surface_variant],
        },
        Case {
            name: "command palette (grouped, highlighted, typed query)",
            view: palette_view,
            script: open_palette_stage,
            expect: |t| {
                let s = scheme(t);
                vec![
                    s.surface_container_highest,
                    s.surface_container_high,
                    s.outline_variant,
                    s.primary,
                    s.on_surface,
                    s.on_surface_variant,
                ]
            },
        },
        Case {
            name: "typed toast card (actions)",
            view: toast_card_view,
            script: just_paint,
            expect: |t| {
                vec![
                    tone(t, |c| c.success),
                    scheme(t).primary,
                    scheme(t).surface_container_highest,
                ]
            },
        },
        Case {
            name: "side sheet (leading, footer)",
            view: side_sheet_view,
            script: open_stage,
            expect: |t| vec![scheme(t).scrim],
        },
    ]
}

// ---- the assertions ----------------------------------------------------------

fn run_case(case: &Case, brightness: Brightness, palette: bool) {
    check_case(case, probe(brightness, palette), brightness, palette, &[]);
}

fn check_case(
    case: &Case,
    theme: Theme,
    brightness: Brightness,
    palette: bool,
    fallbacks: &[Literal],
) {
    let expected = (case.expect)(&theme);
    let mut rig = Rig::new(theme, case.view);
    (case.script)(&mut rig);
    let label = format!("{} ({brightness:?}, palette: {palette})", case.name);
    let colors = &rig.recorded.colors;
    assert!(
        colors.iter().any(|c| is_sentinel(*c)),
        "{label}: no sentinel colour was painted"
    );
    for literal in REMOVED_LITERALS.iter().chain(fallbacks) {
        assert!(
            !colors.iter().any(|c| matches(*c, literal)),
            "{label}: the baseline literal {:02x?} ({}) was painted",
            literal.rgb,
            literal.from
        );
    }
    for want in expected {
        assert!(
            colors.iter().any(|c| same_rgb(*c, want)),
            "{label}: the theme colour {:02x?} was not painted",
            want.to_rgba8().to_u8_array()
        );
    }
}

fn run_all(brightness: Brightness, palette: bool) {
    for case in cases() {
        run_case(&case, brightness, palette);
    }
    for case in workbench_cases() {
        check_case(
            &case,
            workbench_probe(brightness, palette),
            brightness,
            palette,
            WORKBENCH_FALLBACKS,
        );
    }
}

#[test]
fn dark_theme_with_a_status_palette() {
    run_all(Brightness::Dark, true);
}

#[test]
fn light_theme_with_a_status_palette() {
    run_all(Brightness::Light, true);
}

#[test]
fn dark_theme_without_a_status_palette() {
    run_all(Brightness::Dark, false);
}

#[test]
fn light_theme_without_a_status_palette() {
    run_all(Brightness::Light, false);
}
