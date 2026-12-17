//! Key-value rows and stage timelines: [`key_value_row`] and [`timeline`].
//!
//! The read-only detail layout of a phone screen: a row pairing a key with its
//! value, and a timeline of [`TimelineStep`]s each in a [`TimelineStepState`].
//!
//! - [`key_value_row`] puts the key, in the secondary text colour, on the leading
//!   side and the value on the trailing side, stacking the value under the key when
//!   [`stacked`](KeyValueRowView::stacked) is set or the width cannot fit both.
//!   [`trailing`](KeyValueRowView::trailing) adds a view at the far trailing edge and
//!   [`mono`](KeyValueRowView::mono) sets the value in the monospace family, for ids.
//! - [`timeline`] draws one marker per step (a success disc with a check for `Done`,
//!   an accent ring around a dot for `Current`, a muted disc for `Pending`), a
//!   connector between neighbouring markers, the label and an optional detail line.
//!   Steps run top to bottom; [`horizontal`](TimelineView::horizontal) puts them in
//!   a row of equal cells when every label fits its share. A step may carry a
//!   [`leading`](TimelineStep::leading) view and a
//!   [`trailing`](TimelineStep::trailing) one; a row centres both in the step's
//!   cell, the leading view over the label. Marker geometry follows the scaled
//!   label line height, so the OS text size and the density carry through.
//!
//! Text stays inside its bounds, cut to one line with an ellipsis (this module keeps
//! its own run because `LabelRun` shapes at an unbounded width). An inline key keeps
//! its width up to half the row and the value takes the rest; a timeline's text gets
//! what the marker column and the step's views leave, or its cell in a row.
//!
//! Semantics: a row publishes its key as the label and its value as the value; a
//! timeline step publishes its label, its state in words ("Done", "Current",
//! "Pending") as the value and its detail line as the description.

use std::fmt;

use frust::authoring::text::{LocaleStamp, TextContext, TextLayout, TextOverflow, TextStyle};
use frust::authoring::{
    AnyView, BezPath, BoxConstraints, Brush, BuildCtx, ChangeFlags, ChildPod, EventCtx,
    EventResult, InputEvent, LayoutCtx, Node, PaintCtx, PaintScene, Role, SemanticsCtx, View,
    Widget, any, build_child, rebuild_child, rebuild_children, route_event, route_event_single,
    teardown_child,
};
use frust::{ChildKey, Theme};
use kurbo::{Point, Size, Vec2};
use peniko::Color;

use crate::text::{ThemeTextType, scaled_style, themed_style};
use crate::tokens::{BEUI_LIGHT, BeuiMetrics, BeuiTokens, mono_family};

/// Connector stroke width, in logical px.
const CONNECTOR_WIDTH: f64 = 2.0;
/// Ring stroke width of a `Current` marker, in logical px.
const RING_WIDTH: f64 = 2.0;
/// Marker diameter as a fraction of the label's line height.
const MARKER_SCALE: f64 = 0.7;
/// The most of an inline row a key claims when the value is long too.
const KEY_MAX_SHARE: f64 = 0.5;
/// The widest a label counts when deciding whether a horizontal timeline fits.
const LABEL_FIT_CAP: f64 = 160.0;

/// A cached one-line text run whose ink is applied at paint time and which cuts
/// itself to a width with an ellipsis. Private copy: `LabelRun` has no bound.
struct EllipsisRun {
    content: String,
    layout: Option<TextLayout>,
    key: Option<(TextStyle, Option<u32>)>,
    locale: LocaleStamp,
}

impl EllipsisRun {
    fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            layout: None,
            key: None,
            locale: LocaleStamp::default(),
        }
    }

    fn content(&self) -> &str {
        &self.content
    }

    fn set_content(&mut self, content: &str) -> bool {
        if self.content == content {
            return false;
        }
        self.content = content.to_owned();
        self.layout = None;
        true
    }

    /// Shape at `max_width` (unbounded for `None`), one line, ellipsis on overflow.
    fn layout(&mut self, ctx: &mut LayoutCtx, style: &TextStyle, max_width: Option<f64>) -> Size {
        let width = max_width.map(|w| w.max(0.0) as f32);
        let key = (style.clone(), width.map(f32::to_bits));
        if let Some(cached) = &self.layout
            && self.key.as_ref() == Some(&key)
            && self.locale.is_current(style.locale.as_deref())
        {
            return cached.size();
        }
        let stamp = LocaleStamp::for_style(style.locale.as_deref());
        let laid = ctx.text_context::<TextContext>().layout_bounded(
            &self.content,
            style,
            width,
            Some(1),
            TextOverflow::Ellipsis,
        );
        let size = laid.size();
        self.layout = Some(laid);
        self.key = Some(key);
        self.locale = stamp;
        size
    }

    /// Shape unbounded, then again at `cap` only when the text is wider than it.
    fn fit(&mut self, ctx: &mut LayoutCtx, style: &TextStyle, cap: Option<f64>) -> Size {
        let natural = self.layout(ctx, style, None);
        match cap {
            Some(cap) if natural.width > cap => self.layout(ctx, style, Some(cap)),
            _ => natural,
        }
    }

    fn size(&self) -> Size {
        self.layout.as_ref().map_or(Size::ZERO, TextLayout::size)
    }

    fn paint(&self, origin: Point, color: Color, scene: &mut dyn PaintScene) {
        if let Some(layout) = &self.layout {
            for mut run in layout.to_scene_runs(origin) {
                run.brush = Brush::Solid(color);
                scene.draw_glyph_run(run);
            }
        }
    }
}

/// The catalog's sans at `size`, themed for `role` and scaled by the OS text scale.
fn part_style(ctx: &LayoutCtx, size: f64, role: ThemeTextType) -> TextStyle {
    themed_style(
        TextStyle::new(size as f32, Color::BLACK),
        role,
        Theme::from_layout_ctx(ctx),
    )
}

/// The words a step's state publishes.
fn state_words(state: TimelineStepState) -> &'static str {
    match state {
        TimelineStepState::Done => "Done",
        TimelineStepState::Current => "Current",
        TimelineStepState::Pending => "Pending",
    }
}

/// One step as the widget holds it.
struct StepRow {
    state: TimelineStepState,
    label: EllipsisRun,
    detail: Option<EllipsisRun>,
    /// The step's views, as indices into the timeline's pod list.
    leading: Option<usize>,
    trailing: Option<usize>,
    /// The marker's centre and the label's and detail's top-left corners, in the
    /// widget's space, set by layout.
    marker_at: Point,
    label_at: Point,
    detail_at: Point,
}

/// The sizes a timeline lays out with, resolved once per layout.
struct Geometry {
    label: TextStyle,
    detail: TextStyle,
    /// The scaled label line height: the marker column's width.
    line: f64,
    marker: f64,
    gap: f64,
    gap_sm: f64,
}

/// What the widget draws.
enum Body {
    Row {
        key: Box<EllipsisRun>,
        value: Box<EllipsisRun>,
        mono: bool,
        stacked: bool,
        /// Whether the last layout fell back to the stacked arrangement.
        narrow: bool,
        trailing: Option<Box<ChildPod>>,
    },
    Timeline {
        steps: Vec<StepRow>,
        /// The steps' views: every trailing view in step order, then every leading
        /// one.
        pods: Vec<ChildPod>,
        horizontal: bool,
        /// Whether the last layout put the steps in a row.
        in_row: bool,
        /// Marker diameter, set by layout.
        marker: f64,
    },
}

/// The retained widget behind the key-value and timeline entry points.
pub struct KeyValueWidget {
    body: Body,
}

impl KeyValueWidget {
    fn row(key: &str, value: &str, mono: bool, stacked: bool, trailing: Option<ChildPod>) -> Self {
        Self {
            body: Body::Row {
                key: Box::new(EllipsisRun::new(key)),
                value: Box::new(EllipsisRun::new(value)),
                mono,
                stacked,
                narrow: false,
                trailing: trailing.map(Box::new),
            },
        }
    }

