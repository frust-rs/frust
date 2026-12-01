//! Responsive section: proves `frust::WindowMetrics` drives a
//! **structural** layout switch, not a cosmetic one — reading the window's
//! logical size at `build` time and reshaping the same demo content between a
//! single scrolling column (narrow / phone-width windows) and a two-pane
//! master/detail arrangement (wide / tablet-plus windows). This is the
//! reference idiom to copy for any section that needs to adapt to window
//! shape; keep the pattern below (read once at the top of `build`, branch on
//! one named breakpoint, never touch layout after that) rather than inventing
//! a new one per page.
//!
//! # Reading `WindowMetrics`
//!
//! `use_context::<WindowMetrics>()` returns `Option<WindowMetrics>` —
//! deliberately `Option`, not the `expect_context` panicking form, because a
//! shell that has not yet published (or a bare test harness with no shell at
//! all) is a supported state, not a bug. This page falls back to the
//! **narrow** layout whenever the context is absent, exactly the same branch
//! a genuinely narrow window takes, so there is no separate "no metrics" UI
//! to maintain.
//!
//! # The breakpoint
//!
//! [`WIDE_BREAKPOINT_PX`] is the one number this page switches on — see its
//! doc comment for where it comes from. This is a single named constant for
//! *this page*, not a general breakpoint system; a section that needs its own
//! cutoff should declare its own constant the same way rather than reaching
//! for a shared one that does not exist yet.
//!
//! # Context is not reactive
//!
//! `provide_context`/`use_context` is a plain map read (see
//! `frust_core::app::WindowMetrics`'s own doc), not a signal — a shell
//! re-providing a changed `WindowMetrics` does not itself wake anything. What
//! makes this page update live is that the shell only re-provides on an
//! actual resize, and a resize already drives the next rebuild by itself; the
//! read here just observes whatever is current on the rebuild that resize
//! triggers.
//!
//! # Orientation is derived, not platform-sourced
//!
//! [`Orientation`] is always computed from `size` (portrait when `height >=
//! width`, including the exact-square case) — no platform callback carries an
//! orientation enum. On a desktop window this means orientation flips as you
//! resize past square, independent of the width breakpoint below; that is
//! expected behavior of the derivation, not a bug in this page.
//!
//! # Window-control corner insets (iPadOS 26+ only)
//!
//! `WindowMetrics.insets.corner_insets` publishes the physical footprints of
//! the four window-control corners (the interactive control regions in the
//! corners of the window — pause button, close button, etc. on iPadOS 26+
//! windowed apps), zero on every other platform. The corners ride on every
//! rebuild like `WindowMetrics` itself, republished whenever the shell's
//! insets change (windowed ⇄ full-screen, control-style changes). A layout
//! that needs to shift content out from under these controls (like the app bar
//! in `frust_material` and `frust_glyph`) reads `corner_insets` the same way
//! as `safe_area`. This line (the g4-01 gate readout) displays the current
//! corner footprints for human verification.

use frust::{
    Axis, Color, CrossAxisAlignment, EdgeInsets, FlexView, Orientation, Padding, SizedBox, Theme,
    View, WindowMetrics, column, inflexible, row, text, use_context, wrap,
};

use crate::PlaygroundState;

/// The narrow/wide switch point, in logical px (== dp on Android, pt on iOS —
/// `WindowMetrics::size` is already density-independent). Sourced from
/// Material 3's compact/medium window-size-class boundary
/// (<https://m3.material.io/foundations/layout/applying-layout/window-size-classes>),
/// a well-known, already-vetted cutoff rather than a number invented for this
/// page. One constant for this one page — not a general breakpoint API.
const WIDE_BREAKPOINT_PX: f64 = 600.0;

/// One row of the static demo content the master/detail split below
/// reorganizes. The content itself is arbitrary — chosen only to give the two
/// layouts something to reshape — so it is fixed data, not read from
/// [`crate::PlaygroundState`].
struct Article {
    title: &'static str,
    body: &'static str,
}

