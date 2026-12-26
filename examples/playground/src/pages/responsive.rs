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
//!
//! # Display features and the vertical-bar edge (foldables, iPhone Duo)
//!
//! `WindowMetrics.insets.display_features` lists the folds and cutouts the
//! platform reports, in window coordinates; `vertical_bar_edge` says which side
//! the platform puts its vertical bars on. Three readout lines show them: the
//! bar edge, the feature count, and one line per feature (`fold` or `cutout`,
//! its `x,y WxH` bounds, `active` or `inactive`). While a fold is active a
//! translucent band is drawn over its bounds so a screenshot shows where the
//! hinge is. The band is painted by [`FoldBandWidget`], a transparent wrapper
//! around the page that reports exactly the page's size, so the band takes no
//! part in layout (a stack or a window-sized canvas would grow the page and its
//! scroll extent to the window). It paints the page, then the fold's window-space
//! bounds clipped to its own box; it hit-tests nothing and publishes no
//! accessibility node. It is always in the tree and takes the fold's bounds as an
//! `Option` (`None` paints no band), so the page keeps its element when a fold
//! turns active or inactive; it repaints whenever the bounds change. The overlay portal is not used:
//! the facade only anchors a floated surface to its owner's own bounds, never to
//! a window rect. Any device on iOS 27.1 or later may report cutouts (an ordinary
//! iPhone reports its status-area cutout); only a folding iPhone reports a fold.
//! Android reports folds and cutouts too. The vertical-bar edge is iOS-only
//! (`none` elsewhere), and desktop and web report no features.
//!
//! Below those lines the readout adds the window's size class (`size class:`),
//! the fold posture (`posture:`, `none` without an active fold), the first fold
//! whether active or not (`fold:`, or `fold: none`), and one `cutout:` row per
//! cutout. Each cutout rect is also outlined with a thin stroke in the same
//! overlay layer as the fold band, clipped to the page's own box.
//!
//! # Two pane demo
//!
//! Below the readout, a [`TWO_PANE_H`]-tall box holds `frust::two_pane` with its
//! default settings: two tinted blocks labelled `pane: first` and `pane: second`.
//! An active fold crossing the box splits it there; otherwise both panes show
//! from 840 px of the box's own width, and `pane: first` alone below that.
//!
//! The shell scrolls every page, so the box has no stable window position, which
//! `two_pane` is meant to have: the scroll offset decides whether a horizontal
//! fold crosses the box at all, and while a fold is active the split follows a
//! scroll one frame late. That is acceptable in a demo; an app gives `two_pane` a
//! page-level place outside any scroll view.

use frust::authoring::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent, LayoutCtx,
    PaintCtx, PaintScene, SemanticsCtx, Widget, build_child, rebuild_child, route_event_single,
    teardown_child,
};
use frust::kurbo::{Point, Rect, Size};
use frust::{
    Axis, Color, CrossAxisAlignment, DisplayFeature, DisplayFeatureKind, EdgeInsets, FlexView,
    FoldPosture, Orientation, Padding, SizedBox, Theme, VerticalBarEdge, View, WindowInsets,
    WindowMetrics, column, container, inflexible, row, text, two_pane, use_context, wrap,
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

/// The side the platform puts its vertical bars on, as a plain word.
fn bar_edge_label(edge: VerticalBarEdge) -> &'static str {
    match edge {
        VerticalBarEdge::None => "none",
        VerticalBarEdge::Left => "left",
        VerticalBarEdge::Right => "right",
    }
}

/// One display feature as `fold 455.5,0.0 40.0x669.0 active`: its kind, its
/// window-space `x,y` and `WxH` (one decimal place), then active or inactive.
fn display_feature_line(feature: &DisplayFeature) -> String {
    let kind = match feature.kind {
        DisplayFeatureKind::Fold => "fold",
        DisplayFeatureKind::Cutout => "cutout",
    };
    let state = if feature.active { "active" } else { "inactive" };
    format!("{kind} {} {state}", bounds_text(feature.bounds))
}

/// A window-space rect as `x,y WxH`, one decimal place.
fn bounds_text(bounds: Rect) -> String {
    format!(
        "{:.1},{:.1} {:.1}x{:.1}",
        bounds.x0,
        bounds.y0,
        bounds.width(),
        bounds.height(),
    )
}

