//! [`glyph_rail`]/[`GlyphRailView`]: the Glyph vertical navigation rail, a
//! column of square tiles between an optional leading slot (a logo) and an
//! optional trailing slot pinned to the bottom (settings, an avatar).
//! [`crate::navbar`] is the horizontal counterpart.
//!
//! A rail with two selections (servers above, modes below, say) is built
//! with [`GlyphRailView::secondary`]: a second group of tiles pinned at the
//! bottom, above the `trailing` slot and below a hairline divider, with its
//! own [`GlyphRailView::secondary_selected`] and
//! [`GlyphRailView::on_secondary_select`]. This is the intended shape for two
//! selections; `trailing` stays for non-selectable content such as a settings
//! button. While the space between the slots holds the whole secondary group
//! plus at least one main row, the main group scrolls in the space above the
//! divider and the secondary group stays pinned at its full height. When it
//! does not, the secondary group is no longer pinned: it flows after its
//! divider at the end of the main scroll content, so every secondary tile is
//! reachable by scrolling and nothing ever paints over or takes input from the
//! `trailing` slot or past the rail bottom. Keys walk the main tiles then the
//! secondary tiles as one sequence; the cursor remembers its group, so a
//! rebuild that changes either group's length never moves it into the other
//! group. Semantics is two `TabList`s (the second labelled by
//! [`GlyphRailView::secondary_label`], default "Secondary"). A rail without
//! secondary items is exactly the single-group rail.
//!
//! Selection is controlled, like [`crate::tabs`]: a tap, Enter or Space
//! reports the item through `on_select`, and the app feeds the confirmed index
//! back through `selected`. The selected tile draws an accent fill at
//! [`SELECTED_FILL_ALPHA`] with accent ink, the rest muted ink, with hover and
//! press washes on top; a badge is an accent pill (an empty string, a dot) that
//! overhangs the tile's top-trailing corner. Labels are not drawn: they are
//! the semantics labels.
//!
//! Each item owns a full-width row at least 44 px tall, its hit target. When
//! the rows exceed the space between the slots, the item area scrolls through
//! a hand-rolled, clipped offset (as [`crate::tabs`] pans its strip) driven by
//! the wheel and by a drag past the touch slop; the slots stay fixed. A row
//! outside the clipped area neither paints nor takes input.
//!
//! The rail is one focus stop: Up/Down (Home/End) move a cursor over enabled
//! items and Enter/Space activate it, unless a slot's focused child takes the
//! key. Semantics: a `TabList` of `Tab`s, each labelled with its badge text
//! appended, carrying the selected state and a click action.

use std::rc::Rc;

use frust::authoring::text::{
    FontFamily, FontWeight, GenericSlot, TextContext, TextLayout, TextStyle,
};
use frust::authoring::{
    Action, AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, ErasedArgCallback, EventCtx,
    EventResult, InputEvent, Key, KeyEvent, LayoutCtx, Modifiers, NamedKey, PaintCtx, PaintScene,
    PointerEvent, PointerPhase, PointerSource, Role, ScrollDelta, SemanticsCtx, View, Widget,
};
use frust::input::{TOUCH_SLOP, WHEEL_LINE_PX};
use frust::{IconData, Theme};
use kurbo::{Point, Rect, RoundedRect, Shape, Size, Vec2};
use peniko::{Brush, Color};

use crate::badge::LayoutGuard;
use crate::press::presses;
use crate::slot::reconcile_view_slot;

/// Default semantics label of the secondary group's `TabList`.
const DEFAULT_SECONDARY_LABEL: &str = "Secondary";
/// Default rail width, logical px.
const DEFAULT_WIDTH: f64 = 56.0;
/// Default tile edge, logical px.
const DEFAULT_ITEM_SIZE: f64 = 40.0;
/// Default tile corner radius, logical px.
const DEFAULT_ITEM_RADIUS: f64 = 10.0;
/// Default minimum space between two tiles, logical px.
const DEFAULT_GAP: f64 = 8.0;
/// The smallest hit target an item row (and the rail width) ever gets.
const MIN_TARGET: f64 = 44.0;
/// Space above the first and below the last thing in the rail, logical px.
const RAIL_PAD_Y: f64 = 8.0;
/// Space between a slot and the item area, logical px.
const SECTION_GAP: f64 = 8.0;
/// The trailing-edge hairline width, logical px.
const BORDER_W: f64 = 1.0;
/// A glyph character's font size as a fraction of the tile edge.
const GLYPH_FRACTION: f64 = 0.45;
/// A vector icon's box edge as a fraction of the tile edge.
const ICON_FRACTION: f64 = 0.5;
/// Alpha of the selected tile's accent fill.
const SELECTED_FILL_ALPHA: f32 = 0.14;
/// Alpha of the hover wash.
const HOVER_WASH_ALPHA: f32 = 0.06;
/// Alpha of the press wash.
const PRESS_WASH_ALPHA: f32 = 0.12;
/// Alpha a disabled item's ink (or tile view) paints at.
const DISABLED_ALPHA: f32 = 0.38;
/// Count-badge pill height, logical px.
const BADGE_H: f64 = 16.0;
/// Count-badge text size, logical px.
const BADGE_FONT_SIZE: f32 = 10.0;
/// Count-badge horizontal padding, logical px.
const BADGE_PAD_X: f64 = 4.0;
/// The plain dot's diameter, logical px.
const BADGE_DOT: f64 = 8.0;
/// The ring around a badge, in the rail's own fill, logical px.
const BADGE_RING: f64 = 1.5;
/// How far a count pill overhangs the tile's top and trailing edges.
const BADGE_OVERHANG: f64 = 4.0;
/// How far the plain dot overhangs the tile's top and trailing edges.
const DOT_OVERHANG: f64 = 2.0;
/// The focus ring's stroke width, logical px.
const FOCUS_RING_W: f64 = 2.0;
/// Corner-rounding tolerance for stroked outlines.
const PATH_TOLERANCE: f64 = 0.1;

// ---- Unthemed fallback constants (Glyph **dark** values) -------------------

/// Rail fill — themed `surface`.
const RAIL_BG: Color = Color::from_rgb8(0x12, 0x14, 0x1a);
/// Trailing hairline — themed `outline_variant`.
const RAIL_BORDER: Color = Color::from_rgb8(0x2a, 0x2d, 0x33);
/// Selected ink, selected fill, badge and focus ring — themed `primary`.
const RAIL_ACCENT: Color = Color::from_rgb8(0xff, 0xb6, 0x27);
/// Unselected ink — themed `on_surface_variant`.
const RAIL_MUTED: Color = Color::from_rgb8(0x6b, 0x65, 0x56);
/// Hover and press wash base — themed `on_surface`.
const RAIL_WASH: Color = Color::from_rgb8(0xf2, 0xea, 0xd9);
/// Badge text — themed `on_primary`.
const RAIL_ON_ACCENT: Color = Color::from_rgb8(0x1a, 0x14, 0x05);

/// The rail's resolved colours.
#[derive(Clone, Copy)]
struct RailColors {
    bg: Color,
    border: Color,
    accent: Color,
    muted: Color,
    wash: Color,
    on_accent: Color,
}

/// Resolve the rail's colours from the theme, falling back to the Glyph
/// **dark** constants with no theme threaded.
fn resolve_colors(theme: Option<&Theme>) -> RailColors {
    match theme {
        Some(theme) => {
            let s = theme.scheme();
            RailColors {
                bg: s.surface,
                border: s.outline_variant,
                accent: s.primary,
                muted: s.on_surface_variant,
                wash: s.on_surface,
                on_accent: s.on_primary,
            }
        }
        None => RailColors {
            bg: RAIL_BG,
            border: RAIL_BORDER,
            accent: RAIL_ACCENT,
            muted: RAIL_MUTED,
            wash: RAIL_WASH,
            on_accent: RAIL_ON_ACCENT,
        },
    }
}

/// `color` with its alpha channel replaced by `alpha`.
fn with_alpha(color: Color, alpha: f32) -> Color {
    let c = color.components;
    Color::new([c[0], c[1], c[2], alpha])
}

/// A tile's ink: accent when selected, else muted, dimmed when disabled.
fn tile_ink(colors: RailColors, selected: bool, enabled: bool) -> Color {
    let base = if selected {
        colors.accent
    } else {
        colors.muted
    };
    if enabled {
        base
    } else {
        with_alpha(base, DISABLED_ALPHA)
    }
}

/// Glyph's UI face stack (IBM Plex Mono): the runs' unthemed family.
fn ui_face() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

/// A view-held, typed selection callback.
type OnSelect<State> = Rc<dyn Fn(&mut State, usize)>;

/// What an item's tile shows.
enum ItemFace<State: 'static> {
    Blank,
    Glyph(String),
    Icon(IconData),
    View(AnyView<State>),
}

/// One rail destination. See [`rail_item`].
pub struct RailItem<State: 'static> {
    label: String,
    face: ItemFace<State>,
    badge: Option<String>,
    enabled: bool,
}

/// Create a rail item whose semantics label is `label` (the label is never
/// drawn). Give it a face with [`RailItem::glyph`], [`RailItem::icon`] or
/// [`RailItem::view`]; the last one set wins.
pub fn rail_item<State: 'static>(label: impl Into<String>) -> RailItem<State> {
    RailItem {
        label: label.into(),
        face: ItemFace::Blank,
        badge: None,
        enabled: true,
    }
}

impl<State: 'static> RailItem<State> {
    /// Show a character run on the tile, as `glyph_nav_item` takes. A
    /// character outside the bundled fonts falls back to the platform's
    /// faces; prefer [`RailItem::icon`] for chrome that must match everywhere.
    pub fn glyph(mut self, glyph: impl Into<String>) -> Self {
        self.face = ItemFace::Glyph(glyph.into());
        self
    }

    /// Show a vector icon on the tile, as `glyph_nav_item_icon` takes, filled
    /// in the item's ink.
    pub fn icon(mut self, icon: impl Into<IconData>) -> Self {
        self.face = ItemFace::Icon(icon.into());
        self
    }

    /// Show an arbitrary view (an avatar, say) on the tile instead of an
    /// icon, centred and given at most the tile's edge. The tile view takes
    /// no pointer input: the rail owns the tap.
    pub fn view(mut self, view: impl View<State>) -> Self {
        self.face = ItemFace::View(AnyView::new(view));
        self
    }

    /// Show a small count at the tile's top-trailing corner; an empty string
    /// draws a plain dot. The text is appended to the semantics label.
    pub fn badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// Enable or disable the item. A disabled item dims, takes no press, and
    /// is skipped by the keyboard cursor. Default `true`.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// A declarative Glyph navigation rail. See the [module docs](self).
pub struct GlyphRailView<State: 'static> {
    items: Vec<RailItem<State>>,
    selected: Option<usize>,
    on_select: Option<OnSelect<State>>,
    width: f64,
    item_size: f64,
    item_radius: f64,
    gap: f64,
    leading: Option<AnyView<State>>,
    trailing: Option<AnyView<State>>,
    secondary: Vec<RailItem<State>>,
    secondary_selected: Option<usize>,
    on_secondary_select: Option<OnSelect<State>>,
    secondary_label: String,
}

/// Create a navigation rail over `items`, with nothing selected and no
/// callback; chain [`GlyphRailView::selected`] and
/// [`GlyphRailView::on_select`].
pub fn glyph_rail<State: 'static>(items: Vec<RailItem<State>>) -> GlyphRailView<State> {
    GlyphRailView {
        items,
        selected: None,
        on_select: None,
        width: DEFAULT_WIDTH,
        item_size: DEFAULT_ITEM_SIZE,
        item_radius: DEFAULT_ITEM_RADIUS,
        gap: DEFAULT_GAP,
        leading: None,
        trailing: None,
        secondary: Vec::new(),
        secondary_selected: None,
        on_secondary_select: None,
        secondary_label: DEFAULT_SECONDARY_LABEL.to_string(),
    }
}

impl<State: 'static> GlyphRailView<State> {
    /// The app-confirmed selected index, or `None` for no selection.
    pub fn selected(mut self, selected: Option<usize>) -> Self {
        self.selected = selected;
        self
    }

    /// Fire `on_select(state, index)` when an enabled item is tapped or
    /// activated from the keyboard. The rail never changes its own selection.
    pub fn on_select(mut self, on_select: impl Fn(&mut State, usize) + 'static) -> Self {
        self.on_select = Some(Rc::new(on_select));
        self
    }

    /// The rail width, logical px. Default 56; never under 44 or the tile
    /// edge.
    pub fn width(mut self, width: f64) -> Self {
        self.width = width.max(0.0);
        self
    }

    /// The tile edge, logical px. Default 40.
    pub fn item_size(mut self, item_size: f64) -> Self {
        self.item_size = item_size.max(0.0);
        self
    }

    /// The tile corner radius, logical px. Default 10; clamped to half the
    /// tile edge.
    pub fn item_radius(mut self, item_radius: f64) -> Self {
        self.item_radius = item_radius.max(0.0);
        self
    }

    /// The minimum space between two tiles, logical px. Default 8; an item
    /// row is never shorter than 44.
    pub fn gap(mut self, gap: f64) -> Self {
        self.gap = gap.max(0.0);
        self
    }

    /// Put `view` above the items (a logo), centred in the rail width.
    pub fn leading(mut self, view: impl View<State>) -> Self {
        self.leading = Some(AnyView::new(view));
        self
    }

    /// Pin `view` to the bottom of the rail (settings, an avatar), centred in
    /// the rail width.
    pub fn trailing(mut self, view: impl View<State>) -> Self {
        self.trailing = Some(AnyView::new(view));
        self
    }

    /// A second group of tiles pinned at the bottom of the rail, above the
    /// `trailing` slot and below a hairline divider, with its own selection.
    /// On a rail too short to pin it, it scrolls after the main tiles instead
    /// (see the [module docs](self)). Indices passed to
    /// [`GlyphRailView::secondary_selected`] and
    /// [`GlyphRailView::on_secondary_select`] are positions in this list.
    pub fn secondary(mut self, items: Vec<RailItem<State>>) -> Self {
        self.secondary = items;
        self
    }

    /// The app-confirmed selected index in the secondary group, or `None`.
    pub fn secondary_selected(mut self, selected: Option<usize>) -> Self {
        self.secondary_selected = selected;
        self
    }

    /// Fire `on_secondary_select(state, index)` when an enabled secondary
    /// tile is tapped or activated from the keyboard. The rail never changes
    /// either selection itself.
    pub fn on_secondary_select(mut self, on_select: impl Fn(&mut State, usize) + 'static) -> Self {
        self.on_secondary_select = Some(Rc::new(on_select));
        self
    }

    /// The semantics label of the secondary group's tab list. Default
    /// "Secondary".
    pub fn secondary_label(mut self, label: impl Into<String>) -> Self {
        self.secondary_label = label.into();
        self
    }
}