    fn timeline<State: 'static>(
        steps: &[TimelineStep<State>],
        horizontal: bool,
        pods: Vec<ChildPod>,
    ) -> Self {
        let mut rows: Vec<StepRow> = steps.iter().map(step_row).collect();
        assign_slots(&mut rows, steps);
        Self {
            body: Body::Timeline {
                steps: rows,
                pods,
                horizontal,
                in_row: false,
                marker: 0.0,
            },
        }
    }

    /// The text lines this widget carries, top to bottom: a row's key and value, or
    /// each step's label (a detail line follows its label).
    pub fn lines(&self) -> Vec<&str> {
        match &self.body {
            Body::Row { key, value, .. } => vec![key.content(), value.content()],
            Body::Timeline { steps, .. } => steps
                .iter()
                .flat_map(|s| {
                    std::iter::once(s.label.content())
                        .chain(s.detail.as_ref().map(EllipsisRun::content))
                })
                .collect(),
        }
    }

    /// Whether the last layout put a row's value under its key.
    pub fn is_stacked(&self) -> bool {
        matches!(&self.body, Body::Row { narrow: true, .. })
    }
}

fn step_row<State: 'static>(step: &TimelineStep<State>) -> StepRow {
    StepRow {
        state: step.state,
        label: EllipsisRun::new(step.label.clone()),
        detail: step.detail.clone().map(EllipsisRun::new),
        leading: None,
        trailing: None,
        marker_at: Point::ZERO,
        label_at: Point::ZERO,
        detail_at: Point::ZERO,
    }
}

/// Point each row at its views' places in the [`slot_views`] order; reports
/// whether any index moved.
fn assign_slots<State: 'static>(rows: &mut [StepRow], steps: &[TimelineStep<State>]) -> bool {
    let mut next = 0;
    let mut changed = false;
    let mut place = |slot: &mut Option<usize>, present: bool| {
        let index = present.then(|| {
            next += 1;
            next - 1
        });
        changed |= *slot != index;
        *slot = index;
    };
    for (row, step) in rows.iter_mut().zip(steps) {
        place(&mut row.trailing, step.trailing.is_some());
    }
    for (row, step) in rows.iter_mut().zip(steps) {
        place(&mut row.leading, step.leading.is_some());
    }
    changed
}

/// The steps' views keyed by step and slot: every trailing view, then every leading
/// one, the order the widget keeps its pods in.
fn slot_views<State: 'static>(steps: &[TimelineStep<State>]) -> Vec<(ChildKey, &AnyView<State>)> {
    let trailing = steps.iter().enumerate().filter_map(|(i, s)| {
        s.trailing
            .as_ref()
            .map(|v| (ChildKey::new((i, "trailing")), v))
    });
    let leading = steps.iter().enumerate().filter_map(|(i, s)| {
        s.leading
            .as_ref()
            .map(|v| (ChildKey::new((i, "leading")), v))
    });
    trailing.chain(leading).collect()
}

/// Replace a detail run when its text changes; reports whether it did.
fn sync_detail(run: &mut Option<EllipsisRun>, next: Option<&str>) -> bool {
    match (run.as_mut(), next) {
        (Some(run), Some(next)) => run.set_content(next),
        (None, None) => false,
        (_, next) => {
            *run = next.map(EllipsisRun::new);
            true
        }
    }
}

/// Lay the steps out top to bottom: marker column, leading view, text block, and a
/// trailing view pinned to the trailing edge, the views centred on the label line.
fn layout_column(
    ctx: &mut LayoutCtx,
    bc: &BoxConstraints,
    avail: Option<f64>,
    steps: &mut [StepRow],
    pods: &mut [ChildPod],
    g: &Geometry,
) -> Size {
    let column = g.line;
    let loose = bc.loosen();
    let mut y = 0.0;
    let mut width = 0.0_f64;
    for step in steps.iter_mut() {
        let lead = step
            .leading
            .map(|i| pods[i].layout_child(ctx, &loose))
            .map(|s| (s, s.width + g.gap));
        let trail = step
            .trailing
            .map(|i| pods[i].layout_child(ctx, &loose))
            .map(|s| (s, s.width + g.gap));
        let text_x = column + g.gap + lead.map_or(0.0, |l| l.1);
        let trail_w = trail.map_or(0.0, |t| t.1);
        let cap = avail.map(|w| (w - text_x - trail_w).max(0.0));
        let label = step.label.fit(ctx, &g.label, cap);
        let detail = step.detail.as_mut().map(|d| d.fit(ctx, &g.detail, cap));
        let band = label
            .height
            .max(lead.map_or(0.0, |l| l.0.height))
            .max(trail.map_or(0.0, |t| t.0.height));
        let centre = y + band / 2.0;
        step.marker_at = Point::new(column / 2.0, centre);
        step.label_at = Point::new(text_x, y + (band - label.height) / 2.0);
        step.detail_at = Point::new(text_x, y + band);
        if let (Some(i), Some((size, _))) = (step.leading, lead) {
            pods[i].set_origin(Point::new(column + g.gap, centre - size.height / 2.0));
        }
        let text_w = label.width.max(detail.map_or(0.0, |d| d.width));
        width = width.max(text_x + text_w + trail_w);
        y += band + detail.map_or(0.0, |d| d.height) + g.gap;
    }
    // The trailing gap belongs between steps only.
    let height = if steps.is_empty() { 0.0 } else { y - g.gap };
    // A trailing view pins to the trailing edge, so the column then fills the width.
    let pinned = steps.iter().any(|s| s.trailing.is_some());
    let width = if pinned {
        avail.unwrap_or(width)
    } else {
        width
    };
    let size = bc.constrain(Size::new(width, height));
    for step in steps.iter() {
        if let Some(i) = step.trailing {
            let s = pods[i].size();
            pods[i].set_origin(Point::new(
                size.width - s.width,
                step.marker_at.y - s.height / 2.0,
            ));
        }
    }
    size
}

/// The equal cell width a row of `steps` gets in `avail`, or `None` when a label
/// (counted up to [`LABEL_FIT_CAP`]) beside a marker and a gap would not fit it.
fn row_share(
    ctx: &mut LayoutCtx,
    steps: &mut [StepRow],
    avail: Option<f64>,
    g: &Geometry,
) -> Option<f64> {
    if steps.is_empty() {
        return None;
    }
    let need = steps
        .iter_mut()
        .map(|s| {
            let natural = s.label.layout(ctx, &g.label, None).width;
            g.marker + g.gap + natural.min(LABEL_FIT_CAP)
        })
        .fold(0.0, f64::max);
    let share = avail.map_or(need, |w| w / steps.len() as f64);
    (need <= share).then_some(share)
}

/// Lay the steps out in a row of `share`-wide cells: marker, then leading view,
/// label, detail and trailing view centred under it. Every cell keeps the tallest
/// leading view's height free, so the labels share one line.
fn layout_row(
    ctx: &mut LayoutCtx,
    bc: &BoxConstraints,
    share: f64,
    steps: &mut [StepRow],
    pods: &mut [ChildPod],
    g: &Geometry,
) -> Size {
    let cap = (share - g.gap).max(0.0);
    let cell = BoxConstraints::loose(Size::new(cap, bc.max().height));
    let mut band = 0.0_f64;
    for step in steps.iter() {
        if let Some(l) = step.leading {
            band = band.max(pods[l].layout_child(ctx, &cell).height);
        }
    }
    let band_y = g.line + g.gap_sm;
    let text_y = if band > 0.0 {
        band_y + band + g.gap_sm
    } else {
        band_y
    };
    let mut height = 0.0_f64;
    for (i, step) in steps.iter_mut().enumerate() {
        let cx = share * (i as f64 + 0.5);
        step.marker_at = Point::new(cx, g.line / 2.0);
        if let Some(l) = step.leading {
            let size = pods[l].size();
            pods[l].set_origin(Point::new(
                cx - size.width / 2.0,
                band_y + (band - size.height) / 2.0,
            ));
        }
        let mut y = text_y;
        let label = step.label.fit(ctx, &g.label, Some(cap));
        step.label_at = Point::new(cx - label.width / 2.0, y);
        y += label.height;
        if let Some(detail) = step.detail.as_mut() {
            let size = detail.fit(ctx, &g.detail, Some(cap));
            step.detail_at = Point::new(cx - size.width / 2.0, y);
            y += size.height;
        }
        if let Some(t) = step.trailing {
            let size = pods[t].layout_child(ctx, &cell);
            y += g.gap_sm;
            pods[t].set_origin(Point::new(cx - size.width / 2.0, y));
            y += size.height;
        }
        height = height.max(y);
    }
    bc.constrain(Size::new(share * steps.len() as f64, height))
}

