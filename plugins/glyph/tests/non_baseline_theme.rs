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

use std::any::Any;

use frust::authoring::scene::GlyphRun;
use frust::authoring::text::TextContext;
use frust::authoring::{
    AnyView, BezPath, InputEvent, PaintScene, PointerButton, PointerEvent, PointerPhase, any,
};
use frust::{
    Brightness, Color, ColorScheme, SizedBox, StatusColors, StatusPalette, Theme, ThemeExtensions,
    column,
};
use frust_core::{FrameTime, RenderRoot};
use frust_glyph::{
    AlertVariant, BadgeVariant, BannerVariant, GlyphInk, StatDelta, TermLine, accordion, alert,
    app_bar, badge, banner_spec, card_switcher, glyph_list, glyph_list_item, glyph_list_row,
    peer_card, stat_card, term_block, tooltip,
};
use kurbo::{Point, Size};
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

// ---- the assertions ----------------------------------------------------------

fn run_case(case: &Case, brightness: Brightness, palette: bool) {
    let theme = probe(brightness, palette);
    let expected = (case.expect)(&theme);
    let mut rig = Rig::new(theme, case.view);
    (case.script)(&mut rig);
    let label = format!("{} ({brightness:?}, palette: {palette})", case.name);
    let colors = &rig.recorded.colors;
    assert!(
        colors.iter().any(|c| is_sentinel(*c)),
        "{label}: no sentinel colour was painted"
    );
    for literal in REMOVED_LITERALS {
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