/// A minimal retained text run — see [`crate::badge`]'s `GlyphLabel`
/// (duplicated per file, matching this crate's small-helper convention).
struct GlyphLabel {
    content: String,
    layout: Option<TextLayout>,
    guard: LayoutGuard,
}

impl GlyphLabel {
    fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            layout: None,
            guard: LayoutGuard::default(),
        }
    }

    fn set_content(&mut self, content: impl Into<String>) {
        let content = content.into();
        if self.content != content {
            self.content = content;
            self.layout = None;
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, style: &TextStyle) -> Size {
        if let Some(cached) = &self.layout
            && self.guard.matches(style, None)
        {
            return cached.size();
        }
        let stamp = LayoutGuard::stamp(style);
        let text_ctx = ctx.text_context::<TextContext>();
        let laid = text_ctx.layout(&self.content, style, None);
        let size = laid.size();
        self.layout = Some(laid);
        self.guard.record(style, None, stamp);
        size
    }

    fn paint(&self, origin: Point, scene: &mut dyn PaintScene) {
        if let Some(layout) = &self.layout {
            for run in layout.to_scene_runs(origin) {
                scene.draw_glyph_run(run);
            }
        }
    }
}

/// A retained tile face. The view's pod is boxed: it dwarfs the others.
enum FaceSlot {
    Blank,
    Glyph { run: Box<GlyphLabel>, size: Size },
    Icon(IconData),
    View(Box<Option<ChildPod>>),
}

impl FaceSlot {
    fn build<State: 'static>(face: &ItemFace<State>, ctx: &mut BuildCtx<'_>) -> FaceSlot {
        match face {
            ItemFace::Blank => FaceSlot::Blank,
            ItemFace::Glyph(s) => FaceSlot::Glyph {
                run: Box::new(GlyphLabel::new(s.clone())),
                size: Size::ZERO,
            },
            ItemFace::Icon(icon) => FaceSlot::Icon(icon.clone()),
            ItemFace::View(v) => {
                FaceSlot::View(Box::new(Some(frust::authoring::build_child(v, ctx))))
            }
        }
    }

    /// Diff `prev` against `next` in place: a view stays a view and is diffed,
    /// an unchanged glyph or icon is kept, anything else is replaced.
    fn reconcile<State: 'static>(
        &mut self,
        prev: &ItemFace<State>,
        next: &ItemFace<State>,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        match (prev, next) {
            (ItemFace::View(a), ItemFace::View(b)) => {
                if let FaceSlot::View(pod) = self {
                    return reconcile_view_slot(Some(a), Some(b), pod, ctx);
                }
            }
            (ItemFace::Glyph(a), ItemFace::Glyph(b)) if a == b => return ChangeFlags::NONE,
            (ItemFace::Icon(a), ItemFace::Icon(b)) if a.same(b) => return ChangeFlags::NONE,
            (ItemFace::Blank, ItemFace::Blank) => return ChangeFlags::NONE,
            _ => {}
        }
        if let (ItemFace::View(old), Some(pod)) = (prev, self.pod_mut()) {
            frust::authoring::teardown_child(old, pod, ctx);
        }
        *self = FaceSlot::build(next, ctx);
        ChangeFlags::LAYOUT | ChangeFlags::PAINT
    }

    fn pod(&self) -> Option<&ChildPod> {
        match self {
            FaceSlot::View(pod) => Option::as_ref(pod),
            _ => None,
        }
    }

    fn pod_mut(&mut self) -> Option<&mut ChildPod> {
        match self {
            FaceSlot::View(pod) => Option::as_mut(pod),
            _ => None,
        }
    }
}

/// One retained item.
struct RailEntry {
    face: FaceSlot,
    label: String,
    badge: Option<String>,
    badge_run: GlyphLabel,
    badge_size: Size,
    enabled: bool,
}

impl RailEntry {
    fn build<State: 'static>(item: &RailItem<State>, ctx: &mut BuildCtx<'_>) -> RailEntry {
        RailEntry {
            face: FaceSlot::build(&item.face, ctx),
            label: item.label.clone(),
            badge: item.badge.clone(),
            badge_run: GlyphLabel::new(item.badge.clone().unwrap_or_default()),
            badge_size: Size::ZERO,
            enabled: item.enabled,
        }
    }

    fn update<State: 'static>(
        &mut self,
        prev: &RailItem<State>,
        next: &RailItem<State>,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.label != next.label {
            self.label = next.label.clone();
            // Semantics only; `PAINT` is what re-runs the semantics pass.
            flags |= ChangeFlags::PAINT;
        }
        if prev.badge != next.badge {
            self.badge = next.badge.clone();
            self.badge_run
                .set_content(next.badge.clone().unwrap_or_default());
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.enabled != next.enabled {
            self.enabled = next.enabled;
            // The glyph run's ink is baked at layout.
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags | self.face.reconcile(&prev.face, &next.face, ctx)
    }

    /// The semantics label: the item label, then any badge text.
    fn semantics_label(&self) -> String {
        match self.badge.as_deref() {
            Some(badge) if !badge.is_empty() => format!("{}, {badge}", self.label),
            _ => self.label.clone(),
        }
    }
}

/// Tear down an item's tile view, when it has one.
fn teardown_item<State: 'static>(
    item: &RailItem<State>,
    entry: &mut RailEntry,
    ctx: &mut BuildCtx<'_>,
) {
    if let (ItemFace::View(v), Some(pod)) = (&item.face, entry.face.pod_mut()) {
        frust::authoring::teardown_child(v, pod, ctx);
    }
}

/// Reconcile the item list positionally: shared indices diff in place,
/// surplus entries are torn down, new ones are built.
fn reconcile_items<State: 'static>(
    prev: &[RailItem<State>],
    next: &[RailItem<State>],
    entries: &mut Vec<RailEntry>,
    ctx: &mut BuildCtx<'_>,
) -> ChangeFlags {
    let mut flags = ChangeFlags::NONE;
    while entries.len() > next.len() {
        let i = entries.len() - 1;
        if let (Some(mut entry), Some(item)) = (entries.pop(), prev.get(i)) {
            teardown_item(item, &mut entry, ctx);
        }
        flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
    }
    for (i, item) in next.iter().enumerate() {
        match (entries.get_mut(i), prev.get(i)) {
            (Some(entry), Some(old)) => flags |= entry.update(old, item, ctx),
            (Some(entry), None) => {
                *entry = RailEntry::build(item, ctx);
                flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
            }
            (None, _) => {
                entries.push(RailEntry::build(item, ctx));
                flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
            }
        }
    }
    flags
}

/// One of the rail's two tile groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Main,
    Secondary,
}

/// The confirmed selection of both groups, copied out so it can be read while
/// entries are borrowed mutably.
#[derive(Clone, Copy)]
struct Selection {
    main: Option<usize>,
    secondary: Option<usize>,
}

impl Selection {
    /// Whether tile `index` of `group` is its group's confirmed selection.
    fn is_selected(self, group: Group, index: usize) -> bool {
        let selected = match group {
            Group::Main => self.main,
            Group::Secondary => self.secondary,
        };
        selected == Some(index)
    }
}

/// How the rail numbers its semantics nodes: per published group, its
/// `TabList` and then one `Tab` per tile, the main group first. A routed
/// action's slot is a position in this order. The semantics pass publishes by
/// walking [`SlotMap::groups`] and the `Click` handler resolves a slot through
/// [`SlotMap::tab`], so the two cannot drift apart.
#[derive(Clone, Copy)]
struct SlotMap {
    main_len: usize,
    sec_len: usize,
}

impl SlotMap {
    /// The published groups and their tile counts, in slot order: the main
    /// group always, the secondary group only when it has tiles.
    fn groups(self) -> impl Iterator<Item = (Group, usize)> {
        let secondary = (self.sec_len > 0).then_some((Group::Secondary, self.sec_len));
        std::iter::once((Group::Main, self.main_len)).chain(secondary)
    }

    /// The tile (group, local index) whose `Tab` holds `slot`; `None` for a
    /// `TabList` slot or one past the last tab.
    fn tab(self, slot: usize) -> Option<(Group, usize)> {
        // `list` is the current group's `TabList` slot; its tabs follow.
        let mut list = 0;
        for (group, len) in self.groups() {
            if slot > list && slot <= list + len {
                return Some((group, slot - list - 1));
            }
            list += len + 1;
        }
        None
    }
}

/// The item-area geometry from the last layout, copied out so tile rects can
/// be computed while entries are borrowed mutably.
#[derive(Clone, Copy)]
struct Geom {
    width: f64,
    item_size: f64,
    pitch: f64,
    view_top: f64,
    view_h: f64,
    scroll_y: f64,
    /// How many main tiles there are; later indices are secondary.
    main_len: usize,
    /// How many secondary tiles there are.
    sec_len: usize,
    /// The secondary group's top at the current offset.
    sec_top: f64,
    /// Whether the secondary group is pinned below the viewport; else it
    /// flows inside the viewport after the main tiles.
    sec_pinned: bool,
}

impl Geom {
    /// Tile `i`'s full-width row (its hit target), widget-local. Indices
    /// past the main group are the secondary group's.
    fn row(&self, i: usize) -> Rect {
        let y = if i < self.main_len {
            self.view_top + i as f64 * self.pitch - self.scroll_y
        } else {
            self.sec_top + (i - self.main_len) as f64 * self.pitch
        };
        Rect::new(0.0, y, self.width, y + self.pitch)
    }

    /// Item `i`'s tile, centred in its row, widget-local.
    fn tile(&self, i: usize) -> Rect {
        let row = self.row(i);
        let x = (self.width - self.item_size) / 2.0;
        let y = row.y0 + (self.pitch - self.item_size) / 2.0;
        Rect::new(x, y, x + self.item_size, y + self.item_size)
    }

    /// The clipped item area, widget-local.
    fn viewport(&self) -> Rect {
        Rect::new(0.0, self.view_top, self.width, self.view_top + self.view_h)
    }

    /// The secondary group's area at the current offset, widget-local.
    fn sec_area(&self) -> Rect {
        let h = self.sec_len as f64 * self.pitch;
        Rect::new(0.0, self.sec_top, self.width, self.sec_top + h)
    }

    /// Whether tile `i` moves with the scroll offset: every main tile, and
    /// the secondary ones once the group flows.
    fn scrolls(&self, i: usize) -> bool {
        i < self.main_len || !self.sec_pinned
    }

    /// Whether tile `i`'s row is worth painting: a scrolling row must touch
    /// the viewport (the clip trims the rest).
    fn row_visible(&self, i: usize) -> bool {
        if !self.scrolls(i) {
            return true;
        }
        let (row, view) = (self.row(i), self.viewport());
        row.y1 >= view.y0 && row.y0 <= view.y1
    }
}

/// The count pill (or the plain dot, for an empty badge) of a tile, widget-local.
fn badge_rect(tile: Rect, text_width: f64, dot: bool) -> Rect {
    if dot {
        let right = tile.x1 + DOT_OVERHANG;
        let top = tile.y0 - DOT_OVERHANG;
        return Rect::new(right - BADGE_DOT, top, right, top + BADGE_DOT);
    }
    let w = (text_width + 2.0 * BADGE_PAD_X).max(BADGE_H);
    let right = tile.x1 + BADGE_OVERHANG;
    let top = tile.y0 - BADGE_OVERHANG;
    Rect::new(right - w, top, right, top + BADGE_H)
}

/// Everything a tile's paint reads besides its own entry, copied out of the
/// widget so a group's entries can be borrowed mutably.
struct TileLook {
    /// The widget's paint origin.
    o: Point,
    geom: Geom,
    colors: RailColors,
    radius: f64,
    item_size: f64,
    selection: Selection,
    /// The item (of the one sequence) that draws the focus ring, if any.
    cursor: Option<usize>,
    pressed: Option<usize>,
    hovered: Option<usize>,
}

/// Paint `group`'s tiles, whose first tile is item `base` of the one
/// sequence, skipping scrolling rows outside the viewport.
fn paint_group(
    entries: &mut [RailEntry],
    group: Group,
    base: usize,
    look: &TileLook,
    ctx: &mut PaintCtx,
    scene: &mut dyn PaintScene,
) {
    for (j, entry) in entries.iter_mut().enumerate() {
        let i = base + j;
        if look.geom.row_visible(i) {
            let selected = look.selection.is_selected(group, j);
            paint_tile(entry, i, selected, look, ctx, scene);
        }
    }
}