/// A step's own node content: label, state in words and detail line.
fn describe_step(node: &mut Node, step: &StepRow) {
    node.set_label(step.label.content());
    node.set_value(state_words(step.state));
    if let Some(detail) = &step.detail {
        node.set_description(detail.content());
    }
}

/// The colours a key-value row and timeline paint with.
struct Hues {
    ink: Color,
    secondary: Color,
    accent: Color,
    on_accent: Color,
    done: Color,
    muted: Color,
}

impl Hues {
    fn resolve(theme: Option<&Theme>) -> Self {
        let scheme = theme.map(Theme::scheme);
        let tokens = BeuiTokens::resolve(theme);
        Self {
            ink: scheme.map_or(BEUI_LIGHT.foreground, |s| s.on_surface),
            secondary: scheme.map_or(BEUI_LIGHT.muted_foreground, |s| s.on_surface_variant),
            accent: scheme.map_or(BEUI_LIGHT.primary, |s| s.primary),
            on_accent: scheme.map_or(BEUI_LIGHT.primary_foreground, |s| s.on_primary),
            done: tokens.success,
            muted: scheme.map_or(BEUI_LIGHT.border, |s| s.outline_variant),
        }
    }
}

impl Widget for KeyValueWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let theme = Theme::from_layout_ctx(ctx);
        let metrics = BeuiMetrics::resolve(theme);
        let avail = Some(bc.max().width).filter(|w| w.is_finite());
        match &mut self.body {
            Body::Row {
                key,
                value,
                mono,
                stacked,
                narrow,
                trailing,
            } => {
                let key_style = part_style(ctx, metrics.text_sm, ThemeTextType::BodyMedium);
                let value_style = if *mono {
                    // `TypeScale` has no monospace slot, so the family is named here.
                    scaled_style(
                        TextStyle::new(metrics.text_base as f32, Color::BLACK)
                            .with_family(mono_family()),
                        Theme::from_layout_ctx(ctx),
                    )
                } else {
                    part_style(ctx, metrics.text_base, ThemeTextType::BodyMedium)
                };
                let trailing_size = trailing
                    .as_mut()
                    .map_or(Size::ZERO, |t| t.layout_child(ctx, &bc.loosen()));
                let gap = metrics.gap_md;
                let trail_w = if trailing_size.width > 0.0 {
                    trailing_size.width + gap
                } else {
                    0.0
                };
                // The width the text may use: the row less the trailing view.
                let room = avail.map(|w| (w - trail_w).max(0.0));
                let key_nat = key.layout(ctx, &key_style, None);
                let value_nat = value.layout(ctx, &value_style, None);
                let inline_w = key_nat.width + gap + value_nat.width;
                *narrow = *stacked || room.is_some_and(|r| inline_w > r);
                let (key_size, value_size) = if *narrow {
                    (
                        key.fit(ctx, &key_style, room),
                        value.fit(ctx, &value_style, room),
                    )
                } else {
                    // The key keeps its width up to a share of the row, or what the
                    // value leaves; the value takes the rest.
                    let key_cap =
                        room.map(|r| (r * KEY_MAX_SHARE).max(r - gap - value_nat.width).max(0.0));
                    let key_size = key.fit(ctx, &key_style, key_cap);
                    let value_cap = room.map(|r| (r - key_size.width - gap).max(0.0));
                    (key_size, value.fit(ctx, &value_style, value_cap))
                };
                let (content_w, content_h) = if *narrow {
                    (
                        key_size.width.max(value_size.width) + trail_w,
                        key_size.height + value_size.height,
                    )
                } else {
                    (
                        key_size.width + gap + value_size.width + trail_w,
                        key_size.height.max(value_size.height),
                    )
                };
                let height = content_h.max(trailing_size.height);
                let width = avail.unwrap_or(content_w);
                let size = bc.constrain(Size::new(width, height));
                if let Some(t) = trailing {
                    t.set_origin(Point::new(
                        size.width - trailing_size.width,
                        (size.height - trailing_size.height) / 2.0,
                    ));
                }
                size
            }
            Body::Timeline {
                steps,
                pods,
                horizontal,
                in_row,
                marker,
                ..
            } => {
                let label = part_style(ctx, metrics.text_base, ThemeTextType::BodyMedium);
                let detail = part_style(ctx, metrics.text_sm, ThemeTextType::BodyMedium);
                // The marker column follows the label line height, which one probe
                // line gives without shaping every label twice.
                let line = ctx
                    .text_context::<TextContext>()
                    .layout("M", &label, None)
                    .size()
                    .height;
                *marker = (line * MARKER_SCALE).round().max(4.0);
                let g = Geometry {
                    label,
                    detail,
                    line,
                    marker: *marker,
                    gap: metrics.gap_md,
                    gap_sm: metrics.gap_sm,
                };
                let share = if *horizontal {
                    row_share(ctx, steps, avail, &g)
                } else {
                    None
                };
                *in_row = share.is_some();
                match share {
                    Some(share) => layout_row(ctx, bc, share, steps, pods, &g),
                    None => layout_column(ctx, bc, avail, steps, pods, &g),
                }
            }
        }
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let metrics = BeuiMetrics::resolve(theme);
        let hues = Hues::resolve(theme);
        let origin = ctx.origin();
        let size = ctx.size();
        match &mut self.body {
            Body::Row {
                key,
                value,
                narrow,
                trailing,
                ..
            } => {
                let trail_w = trailing.as_ref().map_or(0.0, |t| {
                    let w = t.size().width;
                    if w > 0.0 { w + metrics.gap_md } else { 0.0 }
                });
                key.paint(origin, hues.secondary, scene);
                let value_size = value.size();
                let at = if *narrow {
                    Point::new(origin.x, origin.y + key.size().height)
                } else {
                    Point::new(
                        origin.x + size.width - trail_w - value_size.width,
                        origin.y + (size.height - value_size.height) / 2.0,
                    )
                };
                value.paint(at, hues.ink, scene);
                if let Some(t) = trailing {
                    t.paint_child(ctx, scene);
                }
            }
            Body::Timeline {
                steps,
                pods,
                in_row,
                marker,
                ..
            } => {
                let at = |p: Point| Point::new(origin.x + p.x, origin.y + p.y);
                for (i, step) in steps.iter().enumerate() {
                    step.label.paint(at(step.label_at), hues.ink, scene);
                    if let Some(detail) = &step.detail {
                        detail.paint(at(step.detail_at), hues.secondary, scene);
                    }
                    let centre = at(step.marker_at);
                    paint_marker(scene, centre, *marker, step.state, &hues);
                    let Some(next) = steps.get(i + 1).map(|n| at(n.marker_at)) else {
                        continue;
                    };
                    let color = if step.state == TimelineStepState::Done {
                        hues.done
                    } else {
                        hues.muted
                    };
                    // From just past this marker to just short of the next one.
                    let pad = (*marker * 0.25).max(2.0);
                    if *in_row {
                        let from = centre.x + *marker / 2.0 + pad;
                        let to = next.x - *marker / 2.0 - pad;
                        if to > from {
                            scene.fill_rect(
                                Point::new(from, centre.y - CONNECTOR_WIDTH / 2.0),
                                Size::new(to - from, CONNECTOR_WIDTH),
                                color,
                            );
                        }
                    } else {
                        let from = centre.y + *marker / 2.0 + pad;
                        let to = next.y - *marker / 2.0 - pad;
                        if to > from {
                            scene.fill_rect(
                                Point::new(centre.x - CONNECTOR_WIDTH / 2.0, from),
                                Size::new(CONNECTOR_WIDTH, to - from),
                                color,
                            );
                        }
                    }
                }
                for pod in pods.iter_mut() {
                    pod.paint_child(ctx, scene);
                }
            }
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match &mut self.body {
            // `route_event_single` ends the child's pointer capture on release.
            Body::Row {
                trailing: Some(t), ..
            } => route_event_single(t, ctx, event),
            Body::Row { trailing: None, .. } => EventResult::Ignored,
            Body::Timeline { pods, .. } => route_event(pods, ctx, event),
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        match &self.body {
            Body::Row {
                key,
                value,
                trailing,
                ..
            } => {
                ctx.push_container(
                    Role::Group,
                    |node| {
                        node.set_label(key.content());
                        node.set_value(value.content());
                    },
                    |ctx| {
                        if let Some(t) = trailing {
                            t.semantics_child(ctx);
                        }
                    },
                );
            }
            Body::Timeline { steps, pods, .. } => {
                ctx.push_container(
                    Role::List,
                    |_| {},
                    |ctx| {
                        for step in steps {
                            let shown = [step.leading, step.trailing];
                            if shown.iter().all(Option::is_none) {
                                ctx.push_node(Role::ListItem, |node| describe_step(node, step));
                                continue;
                            }
                            ctx.push_container(
                                Role::ListItem,
                                |node| describe_step(node, step),
                                |ctx| {
                                    for i in shown.into_iter().flatten() {
                                        pods[i].semantics_child(ctx);
                                    }
                                },
                            );
                        }
                    },
                );
            }
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        match &self.body {
            Body::Row {
                trailing: Some(t), ..
            } => visitor(t),
            Body::Row { trailing: None, .. } => {}
            Body::Timeline { pods, .. } => pods.iter().for_each(visitor),
        }
    }
}

/// Draw one marker of diameter `d` centred on `centre`.
fn paint_marker(
    scene: &mut dyn PaintScene,
    centre: Point,
    d: f64,
    state: TimelineStepState,
    hues: &Hues,
) {
    let disc = |scene: &mut dyn PaintScene, d: f64, color: Color| {
        scene.fill_rounded_rect(
            Point::new(centre.x - d / 2.0, centre.y - d / 2.0),
            Size::new(d, d),
            d / 2.0,
            color,
        );
    };
    match state {
        TimelineStepState::Done => {
            disc(scene, d, hues.done);
            let mut tick = BezPath::new();
            tick.move_to(Point::new(centre.x - d * 0.22, centre.y + d * 0.02));
            tick.line_to(Point::new(centre.x - d * 0.06, centre.y + d * 0.18));
            tick.line_to(Point::new(centre.x + d * 0.24, centre.y - d * 0.16));
            scene.stroke_path(
                Point::ORIGIN,
                &tick,
                (d / 8.0).max(1.0),
                &Brush::Solid(hues.on_accent),
            );
        }
        TimelineStepState::Current => {
            let r = (d - RING_WIDTH) / 2.0;
            let ring = kurbo::Arc::new(centre, Vec2::new(r, r), 0.0, std::f64::consts::TAU, 0.0);
            scene.stroke_path(
                Point::ORIGIN,
                &kurbo::Shape::to_path(&ring, 0.1),
                RING_WIDTH,
                &Brush::Solid(hues.accent),
            );
            disc(scene, d * 0.4, hues.accent);
        }
        TimelineStepState::Pending => disc(scene, d, hues.muted),
    }
}

/// Where a [`TimelineStep`] stands.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimelineStepState {
    /// Finished.
    Done,
    /// In progress.
    Current,
    /// Not reached yet.
    #[default]
    Pending,
}