/// The window's size class as `size class: <width> x <height>`, using the
/// variant names (`Compact`, `Medium`, `Expanded`, `Large`, `ExtraLarge`).
fn size_class_line(metrics: &WindowMetrics) -> String {
    let class = metrics.size_class();
    format!("size class: {:?} x {:?}", class.width, class.height)
}

/// The fold posture as `posture: tabletop`, `posture: book` or `posture: none`
/// (no active fold).
fn posture_line(insets: &WindowInsets) -> String {
    let posture = match insets.display_features.posture() {
        Some(FoldPosture::Tabletop) => "tabletop",
        Some(FoldPosture::Book) => "book",
        None => "none",
    };
    format!("posture: {posture}")
}

/// The first fold, active or not, as `fold: x,y WxH active=<bool>
/// horizontal=<bool>`, or `fold: none` when the platform reports no fold.
fn fold_line(insets: &WindowInsets) -> String {
    match insets.display_features.fold() {
        Some(fold) => format!(
            "fold: {} active={} horizontal={}",
            bounds_text(fold.bounds),
            fold.active,
            fold.is_horizontal(),
        ),
        None => "fold: none".to_string(),
    }
}

/// The window-shape readout: the size class, the posture, the fold, then one
/// `cutout: x,y WxH` row per cutout.
fn window_shape_lines(metrics: &WindowMetrics) -> Vec<String> {
    let insets = &metrics.insets;
    let mut lines = vec![
        size_class_line(metrics),
        posture_line(insets),
        fold_line(insets),
    ];
    lines.extend(
        insets
            .display_features
            .cutouts()
            .map(|cutout| format!("cutout: {}", bounds_text(cutout.bounds))),
    );
    lines
}

/// The display-feature readout: the bar edge, the feature count, then one line
/// per feature (none of those when the platform reports no features).
fn display_feature_lines(insets: &WindowInsets) -> Vec<String> {
    let mut lines = vec![
        format!(
            "vertical bar edge: {}",
            bar_edge_label(insets.vertical_bar_edge)
        ),
        format!("display features: {}", insets.display_features.len()),
    ];
    lines.extend(insets.display_features.iter().map(display_feature_line));
    lines
}

/// The fold band's colour: a fixed translucent orange. It is a diagnostic
/// marker meant to read the same in light and dark themes, so it is deliberately
/// not a theme role.
const BAND_COLOR: Color = Color::new([1.0, 0.6, 0.0, 0.25]);

/// The cutout outline's colour: an opaque cyan, distinct from the band so the
/// two never read as one mark.
const CUTOUT_COLOR: Color = Color::new([0.0, 0.8, 1.0, 1.0]);

/// The cutout outline's stroke width, in logical px.
const CUTOUT_STROKE_WIDTH: f64 = 1.0;

/// The part of a window-space `bounds` (the fold's or a cutout's) that lies
/// inside `area` (the wrapper's own window-space box), or `None` when they do
/// not overlap.
fn clip_to_area(bounds: Rect, area: Rect) -> Option<Rect> {
    let rect = bounds.intersect(area);
    (rect.width() > 0.0 && rect.height() > 0.0).then_some(rect)
}

/// A rect's four edges as bit patterns, for an exact change check.
fn rect_bits(rect: Rect) -> [u64; 4] {
    [
        rect.x0.to_bits(),
        rect.y0.to_bits(),
        rect.x1.to_bits(),
        rect.y1.to_bits(),
    ]
}

/// Whether two rect lists hold the same rects, compared by bit pattern.
fn same_rects(a: &[Rect], b: &[Rect]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| rect_bits(*a) == rect_bits(*b))
}

/// Outlines `rect` with four thin strokes, in the overlay layer.
fn outline_rect(scene: &mut dyn PaintScene, rect: Rect) {
    let corners = [
        Point::new(rect.x0, rect.y0),
        Point::new(rect.x1, rect.y0),
        Point::new(rect.x1, rect.y1),
        Point::new(rect.x0, rect.y1),
    ];
    for (from, to) in corners.iter().zip(corners.iter().cycle().skip(1)) {
        scene.stroke_line(*from, *to, CUTOUT_STROKE_WIDTH, CUTOUT_COLOR);
    }
}