const ARTICLES: [Article; 4] = [
    Article {
        title: "Retained tree",
        body: "Every build produces a View, diffed against the previous one to \
               patch the retained Widget tree — never a rebuild from scratch.",
    },
    Article {
        title: "Signals, not observers",
        body: "State is RwSignal-backed; a build that reads .get() subscribes \
               its enclosing scope, so only readers of a changed signal rerun.",
    },
    Article {
        title: "Context, not props drilling",
        body: "Theme, WindowInsets, and now WindowMetrics reach build via \
               use_context — a plain re-provided value, not a signal.",
    },
    Article {
        title: "One root, three shells",
        body: "The same Component drives desktop, Android, and iOS; each shell \
               differs only in how it drives rebuild/layout/paint and what it \
               publishes into context.",
    },
];

/// A one-line summary of the current `WindowMetrics` read (or its absence),
/// shown at the top of the page so resizing the window is visibly reflected
/// without needing to inspect anything else.
fn status_line(metrics: Option<WindowMetrics>) -> String {
    match metrics {
        Some(m) => format!(
            "WindowMetrics: {:.0}x{:.0}px @ {:.2}x scale, {} — wide breakpoint is {:.0}px",
            m.size.width,
            m.size.height,
            m.scale,
            orientation_label(m.orientation),
            WIDE_BREAKPOINT_PX,
        ),
        None => "WindowMetrics: not yet published by this shell — using the narrow fallback layout"
            .to_string(),
    }
}

/// A one-line readout of the current `WindowMetrics.insets.corner_insets`
/// (the four window-control corner footprints on iOS 26+, zero elsewhere),
/// shown under the status line so a corner-insets-driven layout can be
/// visibly verified without needing to inspect anything else.
fn corner_line(metrics: Option<WindowMetrics>) -> String {
    match metrics {
        Some(m) => {
            let c = &m.insets.corner_insets;
            format!(
                "Corner insets (window control, iPadOS 26+): TL {:.0}x{:.0}  TR {:.0}x{:.0}  BL {:.0}x{:.0}  BR {:.0}x{:.0}",
                c.top_left.width,
                c.top_left.height,
                c.top_right.width,
                c.top_right.height,
                c.bottom_left.width,
                c.bottom_left.height,
                c.bottom_right.width,
                c.bottom_right.height,
            )
        }
        None => "Corner insets: not yet published by this shell — showing fallback".to_string(),
    }
}

/// A human label for [`Orientation`] (the type itself is `Debug`, but a plain
/// word reads better inline than the derived debug form).
fn orientation_label(orientation: Orientation) -> &'static str {
    match orientation {
        Orientation::Portrait => "Portrait",
        Orientation::Landscape => "Landscape",
    }
}

/// A live "Width / number / px" readout whose three runs share one text
/// baseline: the small labels sit on the same line as the large mono number
/// instead of being centred against it, so the row demonstrates
/// `CrossAxisAlignment::Baseline` on real text.
fn baseline_readout(width: f64, muted: Color) -> impl View<PlaygroundState> {
    row()
        .gap(4.0)
        .cross_axis(CrossAxisAlignment::Baseline)
        .child(text("Width").size(12.0).color(muted))
        .child(
            text(format!("{:.0}", width))
                .size(30.0)
                .themed_mono_family(),
        )
        .child(text("px").size(12.0).color(muted))
}

/// One article's title + body, stacked — the unit both layouts below are
/// built from (the narrow column repeats it top-to-bottom; the wide detail
/// pane repeats it the same way in its own pane).
fn article_body(article: &Article, muted: Color) -> impl View<PlaygroundState> {
    Padding(
        EdgeInsets::symmetric(0.0, 8.0),
        column()
            .child(text(article.title.to_string()).size(13.0))
            .child(text(article.body.to_string()).size(11.0).color(muted))
            .cross_axis(CrossAxisAlignment::Start),
    )
}

/// Narrow layout: a single scrolling column with every article's title and
/// body stacked in order — the shape any window under [`WIDE_BREAKPOINT_PX`]
/// gets, including the `WindowMetrics`-absent fallback.
fn narrow_layout(muted: Color) -> impl View<PlaygroundState> {
    let items = ARTICLES
        .iter()
        .map(|article| inflexible(article_body(article, muted)))
        .collect();
    Padding(
        EdgeInsets::symmetric(16.0, 8.0),
        FlexView::new(Axis::Vertical, items).cross_axis(CrossAxisAlignment::Start),
    )
}