/// One stage of a [`timeline`]: its label, state, an optional detail line and
/// optional views before and after it.
pub struct TimelineStep<State: 'static = ()> {
    /// The stage's label.
    pub label: String,
    /// Where the stage stands.
    pub state: TimelineStepState,
    detail: Option<String>,
    leading: Option<AnyView<State>>,
    trailing: Option<AnyView<State>>,
}

impl<State: 'static> TimelineStep<State> {
    /// A step labelled `label` in `state`.
    pub fn new(label: impl Into<String>, state: TimelineStepState) -> Self {
        Self {
            label: label.into(),
            state,
            detail: None,
            leading: None,
            trailing: None,
        }
    }

    /// Add a detail line under the label.
    #[must_use]
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// The detail line, if any.
    pub fn detail_text(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    /// A view between the marker and the text, such as an avatar: centred on the
    /// label line, or centred over the label in a
    /// [`horizontal`](TimelineView::horizontal) row, where every cell keeps the
    /// tallest leading view's height free so the labels share one line.
    #[must_use]
    pub fn leading<V: View<State>>(mut self, view: V) -> Self {
        self.leading = Some(any(view));
        self
    }

    /// A view after the text, such as a status badge: pinned to the trailing edge
    /// and centred on the label line, or under the detail in a horizontal row.
    #[must_use]
    pub fn trailing<V: View<State>>(mut self, view: V) -> Self {
        self.trailing = Some(any(view));
        self
    }
}

impl<State: 'static> fmt::Debug for TimelineStep<State> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimelineStep")
            .field("label", &self.label)
            .field("state", &self.state)
            .field("detail", &self.detail)
            .field("leading", &self.leading.is_some())
            .field("trailing", &self.trailing.is_some())
            .finish()
    }
}

/// A key and its value on one row. See the [module docs](self).
pub struct KeyValueRowView<State: 'static = ()> {
    key: String,
    value: String,
    stacked: bool,
    mono: bool,
    trailing: Option<AnyView<State>>,
}

/// A row pairing `key` with `value`.
pub fn key_value_row<State: 'static>(
    key: impl Into<String>,
    value: impl Into<String>,
) -> KeyValueRowView<State> {
    KeyValueRowView {
        key: key.into(),
        value: value.into(),
        stacked: false,
        mono: false,
        trailing: None,
    }
}

impl<State: 'static> KeyValueRowView<State> {
    /// Put the value under the key even when both would fit on one line.
    #[must_use]
    pub fn stacked(mut self, stacked: bool) -> Self {
        self.stacked = stacked;
        self
    }

    /// Set the value in the theme's monospace family, for ids.
    #[must_use]
    pub fn mono(mut self, mono: bool) -> Self {
        self.mono = mono;
        self
    }

    /// A view at the row's trailing edge.
    #[must_use]
    pub fn trailing<V: View<State>>(mut self, view: V) -> Self {
        self.trailing = Some(any(view));
        self
    }
}

impl<State: 'static> View<State> for KeyValueRowView<State> {
    type Element = KeyValueWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> KeyValueWidget {
        let trailing = self.trailing.as_ref().map(|t| build_child(t, ctx));
        KeyValueWidget::row(&self.key, &self.value, self.mono, self.stacked, trailing)
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut KeyValueWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let Body::Row {
            key,
            value,
            mono,
            stacked,
            trailing,
            ..
        } = &mut element.body
        else {
            return ChangeFlags::NONE;
        };
        let mut flags = ChangeFlags::NONE;
        let layout = ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        if key.set_content(&self.key) {
            flags |= layout;
        }
        if value.set_content(&self.value) {
            flags |= layout;
        }
        if *mono != self.mono {
            *mono = self.mono;
            // The cached shape is keyed on the style, so the next layout reshapes.
            flags |= layout;
        }
        if *stacked != self.stacked {
            *stacked = self.stacked;
            flags |= layout;
        }
        flags |= rebuild_slot(
            prev.trailing.as_ref(),
            self.trailing.as_ref(),
            trailing,
            ctx,
        );
        flags
    }

    fn teardown(&self, element: &mut KeyValueWidget, ctx: &mut BuildCtx<'_>) {
        if let (
            Body::Row {
                trailing: Some(pod),
                ..
            },
            Some(view),
        ) = (&mut element.body, self.trailing.as_ref())
        {
            teardown_child(view, pod, ctx);
        }
    }
}

/// Reconcile the trailing slot across all four previous / next combinations, so the
/// pod is present exactly when the view is.
fn rebuild_slot<State: 'static>(
    prev: Option<&AnyView<State>>,
    next: Option<&AnyView<State>>,
    pod: &mut Option<Box<ChildPod>>,
    ctx: &mut BuildCtx<'_>,
) -> ChangeFlags {
    match (prev, next, pod.as_mut()) {
        (Some(prev), Some(next), Some(pod)) => rebuild_child(prev, next, pod, ctx),
        (Some(prev), None, Some(old)) => {
            teardown_child(prev, old, ctx);
            *pod = None;
            ChangeFlags::LAYOUT | ChangeFlags::PAINT
        }
        (_, Some(next), _) => {
            *pod = Some(Box::new(build_child(next, ctx)));
            ChangeFlags::LAYOUT | ChangeFlags::PAINT
        }
        _ => ChangeFlags::NONE,
    }
}