/// Paint one tile — item `i` of the one sequence — with its selected fill,
/// washes, face, badge and focus ring.
fn paint_tile(
    entry: &mut RailEntry,
    i: usize,
    selected: bool,
    look: &TileLook,
    ctx: &mut PaintCtx,
    scene: &mut dyn PaintScene,
) {
    let TileLook {
        o,
        geom,
        colors,
        radius,
        item_size,
        ..
    } = *look;
    let tile = geom.tile(i);
    let tile_o = o + tile.origin().to_vec2();
    let ink = tile_ink(colors, selected, entry.enabled);
    if selected {
        scene.fill_rounded_rect(
            tile_o,
            tile.size(),
            radius,
            with_alpha(colors.accent, SELECTED_FILL_ALPHA),
        );
    }
    if entry.enabled {
        let wash = if look.pressed == Some(i) {
            Some(PRESS_WASH_ALPHA)
        } else if look.hovered == Some(i) {
            Some(HOVER_WASH_ALPHA)
        } else {
            None
        };
        if let Some(alpha) = wash {
            scene.fill_rounded_rect(tile_o, tile.size(), radius, with_alpha(colors.wash, alpha));
        }
    }
    match &mut entry.face {
        FaceSlot::Blank => {}
        FaceSlot::Glyph { run, size } => {
            let at = tile_o
                + Vec2::new(
                    (tile.width() - size.width) / 2.0,
                    (tile.height() - size.height) / 2.0,
                );
            run.paint(at, scene);
        }
        FaceSlot::Icon(icon) => {
            let (path, design) = icon.resolve();
            let edge = item_size * ICON_FRACTION;
            let scale = if design > 0.0 { edge / design } else { 1.0 };
            let scaled = kurbo::Affine::scale(scale) * path;
            let inset = (item_size - edge) / 2.0;
            let at = tile_o + Vec2::new(inset, inset);
            scene.fill_path(at, &scaled, &Brush::Solid(ink));
        }
        FaceSlot::View(pod) => {
            if let Some(pod) = Option::as_mut(pod) {
                if !entry.enabled {
                    scene.push_layer(tile_o, tile.size(), DISABLED_ALPHA);
                }
                pod.paint_child(ctx, scene);
                if !entry.enabled {
                    scene.pop_layer();
                }
            }
        }
    }
    if let Some(badge) = entry.badge.as_deref() {
        let pill = badge_rect(tile, entry.badge_size.width, badge.is_empty());
        let outer = pill.inflate(BADGE_RING, BADGE_RING);
        scene.fill_rounded_rect(
            o + outer.origin().to_vec2(),
            outer.size(),
            outer.height() / 2.0,
            colors.bg,
        );
        scene.fill_rounded_rect(
            o + pill.origin().to_vec2(),
            pill.size(),
            pill.height() / 2.0,
            colors.accent,
        );
        if !badge.is_empty() {
            let at = o
                + pill.origin().to_vec2()
                + Vec2::new(
                    (pill.width() - entry.badge_size.width) / 2.0,
                    (pill.height() - entry.badge_size.height) / 2.0,
                );
            entry.badge_run.paint(at, scene);
        }
    }
    if look.cursor == Some(i) {
        let outline = RoundedRect::from_rect(
            Rect::from_origin_size(Point::ORIGIN, tile.size())
                .inflate(FOCUS_RING_W / 2.0, FOCUS_RING_W / 2.0),
            radius + FOCUS_RING_W / 2.0,
        );
        scene.stroke_path(
            tile_o,
            &outline.to_path(PATH_TOLERANCE),
            FOCUS_RING_W,
            &Brush::Solid(colors.accent),
        );
    }
}

/// Which group's selected tile the next layout scrolls into view.
#[derive(Clone, Copy)]
enum RevealGroup {
    Main,
    Secondary,
}

/// The retained widget for a [`GlyphRailView`].
pub struct GlyphRailWidget {
    entries: Vec<RailEntry>,
    selected: Option<usize>,
    on_select: Option<ErasedArgCallback<usize>>,
    width: f64,
    item_size: f64,
    item_radius: f64,
    gap: f64,
    leading: Option<ChildPod>,
    trailing: Option<ChildPod>,
    sec_entries: Vec<RailEntry>,
    sec_selected: Option<usize>,
    on_sec_select: Option<ErasedArgCallback<usize>>,
    sec_label: String,
    /// The secondary group's top, widget-local, at the current offset (kept
    /// in step with the offset while the group flows).
    sec_top: f64,
    /// Whether the last layout pinned the secondary group below the viewport;
    /// else it flows at the end of the scroll content.
    sec_pinned: bool,

    /// The rail's size from the last layout.
    size: Size,
    /// The item row height from the last layout.
    pitch: f64,
    /// The item area's top and height from the last layout.
    view_top: f64,
    view_h: f64,
    /// How far the rows exceed the item area; `0` when they fit.
    overflow: f64,
    /// Retained scroll offset, clamped to `[0, overflow]`.
    scroll_y: f64,
    /// Set when a confirmed selection changed; the next layout scrolls that
    /// group's selected tile into view.
    reveal_selected: Option<RevealGroup>,

    /// The hovered item, self-corrected from `PaintCtx::is_hovered`.
    hovered: Option<usize>,
    /// The pressed item's wash; follows the pointer in and out while armed.
    pressed: Option<usize>,
    /// The item a `Down` armed, cleared on `Up`/`Cancel`.
    captured: Option<usize>,
    /// Whether a `Down` armed a gesture (an item press and/or a pan).
    down_active: bool,
    /// Whether the armed gesture crossed the slop and became a pan.
    panning: bool,
    down_start: Point,
    last_pan: Point,
    /// The keyboard focus cursor, as (group, index in that group) so a
    /// rebuild that changes a group's length cannot move it across groups.
    cursor: Option<(Group, usize)>,
}