/// Wide layout's master pane: just the article titles, narrow — a table of
/// contents for the detail pane beside it.
fn master_pane() -> impl View<PlaygroundState> {
    let items = ARTICLES
        .iter()
        .map(|article| inflexible(text(article.title.to_string()).size(13.0)))
        .collect();
    Padding(
        EdgeInsets::all(16.0),
        FlexView::new(Axis::Vertical, items).cross_axis(CrossAxisAlignment::Start),
    )
}

/// Wide layout's detail pane: every article's full title + body, stacked.
fn detail_pane(muted: Color) -> impl View<PlaygroundState> {
    let items = ARTICLES
        .iter()
        .map(|article| inflexible(article_body(article, muted)))
        .collect();
    Padding(
        EdgeInsets::all(16.0),
        FlexView::new(Axis::Vertical, items).cross_axis(CrossAxisAlignment::Start),
    )
}

/// Wide layout: a two-pane master/detail split — a **structural** switch from
/// [`narrow_layout`]'s single column, not merely a padding/font tweak. Left
/// pane (flex 1) is the titles-only master list; right pane (flex 2, wider)
/// is the full detail content, side by side.
fn wide_layout(muted: Color) -> impl View<PlaygroundState> {
    row().flex(1, master_pane()).flex(2, detail_pane(muted))
}

/// Number of chips in the page's Wrap demo.
const CHIP_COUNT: usize = 20;

/// See the page-fn contract in [`crate::pages`].
pub fn page(_state: &PlaygroundState) -> impl View<PlaygroundState> {
    // Live theme read for the muted caption color, the same pattern every
    // other section page uses.
    let theme = use_context::<Theme>().unwrap_or_else(frust_material::baseline);
    let muted = theme.scheme().on_surface_variant;

    // The primitive under test. `None` is a supported state (shell hasn't
    // published yet, or no shell at all in a test harness) — fall back to the
    // narrow layout rather than `expect_context`/panicking.
    let metrics = use_context::<WindowMetrics>();
    let is_wide = metrics
        .map(|m| m.size.width >= WIDE_BREAKPOINT_PX)
        .unwrap_or(false);

    // A wrapping run of chips: on a narrow window they flow onto several
    // lines, on a wide one onto fewer.
    let mut chips = wrap::<PlaygroundState>().spacing(8.0).run_spacing(8.0);
    for index in 1..=CHIP_COUNT {
        chips = chips.child(Padding(
            EdgeInsets::symmetric(10.0, 4.0),
            text(format!("Chip {index}")).size(11.0).color(muted),
        ));
    }

    column()
        .child(Padding(
            EdgeInsets::symmetric(16.0, 12.0),
            column()
                .child(text("Responsive").size(24.0))
                .child(
                    text(
                        "Structurally reshapes between a single column and a two-pane \
                         master/detail split, driven by WindowMetrics read live in build. \
                         Resize the window across the breakpoint below to see it switch.",
                    )
                    .size(11.0)
                    .color(muted),
                )
                .child(SizedBox(None, Some(6.0)))
                .child(text(status_line(metrics)).size(10.5).color(muted))
                .child(text(corner_line(metrics)).size(10.5).color(muted))
                .child(frust::either(
                    metrics.is_some(),
                    || baseline_readout(metrics.map_or(0.0, |m| m.size.width), muted),
                    || SizedBox(None, Some(0.0)),
                ))
                .child(
                    text(
                        "Orientation is derived from size (portrait when height >= width), \
                         never platform-sourced — on a desktop window it flips as you resize \
                         past square, independent of the breakpoint above. Expected, not a bug.",
                    )
                    .size(10.0)
                    .color(muted),
                )
                .cross_axis(CrossAxisAlignment::Start),
        ))
        .child(frust::either(
            is_wide,
            || wide_layout(muted),
            || narrow_layout(muted),
        ))
        .child(Padding(
            EdgeInsets::symmetric(16.0, 8.0),
            column()
                .child(text("Wrap").size(13.0))
                .child(chips)
                .cross_axis(CrossAxisAlignment::Start),
        ))
        .cross_axis(CrossAxisAlignment::Start)
}