/// The page, plus a translucent band painted over the active fold and an
/// outline around each cutout. See the module docs: the wrapper's size is the
/// child's size, so the band and outlines never take part in layout.
struct FoldBandView<V> {
    child: V,
    /// The active fold's window-space bounds, or `None` for no band.
    bounds: Option<Rect>,
    /// Every cutout's window-space bounds, outlined when they meet the page.
    cutouts: Vec<Rect>,
}

/// The retained half of [`FoldBandView`].
struct FoldBandWidget {
    child: ChildPod,
    bounds: Option<Rect>,
    cutouts: Vec<Rect>,
}

impl<State: 'static, V: View<State>> View<State> for FoldBandView<V> {
    type Element = FoldBandWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> FoldBandWidget {
        FoldBandWidget {
            child: build_child(&self.child, ctx),
            bounds: self.bounds,
            cutouts: self.cutouts.clone(),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut FoldBandWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        // Compared by bit pattern so a moved fold or cutout always repaints,
        // even when the window (and so the page) keeps its size.
        if self.bounds.map(rect_bits) != prev.bounds.map(rect_bits)
            || !same_rects(&self.cutouts, &prev.cutouts)
        {
            element.bounds = self.bounds;
            element.cutouts.clone_from(&self.cutouts);
            flags |= ChangeFlags::PAINT;
        }
        flags | rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut FoldBandWidget, ctx: &mut BuildCtx<'_>) {
        teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl Widget for FoldBandWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        // Transparent: exactly the child's size, so the band changes no layout.
        let size = self.child.layout_child(ctx, bc);
        self.child.set_origin(Point::ZERO);
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.child.paint_child(ctx, scene);
        let area = Rect::from_origin_size(ctx.origin(), ctx.size());
        if let Some(rect) = self.bounds.and_then(|bounds| clip_to_area(bounds, area)) {
            scene.fill_rect(
                Point::new(rect.x0, rect.y0),
                Size::new(rect.width(), rect.height()),
                BAND_COLOR,
            );
        }
        for rect in self
            .cutouts
            .iter()
            .filter_map(|cutout| clip_to_area(*cutout, area))
        {
            outline_rect(scene, rect);
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // Forward the page only; the band publishes nothing.
        self.child.semantics_child(ctx);
    }

    fn baseline(&self) -> Option<f64> {
        self.child.baseline_in_parent()
    }

    // The band is never a hit target; only the page beneath receives input.
    fn hit_test_self(&self) -> bool {
        false
    }

    // The page is this widget's one pod; the tree walk (inspector, tooling)
    // reaches it only through here.
    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        visitor(&self.child);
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

/// Height of the two-pane demo's box, in logical px: `two_pane` fills its
/// constraints, so it needs a bounded height inside the shell's scroll view.
const TWO_PANE_H: f64 = 240.0;

/// One pane of the two-pane demo: a tinted block with its name at the top.
fn pane(name: &'static str, tint: Color, ink: Color) -> impl View<PlaygroundState> {
    container(Padding(
        EdgeInsets::all(12.0),
        text(format!("pane: {name}")).size(13.0).color(ink),
    ))
    .fill(tint)
}

/// The two-pane demo. See the module docs for what it shows, and why an app
/// should not put a `two_pane` in a scroll view as this page does.
fn two_pane_demo(theme: &Theme) -> impl View<PlaygroundState> + use<> {
    let scheme = theme.scheme();
    SizedBox::<PlaygroundState>(None, Some(TWO_PANE_H)).child(two_pane(
        pane(
            "first",
            scheme.secondary_container,
            scheme.on_secondary_container,
        ),
        pane(
            "second",
            scheme.tertiary_container,
            scheme.on_tertiary_container,
        ),
    ))
}

/// Number of chips in the page's Wrap demo.
const CHIP_COUNT: usize = 20;

/// See the page-fn contract in [`crate::pages`].
pub fn page(_state: &PlaygroundState) -> impl View<PlaygroundState> + use<> {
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

    // Display features: a readout block for the bar edge and every feature, and
    // a band over the active fold (the only one that paints anything). Both use
    // the window size and insets read above, so a fold appears on the same
    // rebuild that reports it.
    let mut feature_readout = column::<PlaygroundState>().cross_axis(CrossAxisAlignment::Start);
    if let Some(m) = metrics {
        for line in display_feature_lines(&m.insets)
            .into_iter()
            .chain(window_shape_lines(&m))
        {
            feature_readout = feature_readout.child(text(line).size(10.5).color(muted));
        }
    }
    let fold_bounds = metrics
        .and_then(|m| m.insets.display_features.active_fold())
        .map(|fold| fold.bounds);
    let cutout_bounds: Vec<Rect> = metrics
        .map(|m| {
            m.insets
                .display_features
                .cutouts()
                .map(|cutout| cutout.bounds)
                .collect()
        })
        .unwrap_or_default();

    let page = column()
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
                .child(feature_readout)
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
        .child(Padding(
            EdgeInsets::symmetric(16.0, 8.0),
            column()
                .child(text("Two pane").size(13.0))
                .child(two_pane_demo(&theme))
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
        .cross_axis(CrossAxisAlignment::Start);

    // The wrapper is always present so the page keeps its element when a fold
    // turns active or inactive; `None` paints no band.
    FoldBandView {
        child: page,
        bounds: fold_bounds,
        cutouts: cutout_bounds,
    }
}

#[cfg(test)]
mod tests {
    use std::any::Any;
    use std::sync::Arc;

    use frust::authoring::PaintScene;
    use frust::kurbo::Affine;
    use frust::{Brightness, DisplayFeatures, Theme, provide_context};
    use frust_core::{FrameTime, RenderRoot, WidgetId};
    use frust_reactive::ReactiveRuntime;
    use frust_text::TextContext;
    use reactive_graph::owner::Owner;

    use super::*;

    /// A window wide enough for the wide layout, with a vertical fold at x 455.5.
    const WINDOW: Size = Size::new(900.0, 700.0);

    fn fold(active: bool) -> DisplayFeature {
        DisplayFeature::new(
            Rect::new(455.5, 0.0, 495.5, 669.0),
            DisplayFeatureKind::Fold,
        )
        .with_active(active)
    }

    fn cutout() -> DisplayFeature {
        DisplayFeature::new(
            Rect::new(382.0, 0.0, 466.0, 174.0),
            DisplayFeatureKind::Cutout,
        )
        .with_active(false)
    }

    /// A scene that records every `fill_rect` it receives and ignores the rest.
    #[derive(Default)]
    struct RecordingScene {
        fills: Vec<(Point, Size, Color)>,
        strokes: Vec<(Point, Point, Color)>,
    }

    impl PaintScene for RecordingScene {
        fn fill_rect(&mut self, origin: Point, size: Size, color: Color) {
            self.fills.push((origin, size, color));
        }
        fn stroke_line(&mut self, p0: Point, p1: Point, _width: f64, color: Color) {
            self.strokes.push((p0, p1, color));
        }
        fn fill_rounded_rect(&mut self, _origin: Point, _size: Size, _radius: f64, _color: Color) {}
        fn draw_text(&mut self, _origin: Point, _text: &str) {}
        fn push_layer(&mut self, _origin: Point, _size: Size, _alpha: f32) {}
        fn pop_layer(&mut self) {}
        fn push_transform(&mut self, _transform: Affine) {}
        fn pop_transform(&mut self) {}
    }

    /// What one headless frame of the page produced.
    struct Frame {
        /// Every text value the frame publishes.
        text: Vec<String>,
        /// Every `fill_rect` in the band's colour.
        band_fills: Vec<(Point, Size)>,
        /// Every `stroke_line` in the cutout outline's colour.
        cutout_strokes: Vec<(Point, Point)>,
        /// The page's layout: widget type and window-space bounds, in tree order,
        /// without the band wrapper or what is inside the two-pane demo, which
        /// a fold does rearrange.
        layout: Vec<(&'static str, Rect)>,
        /// The ids of every node but the band wrapper, in tree order.
        ids: Vec<WidgetId>,
        /// The id of the band wrapper, the render root's widget.
        wrapper_id: WidgetId,
        /// The two-pane demo's own box.
        two_pane: Rect,
        /// Each `pane:` label the frame publishes, with its bounds.
        panes: Vec<(String, Rect)>,
    }

    /// Headless frames of the page in a `WINDOW` window, one per entry of
    /// `insets`, all through one render root (so later frames are rebuilds of
    /// the first).
    fn frames(insets: &[WindowInsets]) -> Vec<Frame> {
        frames_in(WINDOW, insets)
    }

    /// [`frames`] in a window of `window`'s size.
    fn frames_in(window: Size, insets: &[WindowInsets]) -> Vec<Frame> {
        let _ = ReactiveRuntime::init(Arc::new(|| {}));
        let owner = Owner::new();
        owner.set();
        let theme = Theme::builder(frust_material::baseline())
            .brightness(Brightness::Light)
            .build();
        provide_context(theme.clone());
        let mut state = PlaygroundState::new();
        let mut root = RenderRoot::new();
        root.set_theme(Box::new(theme));
        let mut tcx = TextContext::new();
        let mut build = |state: &mut PlaygroundState| page(state);
        insets
            .iter()
            .map(|insets| {
                provide_context(WindowMetrics::new(window, 1.0, *insets));
                root.set_insets(*insets);
                root.rebuild(&mut build, &mut state);
                let tcx: &mut dyn Any = &mut tcx;
                root.layout_with_text(window, tcx);
                let mut scene = RecordingScene::default();
                root.paint(&mut scene, FrameTime::from_nanos(16_000_000));
                let nodes = root.inspect();
                let demo = nodes
                    .iter()
                    .position(|node| node.type_name.ends_with("::TwoPaneWidget"))
                    .expect("the demo is in the tree");
                let demo_end = nodes[demo + 1..]
                    .iter()
                    .position(|node| node.depth <= nodes[demo].depth)
                    .map_or(nodes.len(), |after| demo + 1 + after);
                Frame {
                    text: root
                        .semantics()
                        .nodes
                        .iter()
                        .filter_map(|(_, node)| node.value().map(|v| v.to_string()))
                        .collect(),
                    band_fills: scene
                        .fills
                        .iter()
                        .filter(|(_, _, color)| *color == BAND_COLOR)
                        .map(|(origin, size, _)| (*origin, *size))
                        .collect(),
                    cutout_strokes: scene
                        .strokes
                        .iter()
                        .filter(|(_, _, color)| *color == CUTOUT_COLOR)
                        .map(|(from, to, _)| (*from, *to))
                        .collect(),
                    layout: nodes
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| !(demo + 1..demo_end).contains(i))
                        .map(|(_, node)| node)
                        .filter(|node| !node.type_name.ends_with("::FoldBandWidget"))
                        .map(|node| (node.type_name, node.bounds))
                        .collect(),
                    two_pane: nodes[demo].bounds,
                    panes: root
                        .semantics()
                        .nodes
                        .iter()
                        .filter(|(_, node)| node.value().is_some_and(|v| v.starts_with("pane: ")))
                        .map(|(_, node)| {
                            let b = node.bounds().expect("a laid-out label has bounds");
                            let bounds = Rect::new(b.x0, b.y0, b.x1, b.y1);
                            (node.value().unwrap_or_default().to_string(), bounds)
                        })
                        .collect(),
                    ids: nodes
                        .iter()
                        .filter(|node| !node.type_name.ends_with("::FoldBandWidget"))
                        .map(|node| node.id)
                        .collect(),
                    wrapper_id: nodes
                        .iter()
                        .find(|node| node.type_name.ends_with("::FoldBandWidget"))
                        .expect("the band wrapper is always in the tree")
                        .id,
                }
            })
            .collect()
    }

    /// One headless frame of the page published with `insets`.
    fn frame(insets: WindowInsets) -> Frame {
        frames(&[insets]).remove(0)
    }

    fn with_fold(bounds: Rect, active: bool) -> WindowInsets {
        WindowInsets::default().with_display_features(DisplayFeatures::from_slice(&[
            DisplayFeature::new(bounds, DisplayFeatureKind::Fold).with_active(active),
        ]))
    }

    #[test]
    fn fold_line_names_bounds_state_and_bar_edge() {
        let insets = WindowInsets::default()
            .with_display_features(DisplayFeatures::from_slice(&[fold(true)]))
            .with_vertical_bar_edge(VerticalBarEdge::Right);
        let lines = display_feature_lines(&insets);
        assert_eq!(lines[0], "vertical bar edge: right");
        assert_eq!(lines[1], "display features: 1");
        assert_eq!(lines[2], "fold 455.5,0.0 40.0x669.0 active");
        assert_eq!(lines.len(), 3);
    }

    #[test]
    fn cutout_line_is_inactive_when_flagged() {
        assert_eq!(
            display_feature_line(&cutout()),
            "cutout 382.0,0.0 84.0x174.0 inactive"
        );
    }

    #[test]
    fn defaults_read_none_and_zero_features() {
        let lines = display_feature_lines(&WindowInsets::default());
        assert_eq!(lines, ["vertical bar edge: none", "display features: 0"]);
    }

    #[test]
    fn clip_to_area_is_the_part_of_the_fold_inside_the_area() {
        let bounds = Rect::new(455.5, 0.0, 495.5, 669.0);
        let area = Rect::new(0.0, 0.0, 900.0, 600.0);
        assert_eq!(
            clip_to_area(bounds, area),
            Some(Rect::new(455.5, 0.0, 495.5, 600.0))
        );
        assert_eq!(
            clip_to_area(bounds, Rect::new(0.0, 0.0, 400.0, 600.0)),
            None
        );
    }

    #[test]
    fn active_fold_paints_exactly_one_band_at_its_rect() {
        let fold_rect = Rect::new(455.5, 0.0, 495.5, 100.0);
        let frame = frame(with_fold(fold_rect, true));
        assert_eq!(
            frame.band_fills,
            [(Point::new(455.5, 0.0), Size::new(40.0, 100.0))]
        );
    }

    #[test]
    fn band_is_clipped_to_the_page() {
        let fold_rect = Rect::new(455.5, 0.0, 495.5, 5000.0);
        let frame = frame(with_fold(fold_rect, true));
        // The page's own box in this (active) frame: the first non-wrapper node.
        let page_box = frame.layout[0].1;
        assert!(
            page_box.height() < 5000.0,
            "the page took the fold's height"
        );
        assert_eq!(frame.band_fills.len(), 1);
        let (origin, size) = frame.band_fills[0];
        assert_eq!(
            Rect::from_origin_size(origin, size),
            fold_rect.intersect(page_box)
        );
    }

    #[test]
    fn no_band_without_an_active_fold() {
        let rect = Rect::new(455.5, 0.0, 495.5, 100.0);
        assert!(frame(WindowInsets::default()).band_fills.is_empty());
        assert!(frame(with_fold(rect, false)).band_fills.is_empty());
        let cutout_only =
            WindowInsets::default().with_display_features(DisplayFeatures::from_slice(&[cutout()]));
        assert!(frame(cutout_only).band_fills.is_empty());
    }

    #[test]
    fn band_follows_the_fold_when_it_moves_with_the_window_size_unchanged() {
        let first = Rect::new(100.0, 0.0, 140.0, 100.0);
        let moved = Rect::new(300.0, 0.0, 340.0, 100.0);
        let frames = frames(&[
            with_fold(first, true),
            with_fold(moved, true),
            WindowInsets::default(),
        ]);
        assert_eq!(
            frames[0].band_fills,
            [(Point::new(100.0, 0.0), Size::new(40.0, 100.0))]
        );
        assert_eq!(
            frames[1].band_fills,
            [(Point::new(300.0, 0.0), Size::new(40.0, 100.0))]
        );
        assert!(frames[2].band_fills.is_empty());
    }

    #[test]
    fn an_active_fold_leaves_the_page_layout_untouched() {
        // The same fold reported inactive publishes the same readout lines, so
        // the only difference between the two pages is the band. The wrapper is
        // in both trees, so the two layouts line up node for node.
        let rect = Rect::new(455.5, 0.0, 495.5, 5000.0);
        let active = frame(with_fold(rect, true));
        let inactive = frame(with_fold(rect, false));
        assert_eq!(active.layout[0], inactive.layout[0], "page box changed");
        assert!(active.layout[0].1.height() < 5000.0);
        // Every non-text widget keeps its type and box. Text boxes are left out
        // because the words `active` and `inactive` differ in width; the one
        // other box that shrink-wraps those texts (the readout column) may
        // differ in its right edge only.
        let widgets = |layout: &[(&'static str, Rect)]| {
            layout
                .iter()
                .filter(|(name, _)| !name.contains("TextWidget"))
                .map(|(name, r)| (*name, *r))
                .collect::<Vec<_>>()
        };
        let (a, i) = (widgets(&active.layout), widgets(&inactive.layout));
        assert_eq!(a.len(), i.len());
        let mut shrink_wrapped = 0;
        for ((name, ar), (_, ir)) in a.iter().zip(&i) {
            if ar == ir {
                continue;
            }
            shrink_wrapped += 1;
            assert_eq!(
                (ar.x0, ar.y0, ar.y1),
                (ir.x0, ir.y0, ir.y1),
                "{name} moved or changed height"
            );
        }
        assert!(
            shrink_wrapped <= 1,
            "more than the readout column changed width: {a:?} vs {i:?}"
        );
    }

    #[test]
    fn the_page_keeps_its_element_when_a_fold_comes_and_goes() {
        let rect = Rect::new(455.5, 0.0, 495.5, 100.0);
        let frames = frames(&[
            WindowInsets::default(),
            with_fold(rect, true),
            WindowInsets::default(),
        ]);
        assert!(frames[0].band_fills.is_empty());
        assert_eq!(
            frames[1].band_fills,
            [(Point::new(455.5, 0.0), Size::new(40.0, 100.0))]
        );
        assert!(frames[2].band_fills.is_empty());
        // The wrapper and the page's first widgets keep their ids across the
        // switches (a remount would allocate new ones). The fold's own readout
        // line adds a widget in the middle frame, so compare the leading nodes.
        assert_eq!(frames[0].wrapper_id, frames[1].wrapper_id);
        assert_eq!(frames[0].wrapper_id, frames[2].wrapper_id);
        assert_eq!(frames[0].ids[..3], frames[1].ids[..3], "page remounted");
        // Back to no fold, the whole tree is the first frame's, node for node.
        assert_eq!(frames[0].ids, frames[2].ids, "page remounted");
        assert_eq!(frames[0].layout, frames[2].layout);
    }

    #[test]
    fn page_publishes_fold_readout_with_right_bar_edge() {
        let insets = WindowInsets::default()
            .with_display_features(DisplayFeatures::from_slice(&[fold(true)]))
            .with_vertical_bar_edge(VerticalBarEdge::Right);
        let published = frame(insets).text;
        assert!(
            published.iter().any(|v| v == "vertical bar edge: right"),
            "bar edge line missing: {published:?}"
        );
        assert!(
            published
                .iter()
                .any(|v| v == "fold 455.5,0.0 40.0x669.0 active"),
            "fold line missing: {published:?}"
        );
    }

    #[test]
    fn page_without_features_reads_none_and_zero() {
        let published = frame(WindowInsets::default()).text;
        assert!(published.iter().any(|v| v == "vertical bar edge: none"));
        assert!(published.iter().any(|v| v == "display features: 0"));
    }

    fn metrics(width: f64, height: f64, insets: WindowInsets) -> WindowMetrics {
        WindowMetrics::new(Size::new(width, height), 1.0, insets)
    }

    #[test]
    fn size_class_line_follows_the_logical_size() {
        let insets = WindowInsets::default();
        assert_eq!(
            size_class_line(&metrics(500.0, 400.0, insets)),
            "size class: Compact x Compact"
        );
        assert_eq!(
            size_class_line(&metrics(600.0, 480.0, insets)),
            "size class: Medium x Medium"
        );
        assert_eq!(
            size_class_line(&metrics(900.0, 700.0, insets)),
            "size class: Expanded x Medium"
        );
    }

    #[test]
    fn posture_and_fold_lines_describe_the_fold() {
        let none = WindowInsets::default();
        assert_eq!(posture_line(&none), "posture: none");
        assert_eq!(fold_line(&none), "fold: none");

        let book = with_fold(Rect::new(455.5, 0.0, 495.5, 669.0), true);
        assert_eq!(posture_line(&book), "posture: book");
        assert_eq!(
            fold_line(&book),
            "fold: 455.5,0.0 40.0x669.0 active=true horizontal=false"
        );

        let tabletop = with_fold(Rect::new(0.0, 300.0, 900.0, 340.0), true);
        assert_eq!(posture_line(&tabletop), "posture: tabletop");
        assert_eq!(
            fold_line(&tabletop),
            "fold: 0.0,300.0 900.0x40.0 active=true horizontal=true"
        );

        // An inactive fold is still named, but it sets no posture.
        let inactive = with_fold(Rect::new(455.5, 0.0, 495.5, 669.0), false);
        assert_eq!(posture_line(&inactive), "posture: none");
        assert_eq!(
            fold_line(&inactive),
            "fold: 455.5,0.0 40.0x669.0 active=false horizontal=false"
        );
    }

    #[test]
    fn window_shape_lines_add_one_row_per_cutout() {
        let insets = WindowInsets::default()
            .with_display_features(DisplayFeatures::from_slice(&[cutout(), fold(true)]));
        assert_eq!(
            window_shape_lines(&metrics(900.0, 700.0, insets)),
            [
                "size class: Expanded x Medium",
                "posture: book",
                "fold: 455.5,0.0 40.0x669.0 active=true horizontal=false",
                "cutout: 382.0,0.0 84.0x174.0",
            ]
        );
    }

    #[test]
    fn cutout_is_outlined_clipped_to_the_page_box() {
        let rect = Rect::new(382.0, 0.0, 466.0, 174.0);
        let insets =
            WindowInsets::default().with_display_features(DisplayFeatures::from_slice(&[cutout()]));
        let frame = frame(insets);
        let page_box = frame.layout[0].1;
        let clipped = clip_to_area(rect, page_box).expect("the cutout meets the page");
        assert_eq!(frame.cutout_strokes.len(), 4, "one stroke per edge");
        let on_clipped = |p: &Point| {
            p.x >= clipped.x0 && p.x <= clipped.x1 && p.y >= clipped.y0 && p.y <= clipped.y1
        };
        for (from, to) in &frame.cutout_strokes {
            assert!(on_clipped(from) && on_clipped(to), "stroke leaves the page");
        }
        // The cutout is an outline only: it paints no band.
        assert!(frame.band_fills.is_empty());
    }

    #[test]
    fn no_cutout_outline_without_cutouts() {
        let frame = frame(with_fold(Rect::new(455.5, 0.0, 495.5, 100.0), true));
        assert!(frame.cutout_strokes.is_empty());
    }

    #[test]
    fn the_two_pane_demo_splits_at_a_fold_crossing_it() {
        // The split follows the box's window position one frame late, so each
        // arrangement is read from its second frame.
        let vertical = with_fold(Rect::new(300.0, 0.0, 320.0, 5000.0), true);
        let split = frames(&[vertical, vertical]).remove(1);
        let demo = split.two_pane;
        assert_eq!(demo.height(), TWO_PANE_H);
        let names = |frame: &Frame| {
            let names: Vec<String> = frame.panes.iter().map(|(name, _)| name.clone()).collect();
            names
        };
        assert_eq!(names(&split), ["pane: first", "pane: second"]);
        assert!(split.panes[0].1.x1 <= 300.0, "{:?}", split.panes);
        assert_eq!(split.panes[1].1.x0, 320.0 + 12.0, "at the fold's far edge");

        let middle = demo.center().y;
        let horizontal = with_fold(Rect::new(0.0, middle, 900.0, middle + 10.0), true);
        let split = frames(&[horizontal, horizontal]).remove(1);
        assert_eq!(names(&split), ["pane: first", "pane: second"]);
        assert!(split.panes[0].1.y1 <= middle, "{:?}", split.panes);
        assert!(split.panes[1].1.y0 >= middle + 10.0, "{:?}", split.panes);
        assert_eq!(split.panes[0].1.x0, split.panes[1].1.x0);
    }

    #[test]
    fn the_two_pane_demo_shows_only_the_first_pane_below_840_without_a_fold() {
        // A window narrower than 840 px and no fold: the second pane is not
        // published. Read from the second frame, as in the fold test above.
        let narrow = Size::new(600.0, 700.0);
        let plain = WindowInsets::default();
        let split = frames_in(narrow, &[plain, plain]).remove(1);
        let names: Vec<&str> = split.panes.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["pane: first"]);
    }
}