impl<State: 'static> View<State> for GlyphRailView<State> {
    type Element = GlyphRailWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> GlyphRailWidget {
        GlyphRailWidget {
            entries: self
                .items
                .iter()
                .map(|item| RailEntry::build(item, ctx))
                .collect(),
            selected: self.selected,
            on_select: self
                .on_select
                .as_ref()
                .map(frust::authoring::erase_callback_arg),
            width: self.width,
            item_size: self.item_size,
            item_radius: self.item_radius,
            gap: self.gap,
            leading: self
                .leading
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            trailing: self
                .trailing
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            sec_entries: self
                .secondary
                .iter()
                .map(|item| RailEntry::build(item, ctx))
                .collect(),
            sec_selected: self.secondary_selected,
            on_sec_select: self
                .on_secondary_select
                .as_ref()
                .map(frust::authoring::erase_callback_arg),
            sec_label: self.secondary_label.clone(),
            sec_top: 0.0,
            sec_pinned: true,
            size: Size::ZERO,
            pitch: 0.0,
            view_top: 0.0,
            view_h: 0.0,
            overflow: 0.0,
            scroll_y: 0.0,
            reveal_selected: Some(RevealGroup::Main),
            hovered: None,
            pressed: None,
            captured: None,
            down_active: false,
            panning: false,
            down_start: Point::ZERO,
            last_pan: Point::ZERO,
            cursor: None,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut GlyphRailWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        // Closures aren't comparable: always reinstall the adapter.
        element.on_select = self
            .on_select
            .as_ref()
            .map(frust::authoring::erase_callback_arg);
        element.on_sec_select = self
            .on_secondary_select
            .as_ref()
            .map(frust::authoring::erase_callback_arg);
        let mut flags = ChangeFlags::NONE;
        if prev.width != self.width
            || prev.item_size != self.item_size
            || prev.item_radius != self.item_radius
            || prev.gap != self.gap
        {
            element.width = self.width;
            element.item_size = self.item_size;
            element.item_radius = self.item_radius;
            element.gap = self.gap;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.selected != self.selected {
            element.selected = self.selected;
            element.reveal_selected = Some(RevealGroup::Main);
            // Glyph-run ink is baked at layout.
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.secondary_selected != self.secondary_selected {
            element.sec_selected = self.secondary_selected;
            // A main change in the same rebuild wins.
            if prev.selected == self.selected {
                element.reveal_selected = Some(RevealGroup::Secondary);
            }
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.secondary_label != self.secondary_label {
            element.sec_label = self.secondary_label.clone();
            flags |= ChangeFlags::PAINT;
        }
        flags |= reconcile_items(&prev.items, &self.items, &mut element.entries, ctx);
        flags |= reconcile_items(
            &prev.secondary,
            &self.secondary,
            &mut element.sec_entries,
            ctx,
        );
        flags |= reconcile_view_slot(
            prev.leading.as_ref(),
            self.leading.as_ref(),
            &mut element.leading,
            ctx,
        );
        flags |= reconcile_view_slot(
            prev.trailing.as_ref(),
            self.trailing.as_ref(),
            &mut element.trailing,
            ctx,
        );
        // Items reconcile by position: a count change can put another item at
        // an armed or hovered index.
        let shifted =
            prev.items.len() != self.items.len() || prev.secondary.len() != self.secondary.len();
        // An armed press on an item that vanished, was disabled or may now
        // name another item ends here.
        if let Some(c) = element.captured
            && (shifted || !element.enabled(c))
        {
            element.captured = None;
            element.pressed = None;
            flags |= ChangeFlags::PAINT;
        }
        if element
            .hovered
            .is_some_and(|h| shifted || !element.enabled(h))
        {
            element.hovered = None;
            flags |= ChangeFlags::PAINT;
        }
        // The cursor keeps its group and local index while that tile exists
        // and is enabled; otherwise it falls back to the selection.
        if let Some((group, j)) = element.cursor
            && !element.item_enabled(group, j)
        {
            element.cursor = None;
            flags |= ChangeFlags::PAINT;
        }
        flags
    }

    fn teardown(&self, element: &mut GlyphRailWidget, ctx: &mut BuildCtx<'_>) {
        for (item, entry) in self.items.iter().zip(element.entries.iter_mut()) {
            teardown_item(item, entry, ctx);
        }
        for (item, entry) in self.secondary.iter().zip(element.sec_entries.iter_mut()) {
            teardown_item(item, entry, ctx);
        }
        if let (Some(v), Some(p)) = (&self.leading, element.leading.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
        if let (Some(v), Some(p)) = (&self.trailing, element.trailing.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
    }
}

impl GlyphRailWidget {
    fn geom(&self) -> Geom {
        Geom {
            width: self.size.width,
            item_size: self.item_size,
            pitch: self.pitch,
            view_top: self.view_top,
            view_h: self.view_h,
            scroll_y: self.scroll_y,
            main_len: self.entries.len(),
            sec_len: self.sec_entries.len(),
            sec_top: self.sec_top,
            sec_pinned: self.sec_pinned,
        }
    }

    fn selection(&self) -> Selection {
        Selection {
            main: self.selected,
            secondary: self.sec_selected,
        }
    }

    fn slot_map(&self) -> SlotMap {
        SlotMap {
            main_len: self.entries.len(),
            sec_len: self.sec_entries.len(),
        }
    }

    /// How many tiles there are across both groups.
    fn total(&self) -> usize {
        self.entries.len() + self.sec_entries.len()
    }

    /// Index `i` of the one sequence (main tiles, then secondary ones) as
    /// (group, index in that group).
    fn split(&self, i: usize) -> (Group, usize) {
        let main = self.entries.len();
        if i < main {
            (Group::Main, i)
        } else {
            (Group::Secondary, i - main)
        }
    }

    /// Tile `j` of `group` as an index of the one sequence.
    fn flat(&self, group: Group, j: usize) -> usize {
        match group {
            Group::Main => j,
            Group::Secondary => self.entries.len() + j,
        }
    }

    /// `group`'s retained tiles.
    fn group_entries(&self, group: Group) -> &[RailEntry] {
        match group {
            Group::Main => &self.entries,
            Group::Secondary => &self.sec_entries,
        }
    }

    /// Whether tile `j` of `group` exists and is enabled.
    fn item_enabled(&self, group: Group, j: usize) -> bool {
        self.group_entries(group).get(j).is_some_and(|e| e.enabled)
    }

    /// Whether item `i` of the one sequence exists and is enabled.
    fn enabled(&self, i: usize) -> bool {
        let (group, j) = self.split(i);
        self.item_enabled(group, j)
    }

    /// Every tile, main then secondary, mutably.
    fn all_entries_mut(&mut self) -> impl Iterator<Item = &mut RailEntry> {
        self.entries.iter_mut().chain(self.sec_entries.iter_mut())
    }

    /// The item whose row contains widget-local `pos`, in either group. A
    /// flowing secondary row answers only inside the viewport.
    fn hit_index(&self, pos: Point) -> Option<usize> {
        let geom = self.geom();
        if self.pitch <= 0.0 {
            return None;
        }
        let in_view = geom.viewport().contains(pos);
        if in_view {
            let i = ((pos.y - self.view_top + self.scroll_y) / self.pitch).floor();
            if i >= 0.0 && (i as usize) < self.entries.len() {
                return Some(i as usize);
            }
        }
        if geom.sec_area().contains(pos) && (self.sec_pinned || in_view) {
            let i = ((pos.y - self.sec_top) / self.pitch).floor();
            if i < 0.0 {
                return None;
            }
            let i = i as usize;
            return (i < self.sec_entries.len()).then_some(self.entries.len() + i);
        }
        None
    }

    /// The enabled item under `pos`, if any.
    fn enabled_hit(&self, pos: Point) -> Option<usize> {
        self.hit_index(pos).filter(|&i| self.enabled(i))
    }

    fn set_scroll_y(&mut self, value: f64) {
        self.scroll_y = value.clamp(0.0, self.overflow);
        self.sync_flowing_group();
        self.place_tile_views();
    }

    /// A flowing secondary group sits after the main rows and the divider
    /// gap, at the current offset.
    fn sync_flowing_group(&mut self) {
        if !self.sec_pinned {
            let main_h = self.entries.len() as f64 * self.pitch;
            self.sec_top = self.view_top + main_h + SECTION_GAP - self.scroll_y;
        }
    }

    /// Item `i`'s row top in scroll-content space (`0` is the viewport top at
    /// no offset), or `None` for a pinned row, which never scrolls.
    fn content_top(&self, i: usize) -> Option<f64> {
        let geom = self.geom();
        if i >= self.total() || !geom.scrolls(i) {
            return None;
        }
        Some(geom.row(i).y0 - self.view_top + self.scroll_y)
    }

    /// Scroll the least amount that shows item `i`'s whole row.
    fn reveal(&mut self, i: usize) {
        if self.overflow <= 0.0 {
            return;
        }
        let Some(top) = self.content_top(i) else {
            return;
        };
        let bottom = top + self.pitch;
        if top < self.scroll_y {
            self.set_scroll_y(top);
        } else if bottom > self.scroll_y + self.view_h {
            self.set_scroll_y(bottom - self.view_h);
        }
    }

    /// Centre every laid-out tile view in its tile at the current offset.
    fn place_tile_views(&mut self) {
        let geom = self.geom();
        for (i, entry) in self.all_entries_mut().enumerate() {
            if let Some(pod) = entry.face.pod_mut() {
                let tile = geom.tile(i);
                let s = pod.size();
                pod.set_origin(Point::new(
                    tile.x0 + (tile.width() - s.width) / 2.0,
                    tile.y0 + (tile.height() - s.height) / 2.0,
                ));
            }
        }
    }

    /// The first enabled item at or past `from` stepping by `dir`.
    fn next_enabled(&self, from: isize, dir: isize) -> Option<usize> {
        let mut i = from;
        while i >= 0 && (i as usize) < self.total() {
            if self.enabled(i as usize) {
                return Some(i as usize);
            }
            i += dir;
        }
        None
    }

    /// The keyboard cursor as an index of the one sequence: the last one
    /// set, else the (main, then secondary) selection, else the first enabled
    /// item — always an enabled item, or `None`.
    fn current_cursor(&self) -> Option<usize> {
        let in_group = |group: Group, j: Option<usize>| {
            j.filter(|&j| self.item_enabled(group, j))
                .map(|j| self.flat(group, j))
        };
        self.cursor
            .and_then(|(group, j)| in_group(group, Some(j)))
            .or_else(|| in_group(Group::Main, self.selected))
            .or_else(|| in_group(Group::Secondary, self.sec_selected))
            .or_else(|| self.next_enabled(0, 1))
    }

    /// Whether a slot (or a tile view) holds the live focus session.
    fn slot_holds_focus(&self) -> bool {
        self.pods().any(ChildPod::holds_live_focus)
    }

    /// Every owned pod, in paint order.
    fn pods(&self) -> impl Iterator<Item = &ChildPod> {
        self.leading
            .iter()
            .chain(self.entries.iter().filter_map(|e| e.face.pod()))
            .chain(self.sec_entries.iter().filter_map(|e| e.face.pod()))
            .chain(self.trailing.iter())
    }

    /// Every owned pod, mutably, in paint order.
    fn pods_mut(&mut self) -> impl Iterator<Item = &mut ChildPod> {
        self.leading
            .iter_mut()
            .chain(self.entries.iter_mut().filter_map(|e| e.face.pod_mut()))
            .chain(self.sec_entries.iter_mut().filter_map(|e| e.face.pod_mut()))
            .chain(self.trailing.iter_mut())
    }

    /// Report tile `j` of `group` to that group's own callback.
    fn activate(&mut self, ctx: &mut EventCtx, group: Group, j: usize) {
        let cb = match group {
            Group::Main => self.on_select.as_mut(),
            Group::Secondary => self.on_sec_select.as_mut(),
        };
        if let Some(cb) = cb {
            cb(ctx, j);
        }
        ctx.request_redraw();
    }

    /// A key while the rail itself holds focus.
    fn key(&mut self, ctx: &mut EventCtx, key: &KeyEvent) -> EventResult {
        if key.is_activation() {
            return match self.current_cursor() {
                Some(i) => {
                    let (group, j) = self.split(i);
                    self.cursor = Some((group, j));
                    self.activate(ctx, group, j);
                    EventResult::Handled
                }
                None => EventResult::Ignored,
            };
        }
        if key.modifiers != Modifiers::default() {
            return EventResult::Ignored;
        }
        let Key::Named(named) = &key.key else {
            return EventResult::Ignored;
        };
        let last = self.total() as isize - 1;
        let current = self.current_cursor();
        let next = match named {
            NamedKey::ArrowDown => current.and_then(|c| self.next_enabled(c as isize + 1, 1)),
            NamedKey::ArrowUp => current.and_then(|c| self.next_enabled(c as isize - 1, -1)),
            NamedKey::Home => self.next_enabled(0, 1),
            NamedKey::End => self.next_enabled(last, -1),
            _ => return EventResult::Ignored,
        };
        // An arrow at either end is still answered, so it never scrolls an
        // ancestor.
        if let Some(n) = next.or(current)
            && self.cursor != Some(self.split(n))
        {
            self.cursor = Some(self.split(n));
            self.reveal(n);
            ctx.request_redraw();
        }
        EventResult::Handled
    }

    /// A pointer event no slot took.
    fn pointer(&mut self, ctx: &mut EventCtx, p: &PointerEvent) -> EventResult {
        match p.phase {
            PointerPhase::Down => {
                if !presses(p) {
                    return EventResult::Ignored;
                }
                let hit = self.enabled_hit(p.position);
                let geom = self.geom();
                // A disabled scrolling row still starts a pan.
                let on_scroll = self.hit_index(p.position).is_some_and(|i| geom.scrolls(i));
                if hit.is_none() && !(self.overflow > 0.0 && on_scroll) {
                    return EventResult::Ignored;
                }
                // Only a mouse press claims focus; a touch tap leaves a focused
                // field its session.
                if hit.is_some() && ctx.pointer_id().source == PointerSource::Mouse {
                    ctx.request_focus();
                }
                self.down_start = p.position;
                self.panning = false;
                self.down_active = true;
                self.pressed = hit;
                self.captured = hit;
                if let Some(i) = hit {
                    self.cursor = Some(self.split(i));
                }
                ctx.capture_pointer();
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Move => {
                if !self.down_active {
                    // Hover: claim on every move the hit test passes.
                    let hit = self.enabled_hit(p.position);
                    if hit.is_some() {
                        ctx.claim_hover();
                    }
                    if hit != self.hovered {
                        self.hovered = hit;
                        ctx.request_redraw();
                    }
                    return EventResult::Ignored;
                }
                if self.panning {
                    // Finger down reveals earlier items: the offset decreases.
                    let dy = p.position.y - self.last_pan.y;
                    self.last_pan = p.position;
                    self.set_scroll_y(self.scroll_y - dy);
                    ctx.request_redraw();
                } else if self.overflow > 0.0
                    && self.captured.is_none_or(|c| self.geom().scrolls(c))
                    && (p.position.y - self.down_start.y).abs() > TOUCH_SLOP
                {
                    // Crossed the slop: the gesture is a pan, and the release
                    // selects nothing.
                    self.panning = true;
                    self.pressed = None;
                    self.last_pan = p.position;
                    ctx.request_redraw();
                } else if let Some(cap) = self.captured {
                    let inside = self.hit_index(p.position) == Some(cap);
                    let pressed = inside.then_some(cap);
                    if pressed != self.pressed {
                        self.pressed = pressed;
                        ctx.request_redraw();
                    }
                }
                EventResult::Handled
            }
            PointerPhase::Up => {
                if !self.down_active {
                    return EventResult::Ignored;
                }
                if !self.panning
                    && let Some(cap) = self.captured
                    && self.hit_index(p.position) == Some(cap)
                {
                    let (group, j) = self.split(cap);
                    self.activate(ctx, group, j);
                }
                self.end_gesture();
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Cancel => {
                if !self.down_active {
                    return EventResult::Ignored;
                }
                self.end_gesture();
                ctx.request_redraw();
                EventResult::Handled
            }
        }
    }

    fn end_gesture(&mut self) {
        self.pressed = None;
        self.captured = None;
        self.down_active = false;
        self.panning = false;
    }
}

impl Widget for GlyphRailWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        // Resolve every style up front so the theme borrow ends before the
        // `&mut ctx` shaping calls below.
        let theme = Theme::from_layout_ctx(ctx);
        let colors = resolve_colors(theme);
        let glyph_family = theme.map_or_else(ui_face, |t| t.type_scale.title_medium.family.clone());
        let badge_style = TextStyle::new(BADGE_FONT_SIZE, colors.on_accent)
            .with_family(theme.map_or_else(ui_face, |t| t.type_scale.label_small.family.clone()))
            .with_weight(FontWeight::MEDIUM);
        let glyph_px = (self.item_size * GLYPH_FRACTION) as f32;
        let glyph_style = |ink: Color| {
            TextStyle::new(glyph_px, ink)
                .with_family(glyph_family.clone())
                .with_weight(FontWeight::REGULAR)
        };

        let width = self.width.max(self.item_size).max(MIN_TARGET);
        let max_h = bc.max().height;
        let slot_bc = BoxConstraints::loose(Size::new(width, max_h));
        let lead = self.leading.as_mut().map(|p| p.layout_child(ctx, &slot_bc));
        let trail = self
            .trailing
            .as_mut()
            .map(|p| p.layout_child(ctx, &slot_bc));

        let pitch = (self.item_size + self.gap).max(MIN_TARGET);
        let content_h = self.entries.len() as f64 * pitch;
        let sec_h = self.sec_entries.len() as f64 * pitch;
        let top = RAIL_PAD_Y + lead.map_or(0.0, |s| s.height + SECTION_GAP);
        let bottom = RAIL_PAD_Y + trail.map_or(0.0, |s| s.height + SECTION_GAP);
        // The secondary group and its divider gap sit above the bottom slot.
        let sec_block = if self.sec_entries.is_empty() {
            0.0
        } else {
            sec_h + SECTION_GAP
        };
        let height = if max_h.is_finite() {
            max_h
        } else {
            top + content_h + sec_block + bottom
        };
        let size = bc.constrain(Size::new(width, height));
        // The space between the slots. The secondary group is pinned while
        // it fits there with at least one main row (or the whole main group,
        // when that is shorter); otherwise it flows after the main rows.
        let between = size.height - top - bottom;
        let min_main = content_h.min(pitch);
        self.sec_pinned = self.sec_entries.is_empty() || between >= sec_block + min_main;
        self.size = size;
        self.pitch = pitch;
        self.view_top = top;
        if self.sec_pinned {
            self.view_h = (between - sec_block).max(0.0);
            self.sec_top = (size.height - bottom - sec_h).max(top);
            self.overflow = (content_h - self.view_h).max(0.0);
        } else {
            self.view_h = between.max(0.0);
            self.overflow = (content_h + sec_block - self.view_h).max(0.0);
        }
        self.scroll_y = self.scroll_y.clamp(0.0, self.overflow);
        self.sync_flowing_group();
        if let Some(group) = self.reveal_selected.take() {
            let target = match group {
                RevealGroup::Main => self.selected,
                RevealGroup::Secondary => self.sec_selected.map(|j| self.entries.len() + j),
            };
            if let Some(i) = target {
                self.reveal(i);
            }
        }

        if let (Some(p), Some(s)) = (self.leading.as_mut(), lead) {
            p.set_origin(Point::new((size.width - s.width) / 2.0, RAIL_PAD_Y));
        }
        if let (Some(p), Some(s)) = (self.trailing.as_mut(), trail) {
            p.set_origin(Point::new(
                (size.width - s.width) / 2.0,
                size.height - RAIL_PAD_Y - s.height,
            ));
        }

        let tile_bc = BoxConstraints::loose(Size::new(self.item_size, self.item_size));
        let selection = self.selection();
        let groups = [
            (Group::Main, &mut self.entries),
            (Group::Secondary, &mut self.sec_entries),
        ];
        let tiles = groups
            .into_iter()
            .flat_map(|(group, entries)| entries.iter_mut().enumerate().map(move |e| (group, e)));
        for (group, (j, entry)) in tiles {
            let ink = tile_ink(colors, selection.is_selected(group, j), entry.enabled);
            match &mut entry.face {
                FaceSlot::Glyph { run, size } => *size = run.layout(ctx, &glyph_style(ink)),
                FaceSlot::View(pod) => {
                    if let Some(pod) = Option::as_mut(pod) {
                        pod.layout_child(ctx, &tile_bc);
                    }
                }
                FaceSlot::Blank | FaceSlot::Icon(_) => {}
            }
            entry.badge_size = match entry.badge.as_deref() {
                Some(b) if !b.is_empty() => entry.badge_run.layout(ctx, &badge_style),
                _ => Size::ZERO,
            };
        }
        self.place_tile_views();
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let colors = resolve_colors(theme);
        // The widget the pointer left gets no event: self-correct.
        if !ctx.is_hovered() {
            self.hovered = None;
        }
        let ring = ctx.is_focused_for_ring() && !self.slot_holds_focus();
        let o = ctx.origin();
        let size = ctx.size();
        let geom = self.geom();
        let radius = self.item_radius.min(self.item_size / 2.0);

        scene.fill_rect(o, size, colors.bg);
        scene.fill_rect(
            o + Vec2::new(size.width - BORDER_W, 0.0),
            Size::new(BORDER_W, size.height),
            colors.border,
        );
        if let Some(p) = self.leading.as_mut() {
            p.paint_child(ctx, scene);
        }

        let look = TileLook {
            o,
            geom,
            colors,
            radius,
            item_size: self.item_size,
            selection: self.selection(),
            cursor: if ring { self.current_cursor() } else { None },
            pressed: self.pressed,
            hovered: self.hovered,
        };
        // The divider spans the rail but stops at the trailing hairline.
        let divider = Size::new(size.width - BORDER_W, BORDER_W);
        let divider_o = o + Vec2::new(0.0, self.sec_top - SECTION_GAP);
        let has_sec = !self.sec_entries.is_empty();

        // The main pass, inside the scroll clip; a flowing secondary group
        // scrolls with it, after its divider.
        let viewport = geom.viewport();
        scene.push_clip(o + viewport.origin().to_vec2(), viewport.size());
        paint_group(&mut self.entries, Group::Main, 0, &look, ctx, scene);
        if has_sec && !geom.sec_pinned {
            scene.fill_rect(divider_o, divider, colors.border);
            let base = self.entries.len();
            paint_group(
                &mut self.sec_entries,
                Group::Secondary,
                base,
                &look,
                ctx,
                scene,
            );
        }
        scene.pop_clip();

        // The pinned secondary pass, below the viewport and outside the clip.
        if has_sec && geom.sec_pinned {
            scene.fill_rect(divider_o, divider, colors.border);
            let base = self.entries.len();
            paint_group(
                &mut self.sec_entries,
                Group::Secondary,
                base,
                &look,
                ctx,
                scene,
            );
        }

        if let Some(p) = self.trailing.as_mut() {
            p.paint_child(ctx, scene);
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // Broadcasts (a routed semantics action among them) reach every pod.
        if event.is_broadcast() {
            for pod in self.pods_mut() {
                frust::authoring::route_event_single(pod, ctx, event);
            }
            if let InputEvent::Semantics(routed) = event
                && routed.action == Action::Click
                && let Some(slot) = ctx.semantics_slot()
                && let Some((group, j)) = self.slot_map().tab(slot as usize)
                && self.item_enabled(group, j)
            {
                self.activate(ctx, group, j);
                return EventResult::Handled;
            }
            return EventResult::Ignored;
        }
        // Keys: a focused slot child first, then the rail's own cursor.
        if event.is_focus_routed() {
            let child_focused = self.slot_holds_focus();
            for pod in self.pods_mut() {
                if frust::authoring::route_event_single(pod, ctx, event) == EventResult::Handled {
                    return EventResult::Handled;
                }
            }
            return match event {
                InputEvent::Key(key) if ctx.has_focus() && !child_focused => self.key(ctx, key),
                _ => EventResult::Ignored,
            };
        }
        // Pointer and scroll: the fixed slots see them first, unless the rail
        // holds the gesture. Tile views take no pointer input.
        if !self.down_active {
            for pod in [self.trailing.as_mut(), self.leading.as_mut()]
                .into_iter()
                .flatten()
            {
                if frust::authoring::route_event_single(pod, ctx, event) == EventResult::Handled {
                    if self.hovered.take().is_some() {
                        ctx.request_redraw();
                    }
                    return EventResult::Handled;
                }
            }
        }
        match event {
            InputEvent::Scroll { position, delta } => {
                if self.overflow <= 0.0 || !self.geom().viewport().contains(*position) {
                    return EventResult::Ignored;
                }
                let dy = match delta {
                    ScrollDelta::Lines(_, y) => y * WHEEL_LINE_PX,
                    ScrollDelta::Pixels(_, y) => *y,
                };
                if dy == 0.0 {
                    return EventResult::Ignored;
                }
                self.set_scroll_y(self.scroll_y + dy);
                ctx.request_redraw();
                EventResult::Handled
            }
            InputEvent::Pointer(p) => self.pointer(ctx, p),
            _ => EventResult::Ignored,
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let focus_on_rail = ctx.has_focus() && !self.slot_holds_focus();
        let cursor = self.current_cursor();
        let geom = self.geom();
        if let Some(p) = &self.leading {
            p.semantics_child(ctx);
        }
        let selection = self.selection();
        let mut focused = None;
        let mut list = None;
        // Publish in slot order; the `Click` handler resolves through the
        // same map.
        for (group, _) in self.slot_map().groups() {
            let entries = self.group_entries(group);
            let base = self.flat(group, 0);
            let label = match group {
                Group::Main => None,
                Group::Secondary => Some(self.sec_label.as_str()),
            };
            let id = ctx.push_container(
                Role::TabList,
                |node| {
                    if let Some(label) = label {
                        node.set_label(label);
                    }
                },
                |ctx| {
                    for (j, entry) in entries.iter().enumerate() {
                        let i = base + j;
                        let id = ctx.push_node(Role::Tab, |node| {
                            node.set_label(entry.semantics_label());
                            node.set_selected(selection.is_selected(group, j));
                            if entry.enabled {
                                node.add_action(Action::Click);
                            } else {
                                node.set_disabled();
                            }
                            // The row is the item's hit target: publish it as
                            // the tab's bounds.
                            if let Some(mut b) = node.bounds() {
                                let (x, y) = (b.x0, b.y0);
                                let row = geom.row(i);
                                b.x0 = x + row.x0;
                                b.y0 = y + row.y0;
                                b.x1 = x + row.x1;
                                b.y1 = y + row.y1;
                                node.set_bounds(b);
                            }
                        });
                        if cursor == Some(i) {
                            focused = Some(id);
                        }
                    }
                },
            );
            list.get_or_insert(id);
        }
        if let Some(p) = &self.trailing {
            p.semantics_child(ctx);
        }
        if focus_on_rail && let Some(list) = list {
            ctx.set_focused(focused.unwrap_or(list));
        }
    }

    /// One Tab stop while any item is enabled; a primary mouse press on an
    /// item also takes focus.
    fn is_focusable(&self) -> bool {
        self.entries
            .iter()
            .chain(&self.sec_entries)
            .any(|e| e.enabled)
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        for pod in self.pods() {
            visitor(pod);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::SizedBox;
    use frust::authoring::PointerButton;
    use frust_core::{DiscardScene, FrameTime, RenderRoot};
    use std::any::Any;

    #[derive(Default)]
    struct Recorder {
        rrects: Vec<(Point, Size, f64, Color)>,
        glyph_colors: Vec<Color>,
        path_fills: Vec<(Point, Color)>,
        clips: Vec<(Point, Size)>,
        rects: Vec<(Point, Size, Color)>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, o: Point, s: Size, c: Color) {
            self.rects.push((o, s, c));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, o: Point, s: Size, radius: f64, color: Color) {
            self.rrects.push((o, s, radius, color));
        }
        fn fill_path(&mut self, o: Point, _p: &kurbo::BezPath, brush: &Brush) {
            if let Brush::Solid(c) = brush {
                self.path_fills.push((o, *c));
            }
        }
        fn push_clip(&mut self, o: Point, s: Size) {
            self.clips.push((o, s));
        }
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            if let Brush::Solid(c) = run.brush {
                self.glyph_colors.push(c);
            }
        }
    }

    type Log = Vec<usize>;

    fn items() -> Vec<RailItem<Log>> {
        vec![
            rail_item("panes").glyph("▣"),
            rail_item("tabs").glyph("◧"),
            rail_item("logs").glyph("#"),
        ]
    }

    fn rail(selected: Option<usize>) -> GlyphRailView<Log> {
        glyph_rail(items())
            .selected(selected)
            .on_select(|s: &mut Log, i| s.push(i))
    }

    fn build(view: &GlyphRailView<Log>) -> GlyphRailWidget {
        let mut counter = 0u64;
        View::<Log>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn rebuild(
        next: &GlyphRailView<Log>,
        prev: &GlyphRailView<Log>,
        w: &mut GlyphRailWidget,
    ) -> ChangeFlags {
        let mut counter = 0u64;
        View::<Log>::rebuild(next, prev, w, &mut BuildCtx::new(&mut counter))
    }

    fn layout_in(w: &mut GlyphRailWidget, max: Size, theme: Option<&Theme>) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        w.layout(&mut lctx, &BoxConstraints::loose(max))
    }

    fn layout(w: &mut GlyphRailWidget) -> Size {
        layout_in(w, Size::new(400.0, 600.0), None)
    }

    fn paint(w: &mut GlyphRailWidget, size: Size, theme: Option<&Theme>) -> Recorder {
        let mut rec = Recorder::default();
        let mut pctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        w.paint(&mut pctx, &mut rec);
        rec
    }

    fn ev(phase: PointerPhase, p: Point) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: p,
            button: PointerButton::Primary,
        })
    }

    fn dispatch(w: &mut GlyphRailWidget, events: &[InputEvent]) -> Log {
        let mut log = Log::new();
        let size = w.size;
        let sa: &mut dyn Any = &mut log;
        let mut ctx = EventCtx::new(sa, Point::ZERO, size);
        for e in events {
            w.event(&mut ctx, e);
        }
        log
    }

    fn tap(w: &mut GlyphRailWidget, at: Point) -> Log {
        dispatch(w, &[ev(PointerPhase::Down, at), ev(PointerPhase::Up, at)])
    }

    fn centre(r: Rect) -> Point {
        r.center()
    }

    #[test]
    fn layout_fills_the_height_and_orders_slots_and_tiles() {
        let view = rail(None)
            .leading(SizedBox::<Log>(Some(32.0), Some(32.0)))
            .trailing(SizedBox::<Log>(Some(36.0), Some(36.0)));
        let mut w = build(&view);
        let size = layout(&mut w);
        assert_eq!(size, Size::new(DEFAULT_WIDTH, 600.0));

        let lead = w.leading.as_ref().unwrap();
        assert_eq!(
            lead.origin(),
            Point::new((DEFAULT_WIDTH - 32.0) / 2.0, RAIL_PAD_Y)
        );
        let trail = w.trailing.as_ref().unwrap();
        assert_eq!(
            trail.origin(),
            Point::new((DEFAULT_WIDTH - 36.0) / 2.0, 600.0 - RAIL_PAD_Y - 36.0)
        );

        let geom = w.geom();
        let pitch = DEFAULT_ITEM_SIZE + DEFAULT_GAP;
        assert_eq!(w.pitch, pitch);
        assert_eq!(w.view_top, RAIL_PAD_Y + 32.0 + SECTION_GAP);
        for i in 0..3 {
            let tile = geom.tile(i);
            assert_eq!(tile.size(), Size::new(DEFAULT_ITEM_SIZE, DEFAULT_ITEM_SIZE));
            assert_eq!(
                tile.x0,
                (DEFAULT_WIDTH - DEFAULT_ITEM_SIZE) / 2.0,
                "centred"
            );
            assert_eq!(
                tile.y0,
                w.view_top + i as f64 * pitch + DEFAULT_GAP / 2.0,
                "in order, one pitch apart"
            );
            assert!(geom.row(i).height() >= MIN_TARGET, "a 44px hit target");
        }
        assert!(
            geom.tile(0).y0 > lead.origin().y + 32.0,
            "items below the leading slot"
        );
        assert_eq!(w.overflow, 0.0);
    }

    #[test]
    fn an_unbounded_height_takes_the_natural_height() {
        let mut w = build(&rail(None));
        let size = layout_in(&mut w, Size::new(400.0, f64::INFINITY), None);
        let pitch = DEFAULT_ITEM_SIZE + DEFAULT_GAP;
        assert_eq!(size.height, RAIL_PAD_Y * 2.0 + 3.0 * pitch);
    }

    #[test]
    fn a_small_tile_still_gets_a_44px_row_and_width() {
        let view = rail(None).width(30.0).item_size(24.0).gap(2.0);
        let mut w = build(&view);
        let size = layout(&mut w);
        assert_eq!(size.width, MIN_TARGET);
        assert_eq!(w.pitch, MIN_TARGET);
    }

    #[test]
    fn the_selected_tile_draws_the_accent_fill_and_ink() {
        let mut w = build(&rail(Some(1)));
        let size = layout(&mut w);
        let rec = paint(&mut w, size, None);
        let tile = w.geom().tile(1);
        let fill = with_alpha(RAIL_ACCENT, SELECTED_FILL_ALPHA);
        let fills: Vec<_> = rec.rrects.iter().filter(|r| r.3 == fill).collect();
        assert_eq!(fills.len(), 1, "only the selected tile is filled");
        assert_eq!(fills[0].0, tile.origin());
        assert_eq!(fills[0].1, tile.size());
        assert_eq!(fills[0].2, DEFAULT_ITEM_RADIUS);
        assert_eq!(rec.glyph_colors, vec![RAIL_MUTED, RAIL_ACCENT, RAIL_MUTED]);
    }

    #[test]
    fn icon_items_fill_in_their_ink() {
        let mut p = kurbo::BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((10.0, 10.0));
        p.line_to((0.0, 10.0));
        p.close_path();
        let icon = IconData::from_path(p, 10.0);
        let view: GlyphRailView<Log> = glyph_rail(vec![
            rail_item("home").icon(icon.clone()),
            rail_item("you").icon(icon),
        ])
        .selected(Some(0));
        let mut w = build(&view);
        let size = layout(&mut w);
        let rec = paint(&mut w, size, None);
        let colors: Vec<Color> = rec.path_fills.iter().map(|f| f.1).collect();
        assert_eq!(colors, vec![RAIL_ACCENT, RAIL_MUTED]);
    }

    #[test]
    fn a_tap_reports_the_item_without_self_mutating() {
        let mut w = build(&rail(Some(0)));
        layout(&mut w);
        let at = centre(w.geom().tile(2));
        let log = tap(&mut w, at);
        assert_eq!(log, vec![2]);
        assert_eq!(w.selected, Some(0), "controlled");
        // The row edge, outside the tile but inside the row, still hits.
        let row = w.geom().row(1);
        assert_eq!(tap(&mut w, Point::new(1.0, row.y0 + 1.0)), vec![1]);
    }

    #[test]
    fn a_disabled_item_takes_no_tap_and_a_release_outside_fires_nothing() {
        let view: GlyphRailView<Log> = glyph_rail(vec![
            rail_item("a").glyph("a"),
            rail_item("b").glyph("b").enabled(false),
        ])
        .on_select(|s: &mut Log, i| s.push(i));
        let mut w = build(&view);
        layout(&mut w);
        let at = centre(w.geom().tile(1));
        assert!(tap(&mut w, at).is_empty());
        let start = centre(w.geom().tile(0));
        let away = Point::new(start.x, w.geom().row(0).y1 + 2.0);
        let log = dispatch(
            &mut w,
            &[
                ev(PointerPhase::Down, start),
                ev(PointerPhase::Move, away),
                ev(PointerPhase::Up, away),
            ],
        );
        assert!(log.is_empty());
        assert!(!w.down_active && w.pressed.is_none());
    }

    #[test]
    fn an_item_inserted_before_an_armed_press_drops_it() {
        let before = rail(None);
        let mut grown = items();
        grown.insert(0, rail_item("home").glyph("~"));
        let after = glyph_rail(grown).on_select(|s: &mut Log, i| s.push(i));
        let mut w = build(&before);
        layout(&mut w);
        let at = centre(w.geom().tile(1));
        assert!(dispatch(&mut w, &[ev(PointerPhase::Down, at)]).is_empty());
        assert_eq!(w.captured, Some(1), "the press armed item 1");

        rebuild(&after, &before, &mut w);
        layout(&mut w);
        assert!(w.captured.is_none() && w.pressed.is_none());
        let log = dispatch(&mut w, &[ev(PointerPhase::Up, at)]);
        assert!(log.is_empty(), "the release selects nothing, got {log:?}");
        assert!(!w.down_active, "the gesture still ends on the release");
    }

    #[test]
    fn a_secondary_press_arms_nothing() {
        let mut w = build(&rail(None));
        layout(&mut w);
        let at = centre(w.geom().tile(0));
        let secondary = InputEvent::Pointer(frust_core::PointerEvent {
            phase: PointerPhase::Down,
            position: at,
            button: PointerButton::Secondary,
        });
        let mut log = Log::new();
        let sa: &mut dyn Any = &mut log;
        let mut ctx = EventCtx::new(sa, Point::ZERO, w.size);
        assert_eq!(w.event(&mut ctx, &secondary), EventResult::Ignored);
        assert!(w.captured.is_none());
    }

    #[test]
    fn hover_tracks_enabled_items_and_draws_a_wash() {
        let mut w = build(&rail(None));
        let size = layout(&mut w);
        let at = centre(w.geom().tile(1));
        dispatch(&mut w, &[ev(PointerPhase::Move, at)]);
        assert_eq!(w.hovered, Some(1));
        dispatch(&mut w, &[ev(PointerPhase::Move, Point::new(1.0, 1.0))]);
        assert_eq!(w.hovered, None, "off the item area");
        // Paint without the hover link self-corrects the flag.
        dispatch(&mut w, &[ev(PointerPhase::Move, at)]);
        let rec = paint(&mut w, size, None);
        assert_eq!(w.hovered, None);
        let wash = with_alpha(RAIL_WASH, HOVER_WASH_ALPHA);
        assert!(rec.rrects.iter().all(|r| r.3 != wash));
    }

    #[test]
    fn the_press_wash_shows_while_armed() {
        let mut w = build(&rail(None));
        let size = layout(&mut w);
        let at = centre(w.geom().tile(0));
        dispatch(&mut w, &[ev(PointerPhase::Down, at)]);
        let rec = paint(&mut w, size, None);
        let wash = with_alpha(RAIL_WASH, PRESS_WASH_ALPHA);
        let washed: Vec<_> = rec.rrects.iter().filter(|r| r.3 == wash).collect();
        assert_eq!(washed.len(), 1);
        assert_eq!(washed[0].0, w.geom().tile(0).origin());
    }

    #[test]
    fn badges_sit_at_the_top_trailing_corner() {
        let view: GlyphRailView<Log> = glyph_rail(vec![
            rail_item("inbox").glyph("@").badge("12"),
            rail_item("alerts").glyph("!").badge(""),
            rail_item("logs").glyph("#"),
        ]);
        let mut w = build(&view);
        let size = layout(&mut w);
        assert!(w.entries[0].badge_size.width > 0.0, "the count is shaped");
        assert_eq!(w.entries[1].badge_size, Size::ZERO, "a dot shapes nothing");
        let rec = paint(&mut w, size, None);
        let pills: Vec<_> = rec.rrects.iter().filter(|r| r.3 == RAIL_ACCENT).collect();
        assert_eq!(pills.len(), 2, "one pill and one dot");

        let tile = w.geom().tile(0);
        let (o, s) = (pills[0].0, pills[0].1);
        assert_eq!(s.height, BADGE_H);
        assert!(
            (o.x + s.width - (tile.x1 + BADGE_OVERHANG)).abs() < 1e-9,
            "overhangs trailing"
        );
        assert!(
            (o.y - (tile.y0 - BADGE_OVERHANG)).abs() < 1e-9,
            "overhangs top"
        );
        assert!(o.x > tile.center().x, "in the trailing half");

        let tile = w.geom().tile(1);
        let (o, s) = (pills[1].0, pills[1].1);
        assert_eq!(s, Size::new(BADGE_DOT, BADGE_DOT));
        assert!((o.x + s.width - (tile.x1 + DOT_OVERHANG)).abs() < 1e-9);
        assert!((o.y - (tile.y0 - DOT_OVERHANG)).abs() < 1e-9);
        // The count's text paints after the pill, in on-accent ink.
        assert!(rec.glyph_colors.contains(&RAIL_ON_ACCENT));
    }

    fn many(n: usize) -> GlyphRailView<Log> {
        glyph_rail(
            (0..n)
                .map(|i| rail_item(format!("item {i}")).glyph("*"))
                .collect(),
        )
        .on_select(|s: &mut Log, i| s.push(i))
        .leading(SizedBox::<Log>(Some(32.0), Some(32.0)))
        .trailing(SizedBox::<Log>(Some(32.0), Some(32.0)))
    }

    #[test]
    fn overflowing_items_scroll_under_fixed_slots() {
        let mut w = build(&many(10));
        let size = layout_in(&mut w, Size::new(400.0, 300.0), None);
        assert!(w.overflow > 0.0);
        let lead = w.leading.as_ref().unwrap().origin();
        let trail = w.trailing.as_ref().unwrap().origin();

        let wheel = InputEvent::Scroll {
            position: centre(w.geom().viewport()),
            delta: ScrollDelta::Pixels(0.0, 10_000.0),
        };
        dispatch(&mut w, &[wheel]);
        assert_eq!(w.scroll_y, w.overflow, "clamped to the end");
        assert!(
            w.geom().row(9).y1 <= w.view_top + w.view_h + 1e-9,
            "last row shown"
        );
        layout_in(&mut w, Size::new(400.0, 300.0), None);
        assert_eq!(w.scroll_y, w.overflow, "a relayout keeps the offset");
        assert_eq!(w.leading.as_ref().unwrap().origin(), lead, "leading fixed");
        assert_eq!(
            w.trailing.as_ref().unwrap().origin(),
            trail,
            "trailing fixed"
        );

        // The item area is clipped, and a tap lands on the scrolled row.
        let rec = paint(&mut w, size, None);
        let viewport = w.geom().viewport();
        assert_eq!(rec.clips, vec![(viewport.origin(), viewport.size())]);
        let at = centre(w.geom().tile(9));
        assert_eq!(tap(&mut w, at), vec![9]);

        // Scrolling over a slot does nothing.
        let over_slot = InputEvent::Scroll {
            position: Point::new(10.0, 10.0),
            delta: ScrollDelta::Pixels(0.0, -10_000.0),
        };
        dispatch(&mut w, &[over_slot]);
        assert_eq!(w.scroll_y, w.overflow);
    }

    #[test]
    fn a_drag_past_the_slop_pans_and_selects_nothing() {
        let mut w = build(&many(10));
        layout_in(&mut w, Size::new(400.0, 300.0), None);
        let start = centre(w.geom().tile(1));
        let log = dispatch(
            &mut w,
            &[
                ev(PointerPhase::Down, start),
                ev(PointerPhase::Move, Point::new(start.x, start.y - 20.0)),
                ev(PointerPhase::Move, Point::new(start.x, start.y - 60.0)),
                ev(PointerPhase::Up, Point::new(start.x, start.y - 60.0)),
            ],
        );
        assert!(log.is_empty());
        assert_eq!(w.scroll_y, 40.0, "panned by the post-slop travel");
    }

    #[test]
    fn a_confirmed_selection_scrolls_into_view() {
        let prev = many(10);
        let mut w = build(&prev);
        layout_in(&mut w, Size::new(400.0, 300.0), None);
        assert_eq!(w.scroll_y, 0.0);
        let next = many(10).selected(Some(9));
        rebuild(&next, &prev, &mut w);
        layout_in(&mut w, Size::new(400.0, 300.0), None);
        assert_eq!(w.scroll_y, w.overflow);
    }

    #[test]
    fn a_tile_view_is_laid_out_in_its_tile_and_follows_the_scroll() {
        let view: GlyphRailView<Log> = glyph_rail(vec![
            rail_item("a").glyph("a"),
            rail_item("me").view(SizedBox::<Log>(Some(30.0), Some(30.0))),
        ]);
        let mut w = build(&view);
        layout(&mut w);
        let tile = w.geom().tile(1);
        let pod = w.entries[1].face.pod().unwrap();
        assert_eq!(pod.size(), Size::new(30.0, 30.0));
        assert_eq!(pod.origin(), Point::new(tile.x0 + 5.0, tile.y0 + 5.0));
    }

    fn key(named: NamedKey) -> InputEvent {
        InputEvent::Key(KeyEvent {
            key: Key::Named(named),
            modifiers: Modifiers::default(),
            repeat: false,
        })
    }

    fn keyboard_root(
        logic: fn(&mut Log) -> GlyphRailView<Log>,
    ) -> (RenderRoot<Log, GlyphRailView<Log>>, Log) {
        let mut root: RenderRoot<Log, GlyphRailView<Log>> = RenderRoot::new();
        let mut state = Log::new();
        let mut logic = logic;
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(56.0, 400.0), &mut tcx as &mut dyn Any);
        root.paint(&mut DiscardScene, FrameTime::ZERO);
        (root, state)
    }

    #[test]
    fn enter_activates_the_cursor_and_arrows_skip_disabled_items() {
        fn logic(_: &mut Log) -> GlyphRailView<Log> {
            glyph_rail(vec![
                rail_item("a").glyph("a"),
                rail_item("b").glyph("b").enabled(false),
                rail_item("c").glyph("c"),
                rail_item("d").glyph("d").enabled(false),
            ])
            .selected(Some(0))
            .on_select(|s: &mut Log, i| s.push(i))
        }
        let (mut root, mut state) = keyboard_root(logic);
        root.event(&mut state, &key(NamedKey::Tab));
        assert!(root.is_focus_active(), "the rail is a Tab stop");
        root.event(&mut state, &key(NamedKey::Enter));
        assert_eq!(state, vec![0], "the cursor starts on the selection");

        root.event(&mut state, &key(NamedKey::ArrowDown));
        root.event(&mut state, &key(NamedKey::Enter));
        assert_eq!(state, vec![0, 2], "Down skipped the disabled item");

        // At the last enabled item, Down stays put (and is still answered).
        root.event(&mut state, &key(NamedKey::ArrowDown));
        root.event(
            &mut state,
            &InputEvent::Key(KeyEvent {
                key: Key::Character(" ".into()),
                modifiers: Modifiers::default(),
                repeat: false,
            }),
        );
        assert_eq!(state, vec![0, 2, 2], "Space activates too");

        root.event(&mut state, &key(NamedKey::ArrowUp));
        root.event(&mut state, &key(NamedKey::Enter));
        assert_eq!(state, vec![0, 2, 2, 0], "Up skipped back");
    }

    #[test]
    fn keys_do_nothing_without_focus() {
        let mut w = build(&rail(Some(0)));
        layout(&mut w);
        let log = dispatch(&mut w, &[key(NamedKey::ArrowDown), key(NamedKey::Enter)]);
        assert!(log.is_empty());
        assert_eq!(w.cursor, None);
    }

    #[test]
    fn a_rail_with_no_enabled_item_is_not_focusable() {
        let view: GlyphRailView<Log> = glyph_rail(vec![rail_item("a").glyph("a").enabled(false)]);
        assert!(!build(&view).is_focusable());
        assert!(build(&rail(None)).is_focusable());
    }

    #[test]
    fn semantics_is_a_tablist_of_tabs_with_selection_and_badges() {
        fn logic(_: &mut Log) -> GlyphRailView<Log> {
            glyph_rail(vec![
                rail_item("panes").glyph("▣"),
                rail_item("inbox").glyph("@").badge("3"),
                rail_item("off").glyph("x").enabled(false),
            ])
            .selected(Some(1))
        }
        let mut root: RenderRoot<Log, GlyphRailView<Log>> = RenderRoot::new();
        let mut state = Log::new();
        let mut logic = logic;
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(56.0, 400.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, list) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::TabList)
            .expect("a TabList");
        assert_eq!(list.children().len(), 3);
        let tab = |label: &str| {
            update
                .nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Tab && n.label() == Some(label))
                .map(|(_, n)| n.clone())
                .unwrap_or_else(|| panic!("a tab labelled {label:?}"))
        };
        let inbox = tab("inbox, 3");
        assert_eq!(inbox.is_selected(), Some(true));
        assert!(inbox.supports_action(Action::Click));
        let panes = tab("panes");
        assert_eq!(panes.is_selected(), Some(false));
        let b = panes.bounds().expect("bounds");
        assert_eq!(
            b.y1 - b.y0,
            DEFAULT_ITEM_SIZE + DEFAULT_GAP,
            "the row's bounds"
        );
        assert!(tab("off").is_disabled());
    }

    #[test]
    fn a_routed_click_on_a_tab_activates_it() {
        let mut w = build(&rail(None));
        layout(&mut w);
        let click = InputEvent::Semantics(frust_core::SemanticsAction {
            target: frust_core::accesskit::NodeId(0),
            action: Action::Click,
            data: None,
        });
        let mut log = Log::new();
        let sa: &mut dyn Any = &mut log;
        let mut ctx = EventCtx::new(sa, Point::ZERO, w.size).with_semantics_slot(3);
        assert_eq!(w.event(&mut ctx, &click), EventResult::Handled);
        assert_eq!(log, vec![2], "slot 0 is the list, slot 3 the third tab");
    }

    #[test]
    fn a_non_baseline_theme_changes_the_colours() {
        let sentinel = Color::from_rgb8(0x12, 0x34, 0x56);
        let mut theme = crate::baseline();
        theme.light.primary = sentinel;
        theme.dark.primary = sentinel;
        let mut w = build(&rail(Some(0)));
        let size = layout_in(&mut w, Size::new(400.0, 600.0), Some(&theme));
        let rec = paint(&mut w, size, Some(&theme));
        let fill = with_alpha(sentinel, SELECTED_FILL_ALPHA);
        assert!(rec.rrects.iter().any(|r| r.3 == fill));
        assert_eq!(rec.glyph_colors[0], sentinel);
        let baseline = with_alpha(RAIL_ACCENT, SELECTED_FILL_ALPHA);
        assert!(rec.rrects.iter().all(|r| r.3 != baseline));
        assert_eq!(rec.glyph_colors[1], theme.scheme().on_surface_variant);
    }

    #[test]
    fn rebuild_with_changed_items_reconciles_in_place() {
        let a = rail(Some(0));
        let mut w = build(&a);
        layout(&mut w);

        // A label change is semantics only.
        let b: GlyphRailView<Log> = glyph_rail(vec![
            rail_item("PANES").glyph("▣"),
            rail_item("tabs").glyph("◧"),
            rail_item("logs").glyph("#"),
        ])
        .selected(Some(0));
        let flags = rebuild(&b, &a, &mut w);
        assert_eq!(flags, ChangeFlags::PAINT);
        assert_eq!(w.entries[0].label, "PANES");

        // A new item with a tile view, and a badge on an old one.
        let c: GlyphRailView<Log> = glyph_rail(vec![
            rail_item("PANES").glyph("▣"),
            rail_item("tabs").glyph("◧").badge("2"),
            rail_item("logs").glyph("#"),
            rail_item("me").view(SizedBox::<Log>(Some(20.0), Some(20.0))),
        ])
        .selected(Some(0));
        let flags = rebuild(&c, &b, &mut w);
        assert!(flags.contains(ChangeFlags::LAYOUT));
        assert_eq!(w.entries.len(), 4);
        assert_eq!(w.entries[1].badge.as_deref(), Some("2"));
        assert!(w.entries[3].face.pod().is_some());
        layout(&mut w);
        assert_eq!(
            w.entries[3].face.pod().unwrap().size(),
            Size::new(20.0, 20.0)
        );

        // The view diffs in place; then the list shrinks back.
        let d: GlyphRailView<Log> = glyph_rail(vec![
            rail_item("PANES").glyph("▣"),
            rail_item("tabs").glyph("◧").badge("2"),
            rail_item("logs").glyph("#"),
            rail_item("me").view(SizedBox::<Log>(Some(24.0), Some(24.0))),
        ])
        .selected(Some(0));
        rebuild(&d, &c, &mut w);
        layout(&mut w);
        assert_eq!(
            w.entries[3].face.pod().unwrap().size(),
            Size::new(24.0, 24.0)
        );
        let flags = rebuild(&b, &d, &mut w);
        assert!(flags.contains(ChangeFlags::LAYOUT));
        assert_eq!(w.entries.len(), 3);
        assert!(w.entries.iter().all(|e| e.face.pod().is_none()));
        assert_eq!(w.entries[1].badge, None);
    }

    /// A tap at the centre of tile `i`.
    fn tap_tile(w: &mut GlyphRailWidget, i: usize) -> Log {
        let at = centre(w.geom().tile(i));
        tap(w, at)
    }

    /// Secondary callbacks log `100 + index` so the groups are told apart.
    fn two_groups() -> GlyphRailView<Log> {
        glyph_rail(items())
            .selected(Some(1))
            .on_select(|s: &mut Log, i| s.push(i))
            .secondary(vec![
                rail_item("dark").glyph("d"),
                rail_item("light").glyph("l").badge("2"),
            ])
            .secondary_selected(Some(0))
            .on_secondary_select(|s: &mut Log, i| s.push(100 + i))
    }

    #[test]
    fn two_groups_paint_two_accent_tiles() {
        let mut w = build(&two_groups());
        let size = layout(&mut w);
        let rec = paint(&mut w, size, None);
        let fill = with_alpha(RAIL_ACCENT, SELECTED_FILL_ALPHA);
        let fills: Vec<_> = rec.rrects.iter().filter(|r| r.3 == fill).collect();
        assert_eq!(fills.len(), 2, "one accent tile per group");
        assert_eq!(fills[0].0, w.geom().tile(1).origin());
        assert_eq!(fills[1].0, w.geom().tile(3).origin(), "secondary index 0");
        assert_eq!(
            rec.glyph_colors,
            // Five tile faces, then the secondary badge's count text.
            vec![
                RAIL_MUTED,
                RAIL_ACCENT,
                RAIL_MUTED,
                RAIL_ACCENT,
                RAIL_MUTED,
                RAIL_ON_ACCENT
            ]
        );
        // The badge on a secondary tile paints too.
        let pills = rec.rrects.iter().filter(|r| r.3 == RAIL_ACCENT).count();
        assert_eq!(pills, 1);
        // The divider is a hairline above the secondary group.
        let divider = rec
            .rects
            .iter()
            .find(|r| r.2 == RAIL_BORDER && r.1.height == BORDER_W && r.1.width > BORDER_W)
            .expect("a divider");
        assert_eq!(divider.0.y, w.sec_top - SECTION_GAP);
        // The secondary group sits at the bottom, one pitch per tile.
        let pitch = DEFAULT_ITEM_SIZE + DEFAULT_GAP;
        assert_eq!(w.sec_top, 600.0 - RAIL_PAD_Y - 2.0 * pitch);
        assert_eq!(w.geom().tile(3).size(), Size::new(40.0, 40.0));
    }

    #[test]
    fn a_secondary_disabled_tile_dims_its_ink() {
        let view: GlyphRailView<Log> =
            rail(None).secondary(vec![rail_item("x").glyph("x").enabled(false)]);
        let mut w = build(&view);
        let size = layout(&mut w);
        let rec = paint(&mut w, size, None);
        assert_eq!(
            *rec.glyph_colors.last().unwrap(),
            with_alpha(RAIL_MUTED, DISABLED_ALPHA)
        );
        assert!(tap_tile(&mut w, 3).is_empty());
    }

    #[test]
    fn a_secondary_press_reports_the_secondary_index_only() {
        let mut w = build(&two_groups());
        layout(&mut w);
        let log = tap_tile(&mut w, 4);
        assert_eq!(log, vec![101], "secondary callback, not on_select");
        assert_eq!(w.selected, Some(1));
        assert_eq!(w.sec_selected, Some(0), "controlled");
        // The main group is unchanged.
        assert_eq!(tap_tile(&mut w, 2), vec![2]);
    }

    #[test]
    fn arrows_cross_between_the_groups_skipping_disabled_tiles() {
        fn logic(_: &mut Log) -> GlyphRailView<Log> {
            glyph_rail(vec![
                rail_item("a").glyph("a"),
                rail_item("b").glyph("b").enabled(false),
                rail_item("c").glyph("c"),
            ])
            .selected(Some(2))
            .on_select(|s: &mut Log, i| s.push(i))
            .secondary(vec![
                rail_item("d").glyph("d").enabled(false),
                rail_item("e").glyph("e"),
                rail_item("f").glyph("f"),
            ])
            .on_secondary_select(|s: &mut Log, i| s.push(100 + i))
        }
        let (mut root, mut state) = keyboard_root(logic);
        root.event(&mut state, &key(NamedKey::Tab));
        root.event(&mut state, &key(NamedKey::ArrowDown));
        root.event(&mut state, &key(NamedKey::Enter));
        assert_eq!(
            state,
            vec![101],
            "last main tile -> first enabled secondary"
        );
        root.event(&mut state, &key(NamedKey::ArrowDown));
        root.event(&mut state, &key(NamedKey::Enter));
        assert_eq!(state, vec![101, 102]);
        root.event(&mut state, &key(NamedKey::ArrowUp));
        root.event(&mut state, &key(NamedKey::ArrowUp));
        root.event(&mut state, &key(NamedKey::Enter));
        assert_eq!(state, vec![101, 102, 2], "back across the divider");
        root.event(&mut state, &key(NamedKey::End));
        root.event(&mut state, &key(NamedKey::Enter));
        assert_eq!(state.last(), Some(&102), "End: last secondary tile");
        root.event(&mut state, &key(NamedKey::Home));
        root.event(&mut state, &key(NamedKey::Enter));
        assert_eq!(state.last(), Some(&0), "Home: first main tile");
    }

    fn many_two(n: usize) -> GlyphRailView<Log> {
        many(n)
            .secondary(vec![rail_item("s0").glyph("a"), rail_item("s1").glyph("b")])
            .on_secondary_select(|s: &mut Log, i| s.push(100 + i))
    }

    #[test]
    fn the_secondary_group_stays_pinned_while_the_main_group_scrolls() {
        let mut w = build(&many_two(10));
        let size = layout_in(&mut w, Size::new(400.0, 300.0), None);
        let pitch = DEFAULT_ITEM_SIZE + DEFAULT_GAP;
        assert!(w.overflow > 0.0);
        let before = (w.geom().tile(10), w.geom().tile(11), w.sec_top);
        let end = w.view_top + w.view_h;
        assert!(
            end <= w.sec_top - SECTION_GAP + 1e-9,
            "viewport ends above divider"
        );
        assert_eq!(
            w.sec_top + 2.0 * pitch,
            300.0 - RAIL_PAD_Y - 32.0 - SECTION_GAP
        );
        let wheel = InputEvent::Scroll {
            position: centre(w.geom().viewport()),
            delta: ScrollDelta::Pixels(0.0, 10_000.0),
        };
        dispatch(&mut w, &[wheel]);
        assert_eq!(w.scroll_y, w.overflow);
        assert_eq!((w.geom().tile(10), w.geom().tile(11), w.sec_top), before);
        // Only the main group is clipped, and a secondary tap still lands.
        let rec = paint(&mut w, size, None);
        let viewport = w.geom().viewport();
        assert_eq!(rec.clips, vec![(viewport.origin(), viewport.size())]);
        assert_eq!(tap_tile(&mut w, 11), vec![101]);
        // Scrolling over the secondary group does nothing.
        let over = InputEvent::Scroll {
            position: centre(w.geom().tile(10)),
            delta: ScrollDelta::Pixels(0.0, -10_000.0),
        };
        dispatch(&mut w, &[over]);
        assert_eq!(w.scroll_y, w.overflow);
    }

    #[test]
    fn a_rail_too_short_keeps_the_secondary_height_and_scrolls_the_main_rest() {
        let mut w = build(&many_two(10));
        layout_in(&mut w, Size::new(400.0, 200.0), None);
        let pitch = DEFAULT_ITEM_SIZE + DEFAULT_GAP;
        assert!(w.view_h >= 0.0);
        assert_eq!(w.sec_entries.len() as f64 * pitch, 2.0 * pitch);
        assert_eq!(
            w.geom().tile(11).y1 + DEFAULT_GAP / 2.0,
            w.sec_top + 2.0 * pitch
        );
        assert!(w.overflow > 0.0);
    }

    #[test]
    fn slots_still_lay_out_and_receive_events_with_two_groups() {
        let mut w = build(&many_two(2));
        layout(&mut w);
        let trail = w.trailing.as_ref().unwrap();
        assert_eq!(trail.origin().y, 600.0 - RAIL_PAD_Y - 32.0);
        assert!(w.sec_top + 2.0 * (DEFAULT_ITEM_SIZE + DEFAULT_GAP) <= trail.origin().y);
        assert_eq!(w.leading.as_ref().unwrap().origin().y, RAIL_PAD_Y);
        assert_eq!(w.view_top, RAIL_PAD_Y + 32.0 + SECTION_GAP);
        // A press on a tile reaches the rail after the slots decline it.
        assert_eq!(tap_tile(&mut w, 0), vec![0]);
        assert_eq!(tap_tile(&mut w, 3), vec![101]);
    }

    fn lists(update: &frust_core::SemanticsUpdate) -> Vec<frust_core::accesskit::Node> {
        update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::TabList)
            .map(|(_, n)| n.clone())
            .collect()
    }

    #[test]
    fn semantics_has_two_tab_lists_with_one_selected_tab_each() {
        fn logic(_: &mut Log) -> GlyphRailView<Log> {
            two_groups().secondary_label("Modes")
        }
        let mut root: RenderRoot<Log, GlyphRailView<Log>> = RenderRoot::new();
        let mut state = Log::new();
        let mut logic = logic;
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(56.0, 400.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let lists = lists(&update);
        assert_eq!(lists.len(), 2);
        assert_eq!(lists[0].children().len(), 3);
        assert_eq!(lists[1].children().len(), 2);
        assert_eq!(lists[0].label(), None);
        assert_eq!(lists[1].label(), Some("Modes"));
        let selected = |list: &frust_core::accesskit::Node| {
            list.children()
                .iter()
                .filter_map(|id| update.nodes.iter().find(|(i, _)| i == id))
                .filter(|(_, n)| n.is_selected() == Some(true))
                .map(|(_, n)| n.label().unwrap_or("").to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(selected(&lists[0]), vec!["tabs".to_string()]);
        assert_eq!(selected(&lists[1]), vec!["dark".to_string()]);
    }

    #[test]
    fn the_default_secondary_label_is_secondary() {
        let w = build(&two_groups());
        assert_eq!(w.sec_label, "Secondary");
    }

    #[test]
    fn a_routed_click_on_a_secondary_tab_reports_the_secondary_index() {
        let mut w = build(&two_groups());
        layout(&mut w);
        let click = InputEvent::Semantics(frust_core::SemanticsAction {
            target: frust_core::accesskit::NodeId(0),
            action: Action::Click,
            data: None,
        });
        let mut log = Log::new();
        // Slots: 0 list, 1..=3 main tabs, 4 secondary list, 5.. secondary tabs.
        for slot in [6, 3, 4] {
            let sa: &mut dyn Any = &mut log;
            let mut ctx = EventCtx::new(sa, Point::ZERO, w.size).with_semantics_slot(slot);
            w.event(&mut ctx, &click);
        }
        assert_eq!(log, vec![101, 2], "the list nodes activate nothing");
    }

    #[test]
    fn a_rail_without_secondary_items_is_unchanged() {
        let mut w = build(&rail(Some(0)));
        layout(&mut w);
        assert_eq!(w.view_top, RAIL_PAD_Y);
        assert_eq!(w.view_h, 600.0 - 2.0 * RAIL_PAD_Y);
        assert!(w.sec_entries.is_empty());
        let size = w.size;
        let rec = paint(&mut w, size, None);
        assert!(
            rec.rects
                .iter()
                .all(|r| r.1.height != BORDER_W || r.1.width == BORDER_W),
            "no divider"
        );
        let mut root: RenderRoot<Log, GlyphRailView<Log>> = RenderRoot::new();
        let mut state = Log::new();
        let mut logic = |_: &mut Log| rail(Some(0));
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(56.0, 400.0), &mut tcx as &mut dyn Any);
        assert_eq!(lists(&root.semantics()).len(), 1);
    }

    #[test]
    fn rebuilding_the_secondary_group_reconciles_and_drops_armed_presses() {
        let a = two_groups();
        let mut w = build(&a);
        layout(&mut w);
        let at = centre(w.geom().tile(4));
        dispatch(&mut w, &[ev(PointerPhase::Down, at)]);
        assert_eq!(w.captured, Some(4));
        let b = two_groups().secondary_selected(Some(1));
        let flags = rebuild(&b, &a, &mut w);
        assert!(flags.contains(ChangeFlags::PAINT));
        assert_eq!(w.sec_selected, Some(1));
        let c = glyph_rail(items())
            .on_select(|s: &mut Log, i| s.push(i))
            .secondary(vec![rail_item("only").glyph("o")]);
        rebuild(&c, &b, &mut w);
        assert_eq!(w.sec_entries.len(), 1);
        assert!(w.captured.is_none());
    }

    #[test]
    fn an_unchanged_rebuild_reports_nothing() {
        let a = rail(Some(1));
        let mut w = build(&a);
        layout(&mut w);
        assert_eq!(rebuild(&rail(Some(1)), &a, &mut w), ChangeFlags::NONE);
    }

    /// `main` main tiles and `sec` secondary ones; secondary callbacks log
    /// `100 + index`.
    fn grouped(main: usize, sec: usize) -> GlyphRailView<Log> {
        glyph_rail(
            (0..main)
                .map(|i| rail_item(format!("m{i}")).glyph("*"))
                .collect(),
        )
        .on_select(|s: &mut Log, i| s.push(i))
        .secondary(
            (0..sec)
                .map(|i| rail_item(format!("s{i}")).glyph("+"))
                .collect(),
        )
        .on_secondary_select(|s: &mut Log, i| s.push(100 + i))
    }

    #[test]
    fn a_main_group_length_change_never_moves_the_cursor_across_groups() {
        fn logic(_: &mut Log) -> GlyphRailView<Log> {
            grouped(3, 2)
        }
        let (mut root, mut state) = keyboard_root(logic);
        root.event(&mut state, &key(NamedKey::Tab));
        root.event(&mut state, &key(NamedKey::End));
        root.event(&mut state, &key(NamedKey::ArrowUp));
        // The cursor is on secondary tile 0 (item 3 of the one sequence).
        root.rebuild(&mut |_: &mut Log| grouped(4, 2), &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(56.0, 400.0), &mut tcx as &mut dyn Any);
        root.paint(&mut DiscardScene, FrameTime::ZERO);
        root.event(&mut state, &key(NamedKey::Enter));
        assert_eq!(state, vec![100], "on_secondary_select(0), never on_select");
    }

    #[test]
    fn a_rebuild_keeps_the_cursor_in_its_group_or_drops_it() {
        let a = grouped(3, 2);
        let mut w = build(&a);
        layout(&mut w);
        w.cursor = Some((Group::Secondary, 0));
        let b = grouped(4, 2);
        rebuild(&b, &a, &mut w);
        assert_eq!(
            w.cursor,
            Some((Group::Secondary, 0)),
            "same group and index"
        );
        assert_eq!(
            w.current_cursor(),
            Some(4),
            "now item 4 of the one sequence"
        );

        w.cursor = Some((Group::Secondary, 1));
        let c = grouped(4, 1);
        rebuild(&c, &b, &mut w);
        assert_eq!(w.cursor, None, "its tile is gone: dropped");

        w.cursor = Some((Group::Main, 3));
        let d = glyph_rail(
            (0..4)
                .map(|i| rail_item(format!("m{i}")).glyph("*").enabled(i != 3))
                .collect(),
        )
        .on_select(|s: &mut Log, i| s.push(i))
        .secondary(vec![rail_item("s0").glyph("+")]);
        rebuild(&d, &c, &mut w);
        assert_eq!(w.cursor, None, "its tile is disabled: dropped");
    }

    #[test]
    fn the_slot_map_numbers_each_group_list_then_its_tabs() {
        let map = SlotMap {
            main_len: 3,
            sec_len: 2,
        };
        let slots: Vec<_> = (0..8).map(|s| map.tab(s)).collect();
        assert_eq!(
            slots,
            vec![
                None,
                Some((Group::Main, 0)),
                Some((Group::Main, 1)),
                Some((Group::Main, 2)),
                None,
                Some((Group::Secondary, 0)),
                Some((Group::Secondary, 1)),
                None,
            ]
        );
        let single = SlotMap {
            main_len: 2,
            sec_len: 0,
        };
        assert_eq!(single.groups().count(), 1, "no empty secondary list");
        assert_eq!(single.tab(2), Some((Group::Main, 1)));
        assert_eq!(single.tab(3), None);
    }

    #[test]
    fn a_routed_click_by_slot_reaches_the_first_and_last_tile_of_each_group() {
        let mut w = build(&grouped(3, 2));
        layout(&mut w);
        let click = InputEvent::Semantics(frust_core::SemanticsAction {
            target: frust_core::accesskit::NodeId(0),
            action: Action::Click,
            data: None,
        });
        let mut log = Log::new();
        for slot in [1, 3, 5, 6, 0, 4, 7] {
            let sa: &mut dyn Any = &mut log;
            let mut ctx = EventCtx::new(sa, Point::ZERO, w.size).with_semantics_slot(slot);
            w.event(&mut ctx, &click);
        }
        assert_eq!(
            log,
            vec![0, 2, 100, 101],
            "lists and past-the-end do nothing"
        );
    }

    #[test]
    fn a_platform_click_reaches_each_group_with_leading_and_trailing_views() {
        fn logic(_: &mut Log) -> GlyphRailView<Log> {
            grouped(3, 2)
                .leading(frust::text("logo"))
                .trailing(frust::text("gear"))
        }
        let mut root: RenderRoot<Log, GlyphRailView<Log>> = RenderRoot::new();
        let mut state = Log::new();
        let mut logic = logic;
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(56.0, 600.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        // A text run carries its content as the value; a tab as the label.
        let node = |text: &str| {
            update
                .nodes
                .iter()
                .find(|(_, n)| n.label() == Some(text) || n.value() == Some(text))
                .map(|(id, n)| (*id, n.role()))
                .unwrap_or_else(|| panic!("a node reading {text:?}"))
        };
        assert_eq!(node("logo").1, Role::Label, "the leading view publishes");
        assert_eq!(node("gear").1, Role::Label, "the trailing view publishes");
        for label in ["m0", "m2", "s0", "s1"] {
            let (id, role) = node(label);
            assert_eq!(role, Role::Tab);
            let outcome = root.perform_accessibility_action(&mut state, id, Action::Click);
            assert!(outcome.handled, "{label} answered as a routed action");
        }
        assert_eq!(state, vec![0, 2, 100, 101]);
    }

    /// A rail 250 px tall with 32 px slots: 154 px between them, too little
    /// for four pinned secondary tiles plus a main row.
    fn short_rail() -> GlyphRailWidget {
        let mut w = build(
            &many(3)
                .secondary(
                    (0..4)
                        .map(|i| rail_item(format!("s{i}")).glyph("+"))
                        .collect(),
                )
                .on_secondary_select(|s: &mut Log, i| s.push(100 + i)),
        );
        layout_in(&mut w, Size::new(400.0, 250.0), None);
        w
    }

    #[test]
    fn a_secondary_group_that_fits_stays_pinned() {
        let mut w = build(&many_two(10));
        layout_in(&mut w, Size::new(400.0, 300.0), None);
        assert!(w.sec_pinned);
        let mut w = build(&rail(None));
        layout_in(&mut w, Size::new(400.0, 20.0), None);
        assert!(w.sec_pinned, "a rail without secondary items never flows");
    }

    #[test]
    fn a_short_rail_never_lets_the_secondary_group_overlap_the_trailing_slot() {
        let mut w = short_rail();
        assert!(!w.sec_pinned, "the secondary group flows");
        let trail = w.trailing.as_ref().unwrap().origin().y;
        let viewport = w.geom().viewport();
        assert!(viewport.y1 <= trail, "the scroll area ends above the slot");
        assert_eq!(
            w.sec_top,
            w.view_top + 3.0 * w.pitch + SECTION_GAP,
            "after the main rows and the divider gap"
        );
        // Nothing at or below the viewport's end takes input, at any offset.
        for offset in [0.0, w.overflow / 2.0, w.overflow] {
            w.set_scroll_y(offset);
            let mut y = viewport.y1;
            while y < w.size.height {
                assert_eq!(w.hit_index(Point::new(28.0, y)), None, "y {y}");
                y += 2.0;
            }
        }
        w.set_scroll_y(0.0);
        let at = Point::new(28.0, trail + 16.0);
        assert!(
            tap(&mut w, at).is_empty(),
            "the trailing slot is not a tile"
        );

        // Every tile paints inside the single scroll clip, divider included.
        let size = w.size;
        let rec = paint(&mut w, size, None);
        assert_eq!(rec.clips, vec![(viewport.origin(), viewport.size())]);
        let divider = rec
            .rects
            .iter()
            .find(|r| r.2 == RAIL_BORDER && r.1.height == BORDER_W && r.1.width > BORDER_W)
            .expect("a divider");
        assert_eq!(divider.0.y, w.sec_top - SECTION_GAP);
    }

    #[test]
    fn the_last_secondary_tile_scrolls_into_view_and_takes_a_press() {
        let mut w = short_rail();
        assert_eq!(
            w.overflow,
            3.0 * w.pitch + SECTION_GAP + 4.0 * w.pitch - w.view_h,
            "the secondary group is part of the scroll content"
        );
        let last = 3 + 3;
        assert!(
            w.geom().row(last).y1 > w.geom().viewport().y1,
            "starts hidden"
        );
        let wheel = InputEvent::Scroll {
            position: centre(w.geom().viewport()),
            delta: ScrollDelta::Pixels(0.0, 10_000.0),
        };
        dispatch(&mut w, &[wheel]);
        assert_eq!(w.scroll_y, w.overflow);
        let (row, viewport) = (w.geom().row(last), w.geom().viewport());
        assert!(row.y0 >= viewport.y0 && row.y1 <= viewport.y1 + 1e-9);
        assert_eq!(tap_tile(&mut w, last), vec![103]);

        // The keyboard reveals a flowing secondary tile too.
        w.set_scroll_y(0.0);
        w.reveal(last);
        assert_eq!(w.scroll_y, w.overflow);
    }

    #[test]
    fn an_app_selected_secondary_tile_scrolls_into_view_when_flowing() {
        let base = || {
            many(3).secondary(
                (0..4)
                    .map(|i| rail_item(format!("s{i}")).glyph("+"))
                    .collect(),
            )
        };
        let a = base();
        let mut w = build(&a);
        layout_in(&mut w, Size::new(400.0, 250.0), None);
        assert!(!w.sec_pinned);
        w.set_scroll_y(0.0);
        let b = base().secondary_selected(Some(3));
        rebuild(&b, &a, &mut w);
        layout_in(&mut w, Size::new(400.0, 250.0), None);
        let (row, viewport) = (w.geom().row(3 + 3), w.geom().viewport());
        assert!(w.scroll_y > 0.0);
        assert!(row.y0 >= viewport.y0 - 1e-9 && row.y1 <= viewport.y1 + 1e-9);

        // A pinned secondary group never scrolls.
        let a = many_two(10);
        let mut w = build(&a);
        layout_in(&mut w, Size::new(400.0, 300.0), None);
        assert!(w.sec_pinned);
        let before = w.scroll_y;
        let b = many_two(10).secondary_selected(Some(1));
        rebuild(&b, &a, &mut w);
        layout_in(&mut w, Size::new(400.0, 300.0), None);
        assert_eq!(w.scroll_y, before);
    }
}