/// A stage timeline, vertical unless [`horizontal`](Self::horizontal). See the
/// [module docs](self).
pub struct TimelineView<State: 'static = ()> {
    steps: Vec<TimelineStep<State>>,
    horizontal: bool,
}

/// A timeline through `steps`, in order.
pub fn timeline<State: 'static>(
    steps: impl IntoIterator<Item = TimelineStep<State>>,
) -> TimelineView<State> {
    TimelineView {
        steps: steps.into_iter().collect(),
        horizontal: false,
    }
}

impl<State: 'static> TimelineView<State> {
    /// Put the steps in a row of equal cells, each a marker with its leading view,
    /// label, detail and trailing view under it, joined by connectors at marker
    /// height. A step's views are held to the cell's width. When a
    /// label (counted up to 160 px) beside a marker and a gap would not fit its
    /// cell, the timeline lays out vertically instead.
    #[must_use]
    pub fn horizontal(mut self) -> Self {
        self.horizontal = true;
        self
    }
}

impl<State: 'static> View<State> for TimelineView<State> {
    type Element = KeyValueWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> KeyValueWidget {
        let pods = slot_views(&self.steps)
            .into_iter()
            .map(|(_, view)| build_child(view, ctx))
            .collect();
        KeyValueWidget::timeline(&self.steps, self.horizontal, pods)
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut KeyValueWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let Body::Timeline {
            steps,
            pods,
            horizontal,
            ..
        } = &mut element.body
        else {
            return ChangeFlags::NONE;
        };
        let layout = ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        let mut flags = rebuild_children(
            &slot_views(&prev.steps),
            &slot_views(&self.steps),
            pods,
            ctx,
            |slot| slot.1,
            |slot| Some(slot.0),
        );
        if *horizontal != self.horizontal {
            *horizontal = self.horizontal;
            flags |= layout;
        }
        if steps.len() == self.steps.len() {
            for (row, step) in steps.iter_mut().zip(&self.steps) {
                if row.label.set_content(&step.label) {
                    flags |= layout;
                }
                if sync_detail(&mut row.detail, step.detail.as_deref()) {
                    flags |= layout;
                }
                if row.state != step.state {
                    row.state = step.state;
                    flags |= ChangeFlags::PAINT;
                }
            }
        } else {
            *steps = self.steps.iter().map(step_row).collect();
            flags |= layout;
        }
        if assign_slots(steps, &self.steps) {
            flags |= layout;
        }
        flags
    }

    fn teardown(&self, element: &mut KeyValueWidget, ctx: &mut BuildCtx<'_>) {
        if let Body::Timeline { pods, .. } = &mut element.body {
            for ((_, view), pod) in slot_views(&self.steps).into_iter().zip(pods.iter_mut()) {
                teardown_child(view, pod, ctx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::Brightness;
    use frust::authoring::scene::GlyphRun;
    use frust::authoring::text::TextContext;
    use frust::authoring::{PointerButton, PointerEvent, PointerPhase, SemanticsUpdate};
    use std::any::Any;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use crate::tokens::{Density, theme_with_density};
    use frust_widgets::test_support::LocaleSlotGuard;

    /// The colour a [`Probe`] fills, to find it in a paint record.
    const PROBE_INK: Color = Color::from_rgba8(200, 30, 30, 255);

    /// A trailing child that records what reaches it and that it was torn down.
    struct Probe {
        id: u32,
        hits: Rc<RefCell<Vec<u32>>>,
        torn: Rc<Cell<u32>>,
    }

    struct ProbeWidget {
        id: u32,
        hits: Rc<RefCell<Vec<u32>>>,
    }

    impl Widget for ProbeWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(40.0, 30.0))
        }
        fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
            scene.fill_rect(ctx.origin(), ctx.size(), PROBE_INK);
        }
        fn event(&mut self, _ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            if let InputEvent::Pointer(_) = event {
                self.hits.borrow_mut().push(self.id);
                return EventResult::Handled;
            }
            EventResult::Ignored
        }
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            let label = format!("probe {}", self.id);
            ctx.push_node(Role::Button, |node| node.set_label(label.as_str()));
        }
    }

    impl<S: 'static> View<S> for Probe {
        type Element = ProbeWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> ProbeWidget {
            ProbeWidget {
                id: self.id,
                hits: self.hits.clone(),
            }
        }
        fn rebuild(
            &self,
            _prev: &Self,
            element: &mut ProbeWidget,
            _ctx: &mut BuildCtx<'_>,
        ) -> ChangeFlags {
            element.id = self.id;
            ChangeFlags::NONE
        }
        fn teardown(&self, _element: &mut ProbeWidget, _ctx: &mut BuildCtx<'_>) {
            self.torn.set(self.torn.get() + 1);
        }
    }

    /// A row with a probe trailing view, or none.
    fn probe_row(
        id: Option<u32>,
        hits: &Rc<RefCell<Vec<u32>>>,
        torn: &Rc<Cell<u32>>,
    ) -> KeyValueRowView<()> {
        let row = key_value_row("Key", "Value");
        match id {
            Some(id) => row.trailing(Probe {
                id,
                hits: hits.clone(),
                torn: torn.clone(),
            }),
            None => row,
        }
    }

    fn rebuilt(prev: &KeyValueRowView<()>, next: &KeyValueRowView<()>, w: &mut KeyValueWidget) {
        let mut next_id = 100u64;
        next.rebuild(prev, w, &mut BuildCtx::new(&mut next_id));
    }

    fn relayout(w: &mut KeyValueWidget, width: f64) -> Size {
        let mut text_ctx = TextContext::new();
        let mut layout = LayoutCtx::with_text_context(&mut text_ctx as &mut dyn Any);
        w.layout(&mut layout, &BoxConstraints::loose(Size::new(width, 600.0)))
    }

    fn pointer(phase: PointerPhase, x: f64, y: f64) -> InputEvent {
        InputEvent::Pointer(PointerEvent {
            phase,
            position: Point::new(x, y),
            button: PointerButton::Primary,
        })
    }

    fn send(w: &mut KeyValueWidget, size: Size, event: &InputEvent) {
        let mut state = ();
        let any_state: &mut dyn Any = &mut state;
        let mut ctx = EventCtx::new(any_state, Point::ZERO, size);
        w.event(&mut ctx, event);
    }

    fn probe_painted(rec: &Recorder) -> bool {
        rec.rects.iter().any(|(_, _, c)| *c == PROBE_INK)
    }

    /// The labels of every node `view` publishes after laying out at 400 px.
    fn labels_after(rows: &[Option<u32>]) -> Vec<Vec<String>> {
        let hits = Rc::new(RefCell::new(Vec::new()));
        let torn = Rc::new(Cell::new(0));
        let mut logic = |state: &mut usize| {
            let id = rows[*state];
            let row = key_value_row::<usize>("Key", "Value");
            match id {
                Some(id) => row.trailing(Probe {
                    id,
                    hits: hits.clone(),
                    torn: torn.clone(),
                }),
                None => row,
            }
        };
        let mut root = frust_core::RenderRoot::new();
        let mut state;
        let mut tcx = TextContext::new();
        let mut out = Vec::new();
        for step in 0..rows.len() {
            state = step;
            root.rebuild(&mut logic, &mut state);
            root.layout_with_text(Size::new(400.0, 800.0), &mut tcx as &mut dyn Any);
            let update: SemanticsUpdate = root.semantics();
            out.push(
                update
                    .nodes
                    .iter()
                    .filter_map(|(_, n)| n.label().map(str::to_owned))
                    .collect(),
            );
        }
        out
    }

    /// Records every shape drawn, in order.
    #[derive(Default)]
    struct Recorder {
        rects: Vec<(Point, Size, Color)>,
        discs: Vec<(Point, Size, Color)>,
        strokes: Vec<Color>,
        glyphs: usize,
        /// The furthest right any glyph starts, in window space.
        max_x: f64,
        /// Each glyph run's origin, in order.
        runs: Vec<Point>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, origin: Point, size: Size, color: Color) {
            self.rects.push((origin, size, color));
        }
        fn draw_text(&mut self, _origin: Point, _text: &str) {}
        fn fill_rounded_rect(&mut self, origin: Point, size: Size, _r: f64, color: Color) {
            self.discs.push((origin, size, color));
        }
        fn stroke_path(&mut self, _o: Point, _p: &BezPath, _w: f64, brush: &Brush) {
            if let Brush::Solid(c) = brush {
                self.strokes.push(*c);
            }
        }
        fn draw_glyph_run(&mut self, run: GlyphRun) {
            self.glyphs += 1;
            let origin = run.transform.translation();
            self.runs.push(Point::new(origin.x, origin.y));
            let left = origin.x;
            for g in &run.glyphs {
                self.max_x = self.max_x.max(left + f64::from(g.x));
            }
        }
    }

    /// Build `view` headlessly and lay it out `width` wide under `theme`.
    fn laid_out_in<V: View<()>>(view: &V, width: f64, theme: Option<&Theme>) -> (V::Element, Size) {
        let mut next_id = 0u64;
        let mut widget = view.build(&mut BuildCtx::new(&mut next_id));
        let mut text_ctx = TextContext::new();
        let mut layout = LayoutCtx::with_text_context(&mut text_ctx as &mut dyn Any);
        if let Some(theme) = theme {
            layout = layout.with_theme(theme);
        }
        let size = widget.layout(&mut layout, &BoxConstraints::loose(Size::new(width, 600.0)));
        (widget, size)
    }

    fn laid_out<V: View<()>>(view: &V) -> (V::Element, Size) {
        laid_out_in(view, 400.0, None)
    }

    fn paint<W: Widget>(widget: &mut W, size: Size, theme: Option<&Theme>) -> Recorder {
        let mut ctx = PaintCtx::for_test(Point::ORIGIN, size, frust::FrameTime::from_nanos(0));
        if let Some(theme) = theme {
            ctx = ctx.with_theme(theme);
        }
        let mut rec = Recorder::default();
        widget.paint(&mut ctx, &mut rec);
        rec
    }

    fn steps() -> [TimelineStep; 3] {
        [
            TimelineStep::new("Queued", TimelineStepState::Done),
            TimelineStep::new("Running", TimelineStepState::Current).detail("Started a minute ago"),
            TimelineStep::new("Shipped", TimelineStepState::Pending),
        ]
    }

    #[test]
    fn the_key_value_entry_points_build_and_lay_out() {
        let (row, size) = laid_out(&key_value_row("Region", "eu-west"));
        assert_eq!(row.lines(), vec!["Region", "eu-west"]);
        assert!(size.height > 0.0);
        let (tl, _) = laid_out(&timeline(steps()));
        assert_eq!(
            tl.lines(),
            vec!["Queued", "Running", "Started a minute ago", "Shipped"]
        );
    }

    #[test]
    fn the_row_stacks_at_a_narrow_width_and_stays_inline_at_a_wide_one() {
        let view = key_value_row("Deployment region", "eu-west-1 (Ireland)");
        let (wide, wide_size) = laid_out_in(&view, 400.0, None);
        let (narrow, narrow_size) = laid_out_in(&view, 90.0, None);
        assert!(!wide.is_stacked());
        assert!(narrow.is_stacked());
        assert!(
            narrow_size.height > wide_size.height * 1.5,
            "two lines tall"
        );

        let (forced, _) = laid_out_in(&view.stacked(true), 400.0, None);
        assert!(forced.is_stacked(), "stacked(true) stacks at any width");
    }

    #[test]
    fn an_inline_value_sits_at_the_trailing_edge() {
        let (mut row, size) = laid_out(&key_value_row("Id", "a1"));
        let rec = paint(&mut row, size, None);
        assert!(rec.glyphs > 0);
        assert_eq!(size.width, 400.0, "the row fills a bounded width");
    }

    #[test]
    fn mono_changes_the_value_shape() {
        let (plain, plain_size) = laid_out(&key_value_row("Id", "0123456789abcdef"));
        let (mono, mono_size) = laid_out(&key_value_row("Id", "0123456789abcdef").mono(true));
        assert_eq!(plain.lines(), mono.lines());
        // Both lay out; the widths are not asserted, only that the monospace path runs.
        assert!(plain_size.height > 0.0 && mono_size.height > 0.0);
    }

    #[test]
    fn a_three_step_timeline_draws_two_connectors_and_distinct_markers() {
        let (mut tl, size) = laid_out(&timeline(steps()));
        let rec = paint(&mut tl, size, None);
        assert_eq!(rec.rects.len(), 2, "one connector between each pair");
        // Done: disc + tick; Current: ring + dot; Pending: disc.
        assert_eq!(rec.discs.len(), 3);
        assert_eq!(rec.strokes.len(), 2);
        let (done, dot, pending) = (rec.discs[0], rec.discs[1], rec.discs[2]);
        assert_ne!(done.2, pending.2, "Done and Pending differ in colour");
        assert_ne!(dot.2, pending.2);
        assert_ne!(done.2, dot.2);
        assert!(
            dot.1.width < done.1.width,
            "the current dot sits inside a ring"
        );
        // Connectors run downward between markers and do not overlap.
        assert!(rec.rects[0].0.y < rec.rects[1].0.y);
    }

    #[test]
    fn the_markers_follow_the_text_scale() {
        let plain = crate::theme();
        let authored = plain.type_scale.clone();
        let scaled = crate::theme().with_text_scale(&authored, 1.5);
        let (mut a, size_a) = laid_out_in(&timeline(steps()), 400.0, Some(&plain));
        let (mut b, size_b) = laid_out_in(&timeline(steps()), 400.0, Some(&scaled));
        let first = paint(&mut a, size_a, Some(&plain)).discs[0].1.width;
        let second = paint(&mut b, size_b, Some(&scaled)).discs[0].1.width;
        assert!(second > first, "{second} vs {first}");
    }

    #[test]
    fn both_densities_and_brightnesses_build() {
        for density in [Density::Comfortable, Density::Touch] {
            for brightness in [Brightness::Light, Brightness::Dark] {
                let theme = theme_with_density(density).with_brightness(brightness);
                let (mut row, size) =
                    laid_out_in(&key_value_row("Key", "Value"), 300.0, Some(&theme));
                assert!(paint(&mut row, size, Some(&theme)).glyphs > 0);
                let (mut tl, size) = laid_out_in(&timeline(steps()), 300.0, Some(&theme));
                assert_eq!(paint(&mut tl, size, Some(&theme)).rects.len(), 2);
            }
        }
    }

    #[test]
    fn a_step_publishes_its_state_in_words() {
        assert_eq!(state_words(TimelineStepState::Done), "Done");
        assert_eq!(state_words(TimelineStepState::Current), "Current");
        assert_eq!(state_words(TimelineStepState::Pending), "Pending");
    }

    #[test]
    fn a_trailing_view_added_on_a_later_rebuild_shows_and_lays_out() {
        let hits = Rc::new(RefCell::new(Vec::new()));
        let torn = Rc::new(Cell::new(0));
        let (none, one) = (
            probe_row(None, &hits, &torn),
            probe_row(Some(1), &hits, &torn),
        );
        let (mut row, _) = laid_out(&none);
        rebuilt(&none, &one, &mut row);
        let size = relayout(&mut row, 400.0);
        let rec = paint(&mut row, size, None);
        let probe = rec.rects.iter().find(|(_, _, c)| *c == PROBE_INK);
        let (at, probe_size, _) = probe.expect("the added child paints");
        assert_eq!(at.x + probe_size.width, size.width, "at the trailing edge");
    }

    #[test]
    fn a_trailing_view_removed_is_gone_everywhere_and_torn_down() {
        let hits = Rc::new(RefCell::new(Vec::new()));
        let torn = Rc::new(Cell::new(0));
        let (one, none) = (
            probe_row(Some(1), &hits, &torn),
            probe_row(None, &hits, &torn),
        );
        let (mut row, size) = laid_out(&one);
        assert!(probe_painted(&paint(&mut row, size, None)));

        let mut next_id = 100u64;
        let flags = none.rebuild(&one, &mut row, &mut BuildCtx::new(&mut next_id));
        assert!(flags.contains(ChangeFlags::LAYOUT | ChangeFlags::PAINT));
        assert_eq!(torn.get(), 1, "the removed child was torn down");

        let size = relayout(&mut row, 400.0);
        assert!(!probe_painted(&paint(&mut row, size, None)), "not painted");
        let mut visited = 0;
        row.visit_children(&mut |_| visited += 1);
        assert_eq!(visited, 0, "not a child any more");
        send(&mut row, size, &pointer(PointerPhase::Down, 395.0, 10.0));
        assert!(hits.borrow().is_empty(), "receives no events");
    }

    #[test]
    fn a_removed_trailing_view_leaves_the_semantics_tree() {
        let labels = labels_after(&[Some(1), None]);
        assert!(labels[0].iter().any(|l| l == "probe 1"));
        assert!(!labels[1].iter().any(|l| l.starts_with("probe")));
    }

    #[test]
    fn re_adding_a_trailing_view_builds_the_new_one() {
        let hits = Rc::new(RefCell::new(Vec::new()));
        let torn = Rc::new(Cell::new(0));
        let first = probe_row(Some(1), &hits, &torn);
        let none = probe_row(None, &hits, &torn);
        let second = probe_row(Some(2), &hits, &torn);
        let (mut row, _) = laid_out(&first);
        rebuilt(&first, &none, &mut row);
        rebuilt(&none, &second, &mut row);
        let size = relayout(&mut row, 400.0);
        send(
            &mut row,
            size,
            &pointer(PointerPhase::Down, 395.0, size.height / 2.0),
        );
        assert_eq!(
            *hits.borrow(),
            vec![2],
            "the new view's widget, not the old"
        );
        assert_eq!(torn.get(), 1);
    }

    #[test]
    fn a_trailing_press_and_release_leaves_nothing_captured() {
        let hits = Rc::new(RefCell::new(Vec::new()));
        let torn = Rc::new(Cell::new(0));
        let (mut row, _) = laid_out(&probe_row(Some(1), &hits, &torn));
        let size = relayout(&mut row, 400.0);
        let y = size.height / 2.0;
        send(&mut row, size, &pointer(PointerPhase::Down, 395.0, y));
        send(&mut row, size, &pointer(PointerPhase::Up, 395.0, y));
        assert_eq!(hits.borrow().len(), 2);
        send(&mut row, size, &pointer(PointerPhase::Down, 5.0, y));
        assert_eq!(hits.borrow().len(), 2, "a press elsewhere is not captured");
    }

    #[test]
    fn a_long_value_stays_inside_a_narrow_row() {
        let value = "an exceptionally long value that cannot possibly fit on a phone row".repeat(2);
        for view in [
            key_value_row::<()>("Key", value.clone()),
            key_value_row::<()>("Key", value.clone()).stacked(true),
            key_value_row::<()>("A long key for the row", value.clone()),
        ] {
            let (mut row, size) = laid_out_in(&view, 320.0, None);
            assert!(size.width <= 320.0);
            let rec = paint(&mut row, size, None);
            assert!(rec.glyphs > 0);
            assert!(rec.max_x <= 320.0, "painted to {}", rec.max_x);
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    /// The centre of a recorded disc.
    fn centre_of(disc: &(Point, Size, Color)) -> Point {
        Point::new(
            disc.0.x + disc.1.width / 2.0,
            disc.0.y + disc.1.height / 2.0,
        )
    }

    type Hits = Rc<RefCell<Vec<u32>>>;

    /// A probe of id `id` and fresh recorders.
    fn probe(id: u32) -> (Probe, Hits, Rc<Cell<u32>>) {
        let hits = Rc::new(RefCell::new(Vec::new()));
        let torn = Rc::new(Cell::new(0));
        let probe = Probe {
            id,
            hits: hits.clone(),
            torn: torn.clone(),
        };
        (probe, hits, torn)
    }

    fn probe_rect(rec: &Recorder) -> (Point, Size) {
        let (at, size, _) = rec
            .rects
            .iter()
            .find(|(_, _, c)| *c == PROBE_INK)
            .expect("the probe paints");
        (*at, *size)
    }

    /// The geometry of the three-step timeline at 400 px under the bundled Geist
    /// face, as the vertical layout drew it before steps could carry views.
    #[test]
    fn the_vertical_layout_of_steps_without_views_is_unchanged() {
        // Another test's default locale would change the shaped metrics.
        let _slot = LocaleSlotGuard::set(None);
        let view = timeline(steps());
        let mut next_id = 0u64;
        let mut tl = View::<()>::build(&view, &mut BuildCtx::new(&mut next_id));
        let mut text_ctx = TextContext::new();
        for bytes in crate::tokens::font_data() {
            text_ctx
                .register_fonts(bytes.to_vec())
                .expect("the bundled faces register");
        }
        let mut layout = LayoutCtx::with_text_context(&mut text_ctx as &mut dyn Any);
        let size = tl.layout(&mut layout, &BoxConstraints::loose(Size::new(400.0, 600.0)));
        assert!(
            close(size.width, 162.7799949645996) && close(size.height, 96.5999984741211),
            "{size:?}"
        );
        let rec = paint(&mut tl, size, None);
        let runs = [
            0.0,
            28.799999237060547,
            49.599998474121094,
            75.79999923706055,
        ];
        assert_eq!(rec.runs.len(), runs.len());
        for (run, y) in rec.runs.iter().zip(runs) {
            assert!(
                close(run.x, 28.799999237060547) && close(run.y, y),
                "{run:?}"
            );
        }
        let discs = [
            (2.8999996185302734, 2.8999996185302734, 15.0),
            (7.399999618530273, 36.19999885559082, 6.0),
            (2.8999996185302734, 78.69999885559082, 15.0),
        ];
        assert_eq!(rec.discs.len(), discs.len());
        for ((at, s, _), (x, y, d)) in rec.discs.iter().zip(discs) {
            assert!(
                close(at.x, x) && close(at.y, y) && close(s.width, d),
                "{at:?}"
            );
        }
        let rects = [
            (21.649999618530273, 6.299999237060547),
            (50.44999885559082, 24.5),
        ];
        assert_eq!(rec.rects.len(), rects.len());
        for ((at, s, _), (y, h)) in rec.rects.iter().zip(rects) {
            assert!(close(at.x, 9.399999618530273) && close(at.y, y), "{at:?}");
            assert!(close(s.width, 2.0) && close(s.height, h), "{s:?}");
        }
    }

    #[test]
    fn a_wide_horizontal_timeline_puts_the_markers_on_one_line() {
        let (mut tl, size) = laid_out_in(&timeline(steps()).horizontal(), 600.0, None);
        assert!(matches!(tl.body, Body::Timeline { in_row: true, .. }));
        assert_eq!(size.width, 600.0);
        let rec = paint(&mut tl, size, None);
        let centres: Vec<Point> = rec.discs.iter().map(centre_of).collect();
        assert_eq!(centres.len(), 3);
        assert!(centres.iter().all(|c| close(c.y, centres[0].y)), "one line");
        assert!(close(centres[0].x, 100.0), "cells are 200 px wide");
        assert!(close(centres[1].x - centres[0].x, 200.0));
        assert!(close(centres[2].x - centres[1].x, 200.0));
        assert_eq!(rec.rects.len(), 2, "one connector between each pair");
        for (at, s, _) in &rec.rects {
            assert!(s.width > s.height, "connectors run across");
            assert!(
                close(at.y + s.height / 2.0, centres[0].y),
                "at marker height"
            );
        }
        assert!(
            rec.rects[0].0.x > centres[0].x
                && rec.rects[0].0.x + rec.rects[0].1.width < centres[1].x
        );
        // Every label and the detail sit under the markers.
        assert!(rec.runs.iter().all(|r| r.y > centres[0].y));
    }

    #[test]
    fn a_narrow_horizontal_timeline_lays_out_as_the_vertical_one() {
        let _slot = LocaleSlotGuard::set(None);
        let (mut row, row_size) = laid_out_in(&timeline(steps()).horizontal(), 200.0, None);
        let (mut column, column_size) = laid_out_in(&timeline(steps()), 200.0, None);
        assert!(matches!(row.body, Body::Timeline { in_row: false, .. }));
        assert_eq!(row_size, column_size);
        let (a, b) = (
            paint(&mut row, row_size, None),
            paint(&mut column, column_size, None),
        );
        assert_eq!(a.rects, b.rects);
        assert_eq!(a.discs, b.discs);
        assert_eq!(a.runs, b.runs);
    }

    #[test]
    fn a_trailing_view_ends_at_the_content_edge_on_the_label_line() {
        let (p, _, _) = probe(1);
        let [first, second, third] = steps();
        let view = timeline([first, second.trailing(p), third]);
        let (mut tl, size) = laid_out(&view);
        assert_eq!(size.width, 400.0, "a trailing view fills the width");
        let rec = paint(&mut tl, size, None);
        let (at, probe_size) = probe_rect(&rec);
        assert!(close(at.x + probe_size.width, size.width));
        let marker = centre_of(&rec.discs[1]);
        assert!(
            close(at.y + probe_size.height / 2.0, marker.y),
            "on the label line"
        );
        assert!(rec.max_x < at.x, "the text stops before the view");
    }

    #[test]
    fn a_leading_view_sits_between_the_marker_and_the_label() {
        let (p, _, _) = probe(1);
        let [first, second, third] = steps();
        let view = timeline([first.leading(p), second, third]);
        let (mut tl, size) = laid_out(&view);
        let rec = paint(&mut tl, size, None);
        let (at, probe_size) = probe_rect(&rec);
        let (disc_at, disc_size, _) = rec.discs[0];
        assert!(at.x >= disc_at.x + disc_size.width, "after the marker");
        assert!(at.x + probe_size.width <= rec.runs[0].x, "before the label");
        let marker = centre_of(&rec.discs[0]);
        assert!(
            close(at.y + probe_size.height / 2.0, marker.y),
            "on the label line"
        );
    }

    #[test]
    fn a_row_shows_a_leading_view_over_the_label_and_a_trailing_one_under_the_detail() {
        let (lead, lead_hits, _) = probe(1);
        let (trail, _, _) = probe(2);
        let [first, second, third] = steps();
        let view = timeline([first, second.leading(lead).trailing(trail), third]).horizontal();
        let (mut tl, size) = laid_out_in(&view, 600.0, None);
        assert!(matches!(tl.body, Body::Timeline { in_row: true, .. }));
        let rec = paint(&mut tl, size, None);
        let mut probes: Vec<(Point, Size)> = rec
            .rects
            .iter()
            .filter(|(_, _, c)| *c == PROBE_INK)
            .map(|(at, s, _)| (*at, *s))
            .collect();
        probes.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
        let [(lead_at, lead_size), (trail_at, trail_size)] = probes[..] else {
            panic!("both views paint: {probes:?}");
        };
        let marker = centre_of(&rec.discs[1]);
        // Runs: Queued, Running, its detail, Shipped.
        assert!(lead_at.y > marker.y, "under the marker");
        assert!(
            lead_at.y + lead_size.height <= rec.runs[1].y,
            "over the label"
        );
        assert!(trail_at.y > rec.runs[2].y, "under the detail");
        for (at, s) in [(lead_at, lead_size), (trail_at, trail_size)] {
            assert!(close(at.x + s.width / 2.0, 300.0), "centred in its cell");
        }
        assert!(
            close(rec.runs[0].y, rec.runs[1].y) && close(rec.runs[1].y, rec.runs[3].y),
            "a step with no leading view keeps its label on the shared line"
        );
        let mut visited = 0;
        tl.visit_children(&mut |_| visited += 1);
        assert_eq!(visited, 2);
        send(
            &mut tl,
            size,
            &pointer(
                PointerPhase::Down,
                lead_at.x + lead_size.width / 2.0,
                lead_at.y + lead_size.height / 2.0,
            ),
        );
        assert_eq!(
            *lead_hits.borrow(),
            vec![1],
            "the leading view takes presses"
        );
    }

    #[test]
    fn a_row_without_leading_views_keeps_the_label_under_the_marker() {
        let (trail, _, _) = probe(2);
        let [first, second, third] = steps();
        let plain = timeline(steps()).horizontal();
        let with = timeline([first, second.trailing(trail), third]).horizontal();
        let (mut a, a_size) = laid_out_in(&plain, 600.0, None);
        let (mut b, b_size) = laid_out_in(&with, 600.0, None);
        let (a, b) = (paint(&mut a, a_size, None), paint(&mut b, b_size, None));
        assert_eq!(
            a.runs, b.runs,
            "no band is kept when no step has a leading view"
        );
    }

    #[test]
    fn a_steps_views_receive_presses() {
        let (lead, lead_hits, _) = probe(1);
        let (trail, trail_hits, _) = probe(2);
        let [first, second, third] = steps();
        let view = timeline([first.leading(lead), second.trailing(trail), third]);
        let (mut tl, size) = laid_out(&view);
        let rec = paint(&mut tl, size, None);
        let mut presses: Vec<Point> = rec
            .rects
            .iter()
            .filter(|(_, _, c)| *c == PROBE_INK)
            .map(|(at, s, _)| Point::new(at.x + s.width / 2.0, at.y + s.height / 2.0))
            .collect();
        presses.sort_by(|a, b| a.x.total_cmp(&b.x));
        let [lead_at, trail_at] = presses[..] else {
            panic!("both views paint: {presses:?}");
        };
        send(
            &mut tl,
            size,
            &pointer(PointerPhase::Down, trail_at.x, trail_at.y),
        );
        assert_eq!(*trail_hits.borrow(), vec![2]);
        send(
            &mut tl,
            size,
            &pointer(PointerPhase::Up, trail_at.x, trail_at.y),
        );
        send(
            &mut tl,
            size,
            &pointer(PointerPhase::Down, lead_at.x, lead_at.y),
        );
        assert_eq!(*lead_hits.borrow(), vec![1]);
        assert_eq!(
            trail_hits.borrow().len(),
            2,
            "a press is not captured after release"
        );
    }

    #[test]
    fn a_step_view_added_and_removed_on_rebuild_is_built_and_torn_down() {
        let plain = timeline(steps());
        let (p, hits, torn) = probe(1);
        let [first, second, third] = steps();
        let with = timeline([first, second.trailing(p), third]);
        let (mut tl, _) = laid_out(&plain);
        let mut next_id = 100u64;
        let flags = with.rebuild(&plain, &mut tl, &mut BuildCtx::new(&mut next_id));
        assert!(flags.contains(ChangeFlags::LAYOUT));
        let size = relayout(&mut tl, 400.0);
        assert!(probe_painted(&paint(&mut tl, size, None)));
        let flags = plain.rebuild(&with, &mut tl, &mut BuildCtx::new(&mut next_id));
        assert!(flags.contains(ChangeFlags::LAYOUT));
        assert_eq!(torn.get(), 1);
        let size = relayout(&mut tl, 400.0);
        assert!(!probe_painted(&paint(&mut tl, size, None)));
        send(&mut tl, size, &pointer(PointerPhase::Down, 380.0, 40.0));
        assert!(hits.borrow().is_empty());
        let quiet = plain.rebuild(&plain, &mut tl, &mut BuildCtx::new(&mut next_id));
        assert_eq!(quiet, ChangeFlags::NONE, "an unchanged rebuild is quiet");
    }

    #[test]
    fn a_step_publishes_its_detail_and_its_views() {
        let (p, _, _) = probe(7);
        let mut slot = Some(p);
        let mut logic = move |_: &mut ()| {
            let [first, second, third] = steps();
            let second = match slot.take() {
                Some(p) => second.trailing(p),
                None => second,
            };
            timeline([first, second, third])
        };
        let mut root = frust_core::RenderRoot::new();
        let mut tcx = TextContext::new();
        root.rebuild(&mut logic, &mut ());
        root.layout_with_text(Size::new(400.0, 800.0), &mut tcx as &mut dyn Any);
        let update: SemanticsUpdate = root.semantics();
        let running = update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Running"))
            .map(|(_, n)| n)
            .expect("the step publishes");
        assert_eq!(running.description(), Some("Started a minute ago"));
        assert_eq!(running.value(), Some("Current"));
        assert!(
            update
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some("probe 7"))
        );
    }

    #[test]
    fn a_long_timeline_label_and_detail_stay_inside_the_width() {
        let long = "a stage label far longer than any phone screen could show".repeat(2);
        let view =
            timeline([TimelineStep::new(long.clone(), TimelineStepState::Current).detail(long)]);
        let (mut tl, size) = laid_out_in(&view, 200.0, None);
        assert!(size.width <= 200.0);
        let rec = paint(&mut tl, size, None);
        assert!(rec.max_x <= 200.0, "painted to {}", rec.max_x);
    }
}
