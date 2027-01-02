//! [`tab_chips`]/[`TabChipsView`]: a chip-style tab strip. Each [`TabChip`]
//! lays out left to right as an optional 1-based index | leading view | label
//! (one line, ellipsized past the max chip width) | status view | close mark.
//! The selected chip has a darker surface fill and a 2px accent line along its
//! top edge; the others take a hover and a press wash; a 1px hairline separates
//! neighbours. [`crate::tabs`] is the underline strip; this is its chip sibling.
//! [`TabChipsView::selection_tone`] takes the accent out of the selection marks
//! and [`TabChipsView::min_chip_width`] floors a chip's width.
//!
//! That is the default [`TabChipStyle::Attached`] row.
//! [`TabChipStyle::Detached`], set through [`TabChipsView::style`], draws
//! separate chips instead: each has the theme's small corner radius and a 1px
//! `outline` border, and an 8px gap replaces the hairline. The selected chip has
//! no top line: it is marked by a 10% `on_surface` fill, which shows on any
//! surface beneath the strip, and by a border in the [`SelectionTone`]'s line
//! colour (`on_surface` under `Neutral`, `primary` under `Accent`). The focus
//! ring is 2px in that same colour, inside the chip. The gap belongs to no chip.
//!
//! Controlled: `on_select(index)` and `on_close(index)` only report; the app
//! feeds `selected` and the tab list back. A press on a chip's close target (a
//! 28px square inside the chip) fires `on_close` only, never `on_select`.
//!
//! Context gestures, both opt-in and both reporting the chip index: with
//! `on_long_press`, a primary press on a chip body (not its close mark) held
//! for `LONG_PRESS_MS` without moving past `TOUCH_SLOP` fires it once, from
//! the `Housekeeping` pass (never from paint); that press then selects, closes
//! and pans nothing. With `on_secondary_tap`, a secondary (right) button down
//! and up on the same chip fires it without selecting or capturing. Only the
//! `Up` of the same press fires it: the strip records the root's pointer-press
//! sequence (`EventCtx::pointer_press_seq`) on the `Down`, and any newer
//! pointer `Down` anywhere invalidates that record, so a press released off
//! the strip (an `Up` the strip never sees) fires nothing later. Neither
//! gesture adds a semantics action, so an app that opens a menu from them must
//! offer it another way too.
//!
//! Overflow pans the strip the way [`crate::tabs`] does (a drag past
//! `TOUCH_SLOP`, a horizontal wheel), and a selection change scrolls the
//! selected chip into view. Both snap: nothing animates, so reduce motion has
//! nothing to shorten. The pan is hand-rolled, not an `item_strip`, because the
//! strip hit-tests chips and close targets itself and pins its two actions
//! around the panned viewport. A pan moves the chips' slot views, so it always
//! requests layout. The leading action is pinned at the leading edge; the
//! trailing one follows the last chip until the chips overflow, then pins.
//!
//! Keyboard: one Tab stop. Left/Right move a focus cursor (ringed while
//! `is_focused_for_ring`), Enter/Space selects it, Delete/Backspace closes it.
//! Semantics: a `TabList` of `Tab` nodes carrying label, selected state, Click,
//! and a "Close" custom action on a closable chip.

use std::rc::Rc;

use frust::authoring::text::{FontFamily, FontWeight, GenericSlot, TextStyle};
use frust::authoring::{
    Action, AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, CustomAction,
    ErasedArgCallback, EventCtx, EventResult, InputEvent, Key, KeyEvent, LayoutCtx, Modifiers,
    NamedKey, PaintCtx, PaintScene, PointerEvent, PointerPhase, PointerSource, Role, ScrollDelta,
    SemanticsAction, SemanticsCtx, View, Widget,
};
use frust::input::{TOUCH_SLOP, WHEEL_LINE_PX};
use frust::{SecondaryTapDetails, ShapeScale, Theme};
use kurbo::{BezPath, Point, Rect, RoundedRect, Shape, Size, Vec2};
use peniko::{Brush, Color};

use crate::SelectionTone;
use crate::list::{GlyphLabel, with_alpha};
use crate::press::{LongPress, SecondaryPress, presses, secondary};
use crate::slot::reconcile_view_slot;

/// Default strip height; chips fill it.
const DEFAULT_HEIGHT: f64 = 40.0;
/// Default widest a chip grows before its label ellipsizes.
const DEFAULT_MAX_CHIP_WIDTH: f64 = 200.0;
/// Default horizontal padding inside a chip.
const DEFAULT_PAD_X: f64 = 14.0;
/// Gap between a chip's parts (index, leading, label, status, close).
const PART_GAP: f64 = 8.0;
/// Label (and index) font size.
const LABEL_SIZE: f32 = 12.5;
/// The narrowest a label is ever given before it ellipsizes.
const LABEL_MIN: f64 = 16.0;
/// The selected chip's top accent line thickness.
const ACCENT_H: f64 = 2.0;
/// The hairline between adjacent chips, and its inset from top and bottom.
const DIVIDER_W: f64 = 1.0;
const DIVIDER_INSET_Y: f64 = 10.0;
/// The space between adjacent chips under [`TabChipStyle::Detached`].
const DETACHED_GAP: f64 = 8.0;
/// A detached chip's border stroke width.
const CHIP_BORDER_W: f64 = 1.0;
/// A detached chip's corner radius without a theme (Glyph `shape.small`).
const CHIP_RADIUS_FALLBACK: f64 = 6.0;
/// Flattening tolerance of the stroked chip outlines.
const PATH_TOLERANCE: f64 = 0.1;
/// Width the close mark takes in a chip's row; its hit target is larger.
const CLOSE_SLOT: f64 = 12.0;
/// Edge of the close mark's cross, and its stroke width.
const CLOSE_ARM: f64 = 7.0;
const CLOSE_STROKE: f64 = 1.5;
/// The close target's edge, centred on the mark and clipped to the chip.
const CLOSE_HIT: f64 = 28.0;
/// Wash alphas over `on_surface`.
const HOVER_WASH_ALPHA: f32 = 0.04;
const PRESS_WASH_ALPHA: f32 = 0.08;
/// The keyboard-focus ring's stroke width.
const FOCUS_RING_W: f64 = 1.0;
/// The keyboard-focus ring's stroke width on a detached chip, wider than the
/// border it covers.
const DETACHED_FOCUS_RING_W: f64 = 2.0;
/// A selected detached chip's fill alpha over `on_surface`.
const DETACHED_SELECTED_ALPHA: f32 = 0.10;
/// The per-node id of the "Close" custom action.
const CLOSE_ACTION_ID: i32 = 1;

// ---- Unthemed fallback constants (Glyph **dark** values) -------------------

const SELECTED_FILL: Color = Color::from_rgb8(0x0a, 0x0c, 0x11); // surface_dim (bg-void)
const ACCENT: Color = Color::from_rgb8(0xff, 0xb6, 0x27); // primary
const LABEL_FG: Color = Color::from_rgb8(0xf2, 0xea, 0xd9); // on_surface
const MUTED_FG: Color = Color::from_rgb8(0xa3, 0x9c, 0x88); // on_surface_variant
const DIVIDER: Color = Color::from_rgb8(0x2a, 0x2d, 0x33); // outline_variant
const NEUTRAL_RING: Color = Color::from_rgb8(0x3e, 0x3f, 0x44); // outline

/// The resolved colours. `on_surface` is the selected label and the base of the
/// washes; `on_surface_variant` is the other labels, the index and the close
/// mark. `line` follows the [`SelectionTone`]: `primary` under `Accent`,
/// `on_surface` under `Neutral`.
///
/// An attached strip fills the selected chip with `surface_dim`, draws its top
/// line in `line`, its focus ring in `ring` (`primary` under `Accent`, `outline`
/// under `Neutral`) and its hairlines in `outline_variant`.
///
/// A detached strip borders an unselected chip in `outline` under either tone,
/// borders the selected chip and draws the focus ring in `line`, and fills the
/// selected chip with `on_surface` at [`DETACHED_SELECTED_ALPHA`].
struct Palette {
    fill: Color,
    line: Color,
    ring: Color,
    label: Color,
    muted: Color,
    divider: Color,
    border: Color,
}

fn palette(theme: Option<&Theme>, tone: SelectionTone) -> Palette {
    let neutral = tone == SelectionTone::Neutral;
    match theme {
        Some(theme) => {
            let s = theme.scheme();
            Palette {
                fill: s.surface_dim,
                line: if neutral { s.on_surface } else { s.primary },
                ring: if neutral { s.outline } else { s.primary },
                label: s.on_surface,
                muted: s.on_surface_variant,
                divider: s.outline_variant,
                border: s.outline,
            }
        }
        None => Palette {
            fill: SELECTED_FILL,
            line: if neutral { LABEL_FG } else { ACCENT },
            ring: if neutral { NEUTRAL_RING } else { ACCENT },
            label: LABEL_FG,
            muted: MUTED_FG,
            divider: DIVIDER,
            border: NEUTRAL_RING,
        },
    }
}

/// Glyph's UI face stack (IBM Plex Mono), the unthemed family.
fn ui_face() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

/// A label or index style: family from the theme's `titleSmall` role.
fn text_style(theme: Option<&Theme>, color: Color, weight: FontWeight) -> TextStyle {
    TextStyle::new(LABEL_SIZE, color)
        .with_family(theme.map_or_else(ui_face, |t| t.type_scale.title_small.family.clone()))
        .with_weight(weight)
}

/// A detached chip's corner radius: the theme's small shape `token` (`None`
/// without a theme) resolved against the chip's own box.
fn chip_radius(token: Option<f64>, size: Size) -> f64 {
    token.map_or(CHIP_RADIUS_FALLBACK, |t| {
        ShapeScale::resolve(t, size.width, size.height)
    })
}

/// The centre line of a `line_w` stroke lying just inside a detached chip's
/// rounded shape, in chip-local coordinates.
fn chip_outline(size: Size, radius: f64, line_w: f64) -> BezPath {
    let inset = line_w / 2.0;
    RoundedRect::new(
        inset,
        inset,
        size.width - inset,
        size.height - inset,
        (radius - inset).max(0.0),
    )
    .to_path(PATH_TOLERANCE)
}

/// How a [`TabChipsView`] draws and spaces its chips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum TabChipStyle {
    /// One strip: square chips side by side with a 1px hairline between
    /// neighbours; the selected one has a `surface_dim` fill and a 2px top
    /// line.
    #[default]
    Attached,
    /// Separate chips: each has the theme's small corner radius and a 1px
    /// `outline` border, and neighbours are 8px apart. The selected one has a
    /// 10% `on_surface` fill, a border in the [`SelectionTone`]'s line colour
    /// and no top line. The focus ring is 2px in that line colour.
    Detached,
}

impl TabChipStyle {
    /// The width between one chip's right edge and the next one's left edge.
    fn gap(self) -> f64 {
        match self {
            TabChipStyle::Attached => DIVIDER_W,
            TabChipStyle::Detached => DETACHED_GAP,
        }
    }
}

/// A view-held, typed index callback (erased on build and rebuild).
type OnIndex<State> = Rc<dyn Fn(&mut State, usize)>;

/// A view-held, typed chip callback that also receives the secondary-tap
/// details (erased on build).
type OnIndexDetails<State> = Rc<dyn Fn(&mut State, usize, SecondaryTapDetails)>;

/// Erase a typed secondary-tap callback into the widget's arg-callback form.
fn erase_secondary_tap<State: 'static>(
    f: &OnIndexDetails<State>,
) -> ErasedArgCallback<(usize, SecondaryTapDetails)> {
    let f = Rc::clone(f);
    Box::new(
        move |ctx: &mut EventCtx, (i, d): (usize, SecondaryTapDetails)| {
            f(ctx.state_mut::<State>(), i, d);
        },
    )
}

/// One chip of a [`TabChipsView`]. See the [module docs](self).
pub struct TabChip<State: 'static> {
    label: String,
    leading: Option<AnyView<State>>,
    status: Option<AnyView<State>>,
    closable: Option<bool>,
}

/// Create a chip labelled `label`.
pub fn tab_chip<State: 'static>(label: impl Into<String>) -> TabChip<State> {
    TabChip {
        label: label.into(),
        leading: None,
        status: None,
        closable: None,
    }
}

impl<State: 'static> TabChip<State> {
    /// Put `view` before the label (after the index), such as a file icon.
    pub fn leading(mut self, view: impl View<State>) -> Self {
        self.leading = Some(AnyView::new(view));
        self
    }

    /// Put `view` after the label, before the close mark, such as a status dot.
    pub fn status(mut self, view: impl View<State>) -> Self {
        self.status = Some(AnyView::new(view));
        self
    }

    /// Whether this chip shows a close mark. Defaults to `true` whenever the
    /// strip has [`TabChipsView::on_close`]; without it no chip is closable.
    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = Some(closable);
        self
    }
}

/// A declarative chip tab strip. See the [module docs](self).
pub struct TabChipsView<State: 'static> {
    tabs: Vec<TabChip<State>>,
    selected: Option<usize>,
    on_select: Option<OnIndex<State>>,
    on_close: Option<OnIndex<State>>,
    on_long_press: Option<OnIndex<State>>,
    on_secondary_tap: Option<OnIndexDetails<State>>,
    leading_action: Option<AnyView<State>>,
    trailing_action: Option<AnyView<State>>,
    height: f64,
    show_index: bool,
    max_chip_width: f64,
    chip_padding_x: f64,
    min_chip_width: f64,
    selection_tone: SelectionTone,
    style: TabChipStyle,
}

/// Create a chip tab strip over `tabs`, nothing selected. Chain
/// [`TabChipsView::selected`] and [`TabChipsView::on_select`] to make it a
/// working tab bar.
pub fn tab_chips<State: 'static>(tabs: Vec<TabChip<State>>) -> TabChipsView<State> {
    TabChipsView {
        tabs,
        selected: None,
        on_select: None,
        on_close: None,
        on_long_press: None,
        on_secondary_tap: None,
        leading_action: None,
        trailing_action: None,
        height: DEFAULT_HEIGHT,
        show_index: false,
        max_chip_width: DEFAULT_MAX_CHIP_WIDTH,
        chip_padding_x: DEFAULT_PAD_X,
        min_chip_width: 0.0,
        selection_tone: SelectionTone::Accent,
        style: TabChipStyle::Attached,
    }
}

impl<State: 'static> TabChipsView<State> {
    /// The app-confirmed selected index (`None`, or out of range: none).
    pub fn selected(mut self, selected: Option<usize>) -> Self {
        self.selected = selected;
        self
    }

    /// Fire `on_select(state, index)` on a tap on a chip, Enter/Space on the
    /// focus cursor, or an accessibility Click. Never self-mutating.
    pub fn on_select<F: Fn(&mut State, usize) + 'static>(mut self, on_select: F) -> Self {
        self.on_select = Some(Rc::new(on_select));
        self
    }

    /// Fire `on_close(state, index)` on a tap on a chip's close mark,
    /// Delete/Backspace on the focus cursor, or the "Close" accessibility
    /// action. Setting it makes every chip closable unless it opts out.
    pub fn on_close<F: Fn(&mut State, usize) + 'static>(mut self, on_close: F) -> Self {
        self.on_close = Some(Rc::new(on_close));
        self
    }

    /// Fire `on_long_press(state, index)` once when a primary press on a
    /// chip's body (not its close mark) is held for
    /// [`LONG_PRESS_MS`](frust::input::LONG_PRESS_MS) without moving past
    /// [`TOUCH_SLOP`]; the release that follows selects, closes and pans
    /// nothing. Delivered on the `Housekeeping` pass, never from paint.
    ///
    /// No accessibility action is added: a screen-reader user needs the app
    /// to offer the same menu another way.
    pub fn on_long_press<F: Fn(&mut State, usize) + 'static>(mut self, on_long_press: F) -> Self {
        self.on_long_press = Some(Rc::new(on_long_press));
        self
    }

    /// Fire `on_secondary_tap(state, index, details)` when a secondary (right)
    /// button goes down and comes up on the same chip, close mark included, as
    /// one press. `details.local_position` is the `Up`'s position in the
    /// strip's own coordinates and `details.modifiers` the modifiers held at
    /// the `Up`, so an app can open a context menu at the click. It selects
    /// nothing and opens no pointer capture. A record fires only for the `Up`
    /// of the same press: any newer pointer `Down` anywhere invalidates it, so
    /// a press released off the strip never fires.
    ///
    /// No accessibility action is added: a screen-reader user needs the app
    /// to offer the same menu another way.
    pub fn on_secondary_tap<F: Fn(&mut State, usize, SecondaryTapDetails) + 'static>(
        mut self,
        on_secondary_tap: F,
    ) -> Self {
        self.on_secondary_tap = Some(Rc::new(on_secondary_tap));
        self
    }

    /// Pin `view` at the strip's leading edge, before the chips.
    pub fn leading_action(mut self, view: impl View<State>) -> Self {
        self.leading_action = Some(AnyView::new(view));
        self
    }

    /// Place `view` right after the last chip (a '+' button); once the chips
    /// overflow it stays pinned at the strip's trailing edge.
    pub fn trailing_action(mut self, view: impl View<State>) -> Self {
        self.trailing_action = Some(AnyView::new(view));
        self
    }

    /// The strip height in logical px (default 40); chips fill it.
    pub fn height(mut self, height: f64) -> Self {
        self.height = height;
        self
    }

    /// Draw a 1-based index before each label (default `false`).
    pub fn show_index(mut self, show: bool) -> Self {
        self.show_index = show;
        self
    }

    /// The narrowest a chip is laid out (default 0: no floor). A narrower chip
    /// is widened to `width` and its whole content group (index, leading view,
    /// label, status view, close mark) is centred in it; the chip's press and
    /// close targets move with the content. A non-finite or negative `width`
    /// counts as 0. [`max_chip_width`](Self::max_chip_width) wins when it is
    /// smaller than this floor: the chip is then widened only that far.
    pub fn min_chip_width(mut self, width: f64) -> Self {
        self.min_chip_width = if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// Which colour roles mark the selection (default
    /// [`SelectionTone::Accent`]: the selected chip's top line and the focus
    /// ring are `primary`). Under [`SelectionTone::Neutral`] the top line is
    /// `on_surface` and the focus ring `outline`. The selected label is
    /// `on_surface` and the fills are the same under either tone. A
    /// [`TabChipStyle::Detached`] chip has no top line, so there the tone
    /// colours the selected chip's border and the focus ring: both `primary`
    /// under `Accent` and `on_surface` under `Neutral`.
    pub fn selection_tone(mut self, tone: SelectionTone) -> Self {
        self.selection_tone = tone;
        self
    }

    /// How the chips are drawn and spaced (default
    /// [`TabChipStyle::Attached`]).
    pub fn style(mut self, style: TabChipStyle) -> Self {
        self.style = style;
        self
    }

    /// The widest a chip grows before its label ellipsizes (default 200).
    pub fn max_chip_width(mut self, width: f64) -> Self {
        self.max_chip_width = width;
        self
    }

    /// Horizontal padding inside each chip (default 14).
    pub fn chip_padding_x(mut self, padding: f64) -> Self {
        self.chip_padding_x = padding;
        self
    }
}

/// One retained chip: its runs, slot pods and laid-out geometry. Every `x` is
/// content-relative (chip 0 starts at 0, before the pan).
struct Chip {
    text: String,
    label: GlyphLabel,
    index: GlyphLabel,
    leading: Option<ChildPod>,
    status: Option<ChildPod>,
    closable: Option<bool>,
    x: f64,
    width: f64,
    index_x: f64,
    index_size: Size,
    leading_x: f64,
    label_x: f64,
    label_size: Size,
    status_x: f64,
    close_x: f64,
    has_close: bool,
}

impl Chip {
    fn new<State: 'static>(tab: &TabChip<State>, position: usize, ctx: &mut BuildCtx<'_>) -> Self {
        Chip {
            text: tab.label.clone(),
            label: GlyphLabel::single_line(tab.label.clone()),
            index: GlyphLabel::new((position + 1).to_string()),
            leading: tab
                .leading
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            status: tab
                .status
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            closable: tab.closable,
            x: 0.0,
            width: 0.0,
            index_x: 0.0,
            index_size: Size::ZERO,
            leading_x: 0.0,
            label_x: 0.0,
            label_size: Size::ZERO,
            status_x: 0.0,
            close_x: 0.0,
            has_close: false,
        }
    }
}

/// What a pointer is over: a chip's body, its close target, or (only while the
/// strip overflows) the pannable viewport off any chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Chip(usize),
    Close(usize),
    Strip,
}

impl Target {
    /// The chip index a body or close target names; `None` for the strip.
    fn chip(self) -> Option<usize> {
        match self {
            Target::Chip(i) | Target::Close(i) => Some(i),
            Target::Strip => None,
        }
    }
}

/// The strip's own armed gesture, from a primary `Down` to its `Up`/`Cancel`.
#[derive(Clone, Copy)]
struct Gesture {
    target: Target,
    start: Point,
    last: Point,
    panning: bool,
    /// Whether the pointer is still over the armed target (the press wash).
    inside: bool,
}

/// The retained widget for a [`TabChipsView`].
pub struct TabChipsWidget {
    chips: Vec<Chip>,
    selected: Option<usize>,
    on_select: Option<ErasedArgCallback<usize>>,
    on_close: Option<ErasedArgCallback<usize>>,
    on_long_press: Option<ErasedArgCallback<usize>>,
    on_secondary_tap: Option<ErasedArgCallback<(usize, SecondaryTapDetails)>>,
    leading_action: Option<ChildPod>,
    trailing_action: Option<ChildPod>,
    height: f64,
    show_index: bool,
    max_chip_width: f64,
    pad_x: f64,
    min_chip_width: f64,
    selection_tone: SelectionTone,
    style: TabChipStyle,
    /// The size from the last layout.
    size: Size,
    /// The chips' viewport: left edge (the leading action's width) and width.
    view_x: f64,
    view_w: f64,
    /// The chips' total width, and how far it exceeds the viewport.
    content_w: f64,
    overflow: f64,
    /// The pan offset, clamped to `[0, overflow]`.
    scroll_x: f64,
    /// Set by a selection change; the next layout scrolls the chip into view.
    reveal_selected: bool,
    gesture: Option<Gesture>,
    /// The long-press timer of the armed chip press (armed only with
    /// `on_long_press`).
    long_press: LongPress<usize>,
    /// The chip a secondary button went down on, awaiting its `Up`.
    secondary_press: SecondaryPress<usize>,
    hover: Option<Target>,
    /// The keyboard focus cursor; `None` falls back to the selected chip.
    cursor: Option<usize>,
}

impl<State: 'static> View<State> for TabChipsView<State> {
    type Element = TabChipsWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> TabChipsWidget {
        TabChipsWidget {
            chips: self
                .tabs
                .iter()
                .enumerate()
                .map(|(i, tab)| Chip::new(tab, i, ctx))
                .collect(),
            selected: self.selected,
            on_select: self
                .on_select
                .as_ref()
                .map(frust::authoring::erase_callback_arg),
            on_close: self
                .on_close
                .as_ref()
                .map(frust::authoring::erase_callback_arg),
            on_long_press: self
                .on_long_press
                .as_ref()
                .map(frust::authoring::erase_callback_arg),
            on_secondary_tap: self.on_secondary_tap.as_ref().map(erase_secondary_tap),
            leading_action: self
                .leading_action
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            trailing_action: self
                .trailing_action
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            height: self.height,
            show_index: self.show_index,
            max_chip_width: self.max_chip_width,
            pad_x: self.chip_padding_x,
            min_chip_width: self.min_chip_width,
            selection_tone: self.selection_tone,
            style: self.style,
            size: Size::ZERO,
            view_x: 0.0,
            view_w: 0.0,
            content_w: 0.0,
            overflow: 0.0,
            scroll_x: 0.0,
            reveal_selected: true,
            gesture: None,
            long_press: LongPress::default(),
            secondary_press: SecondaryPress::default(),
            hover: None,
            cursor: None,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut TabChipsWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        const RELAYOUT: ChangeFlags = ChangeFlags::LAYOUT.union(ChangeFlags::PAINT);
        let mut flags = ChangeFlags::NONE;

        // Chips reconcile positionally: the shared prefix diffs in place.
        for (k, ((a, b), chip)) in prev
            .tabs
            .iter()
            .zip(&self.tabs)
            .zip(&mut element.chips)
            .enumerate()
        {
            if a.label != b.label {
                // Chip `k` now names another tab: a press queued, delivered or
                // recorded for it must neither deliver nor select here. Presses
                // on any other chip are untouched.
                element.long_press.cancel_target(k);
                element.secondary_press.cancel_target(k);
                if element.gesture.is_some_and(|g| g.target.chip() == Some(k)) {
                    element.gesture = None;
                }
                chip.label = GlyphLabel::single_line(b.label.clone());
                chip.text = b.label.clone();
                flags |= RELAYOUT;
            }
            if a.closable != b.closable {
                chip.closable = b.closable;
                flags |= RELAYOUT;
            }
            flags |= reconcile_view_slot(
                a.leading.as_ref(),
                b.leading.as_ref(),
                &mut chip.leading,
                ctx,
            );
            flags |=
                reconcile_view_slot(a.status.as_ref(), b.status.as_ref(), &mut chip.status, ctx);
        }
        let (old_n, new_n) = (prev.tabs.len(), self.tabs.len());
        if new_n < old_n {
            for (tab, mut chip) in prev.tabs[new_n..].iter().zip(element.chips.drain(new_n..)) {
                for (view, pod) in [
                    (&tab.leading, &mut chip.leading),
                    (&tab.status, &mut chip.status),
                ] {
                    if let (Some(v), Some(p)) = (view, pod.as_mut()) {
                        frust::authoring::teardown_child(v, p, ctx);
                    }
                }
            }
        } else {
            for (i, tab) in self.tabs.iter().enumerate().skip(old_n) {
                element.chips.push(Chip::new(tab, i, ctx));
            }
        }
        if new_n != old_n {
            // Indices shifted: an armed press or a hover could name another tab.
            element.gesture = None;
            element.long_press.cancel();
            element.secondary_press.cancel();
            element.hover = None;
            flags |= RELAYOUT;
        }

        if prev.selected != self.selected {
            element.selected = self.selected;
            element.reveal_selected = true;
            flags |= RELAYOUT;
        }
        if prev.height != self.height
            || prev.show_index != self.show_index
            || prev.max_chip_width != self.max_chip_width
            || prev.chip_padding_x != self.chip_padding_x
            || prev.min_chip_width != self.min_chip_width
            || prev.on_close.is_some() != self.on_close.is_some()
        {
            element.height = self.height;
            element.show_index = self.show_index;
            element.max_chip_width = self.max_chip_width;
            element.pad_x = self.chip_padding_x;
            element.min_chip_width = self.min_chip_width;
            flags |= RELAYOUT;
        }
        if prev.style != self.style {
            element.style = self.style;
            flags |= RELAYOUT;
        }
        if prev.selection_tone != self.selection_tone {
            element.selection_tone = self.selection_tone;
            flags |= ChangeFlags::PAINT;
        }
        if prev.on_select.is_some() != self.on_select.is_some() {
            flags |= ChangeFlags::PAINT;
        }
        flags |= reconcile_view_slot(
            prev.leading_action.as_ref(),
            self.leading_action.as_ref(),
            &mut element.leading_action,
            ctx,
        );
        flags |= reconcile_view_slot(
            prev.trailing_action.as_ref(),
            self.trailing_action.as_ref(),
            &mut element.trailing_action,
            ctx,
        );
        // Closures aren't comparable: always reinstall the adapters.
        element.on_select = self
            .on_select
            .as_ref()
            .map(frust::authoring::erase_callback_arg);
        element.on_close = self
            .on_close
            .as_ref()
            .map(frust::authoring::erase_callback_arg);
        element.on_long_press = self
            .on_long_press
            .as_ref()
            .map(frust::authoring::erase_callback_arg);
        element.on_secondary_tap = self.on_secondary_tap.as_ref().map(erase_secondary_tap);
        // A dropped handler takes its armed gesture with it.
        if self.on_long_press.is_none() {
            element.long_press.cancel();
        }
        if self.on_secondary_tap.is_none() {
            element.secondary_press.cancel();
        }
        flags
    }

    fn teardown(&self, element: &mut TabChipsWidget, ctx: &mut BuildCtx<'_>) {
        for (tab, chip) in self.tabs.iter().zip(&mut element.chips) {
            for (view, pod) in [
                (&tab.leading, &mut chip.leading),
                (&tab.status, &mut chip.status),
            ] {
                if let (Some(v), Some(p)) = (view, pod.as_mut()) {
                    frust::authoring::teardown_child(v, p, ctx);
                }
            }
        }
        for (view, pod) in [
            (&self.leading_action, &mut element.leading_action),
            (&self.trailing_action, &mut element.trailing_action),
        ] {
            if let (Some(v), Some(p)) = (view, pod.as_mut()) {
                frust::authoring::teardown_child(v, p, ctx);
            }
        }
    }
}

impl TabChipsWidget {
    /// Strip x of content x 0: the viewport's left edge minus the pan.
    fn shift(&self) -> f64 {
        self.view_x - self.scroll_x
    }

    fn set_scroll_x(&mut self, value: f64) {
        self.scroll_x = value.clamp(0.0, self.overflow);
    }

    /// Pan the least amount that shows chip `i` whole (no-op without overflow).
    fn reveal(&mut self, i: usize) {
        let Some(chip) = self.chips.get(i) else {
            return;
        };
        let (left, right) = (chip.x, chip.x + chip.width);
        if left < self.scroll_x {
            self.set_scroll_x(left);
        } else if right > self.scroll_x + self.view_w {
            self.set_scroll_x(right - self.view_w);
        }
    }

    /// The keyboard cursor, clamped to the chips; else the selected chip, else
    /// the first. `None` only with no chips.
    fn cursor_index(&self) -> Option<usize> {
        let n = self.chips.len();
        if n == 0 {
            return None;
        }
        let fallback = self.selected.filter(|s| *s < n).unwrap_or(0);
        Some(self.cursor.map_or(fallback, |c| c.min(n - 1)))
    }

    /// Chip `i`'s rect in strip coordinates.
    fn chip_rect(&self, i: usize) -> Rect {
        let chip = &self.chips[i];
        let x = self.shift() + chip.x;
        Rect::new(x, 0.0, x + chip.width, self.size.height)
    }

    /// Chip `i`'s close target: [`CLOSE_HIT`] square on the mark, inside the chip.
    fn close_rect(&self, i: usize) -> Rect {
        let chip = &self.chips[i];
        let centre = Point::new(
            self.shift() + chip.close_x + CLOSE_SLOT / 2.0,
            self.size.height / 2.0,
        );
        Rect::from_center_size(centre, Size::new(CLOSE_HIT, CLOSE_HIT)).intersect(self.chip_rect(i))
    }

    /// What strip-local `pos` is over; chips only inside the viewport.
    fn target_at(&self, pos: Point) -> Option<Target> {
        let in_view = pos.y >= 0.0
            && pos.y <= self.size.height
            && pos.x >= self.view_x
            && pos.x <= self.view_x + self.view_w;
        if !in_view {
            return None;
        }
        let hit = (0..self.chips.len()).find(|&i| self.chip_rect(i).contains(pos));
        match hit {
            Some(i) if self.chips[i].has_close && self.close_rect(i).contains(pos) => {
                Some(Target::Close(i))
            }
            Some(i) => Some(Target::Chip(i)),
            None if self.overflow > 0.0 => Some(Target::Strip),
            None => None,
        }
    }

    /// Every slot pod in hit order (on top first), each flagged when it rides
    /// the panned viewport rather than being pinned.
    fn pods_mut(&mut self) -> Vec<(&mut ChildPod, bool)> {
        let mut pods: Vec<(&mut ChildPod, bool)> = Vec::new();
        if let Some(p) = self.trailing_action.as_mut() {
            pods.push((p, false));
        }
        if let Some(p) = self.leading_action.as_mut() {
            pods.push((p, false));
        }
        for chip in self.chips.iter_mut().rev() {
            for p in [chip.status.as_mut(), chip.leading.as_mut()]
                .into_iter()
                .flatten()
            {
                pods.push((p, true));
            }
        }
        pods
    }

    /// Hit-route a positional event to the slot pods; a pod that claims focus
    /// ends every other pod's focus link.
    fn route_to_pods(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let pos = event.position();
        let in_view = pos.x >= self.view_x && pos.x <= self.view_x + self.view_w;
        let mut pods = self.pods_mut();
        frust::authoring::retire_stale_focus_links(pods.iter_mut().map(|(p, _)| &mut **p));
        let mut result = EventResult::Ignored;
        let mut claimant = None;
        for (i, (pod, rides)) in pods.iter_mut().enumerate() {
            if (*rides && !in_view) || !pod.contains(pos) {
                continue;
            }
            let (r, claimed) = frust::authoring::event_child_reporting_claim(pod, ctx, event);
            if claimed {
                claimant = Some(i);
            }
            if r == EventResult::Handled {
                result = r;
                break;
            }
        }
        if let Some(k) = claimant {
            for (i, (pod, _)) in pods.iter_mut().enumerate() {
                if i != k && pod.is_focused() {
                    pod.set_focused(false);
                }
            }
        }
        result
    }

    /// Answer an accessibility action aimed at one of this strip's chip nodes
    /// (slot 0 is the `TabList`, chip `i` is slot `i + 1`).
    fn answer_semantics(&mut self, ctx: &mut EventCtx, action: &SemanticsAction) -> EventResult {
        let Some(i) = ctx
            .semantics_slot()
            .and_then(|s| (s as usize).checked_sub(1))
            .filter(|&i| i < self.chips.len())
        else {
            return EventResult::Ignored;
        };
        let callback = match action.action {
            Action::Click => self.on_select.as_mut(),
            Action::CustomAction
                if action.custom_action_id() == Some(CLOSE_ACTION_ID)
                    && self.chips[i].has_close =>
            {
                self.on_close.as_mut()
            }
            _ => None,
        };
        let Some(callback) = callback else {
            return EventResult::Ignored;
        };
        callback(ctx, i);
        self.cursor = Some(i);
        ctx.request_redraw();
        EventResult::Handled
    }

    /// The focus cursor's keys; only called while the strip holds focus.
    fn key(&mut self, ctx: &mut EventCtx, key: &KeyEvent) -> EventResult {
        let Some(cur) = self.cursor_index() else {
            return EventResult::Ignored;
        };
        if key.is_activation() {
            if let Some(cb) = self.on_select.as_mut() {
                cb(ctx, cur);
            }
            self.cursor = Some(cur);
            ctx.request_redraw();
            return EventResult::Handled;
        }
        if key.modifiers != Modifiers::default() {
            return EventResult::Ignored;
        }
        let next = match key.key {
            Key::Named(NamedKey::ArrowLeft) => cur.saturating_sub(1),
            Key::Named(NamedKey::ArrowRight) => (cur + 1).min(self.chips.len() - 1),
            Key::Named(NamedKey::Delete | NamedKey::Backspace) => {
                if key.repeat || !self.chips[cur].has_close {
                    return EventResult::Ignored;
                }
                if let Some(cb) = self.on_close.as_mut() {
                    cb(ctx, cur);
                }
                return EventResult::Handled;
            }
            _ => return EventResult::Ignored,
        };
        // An arrow at either end is still answered, so it never scrolls an ancestor.
        self.cursor = Some(next);
        let before = self.scroll_x;
        self.reveal(next);
        if self.scroll_x != before {
            ctx.request_layout();
        }
        ctx.request_redraw();
        EventResult::Handled
    }

    /// Pan by `dx` (content moves left for a positive delta).
    fn pan_by(&mut self, ctx: &mut EventCtx, dx: f64) {
        let before = self.scroll_x;
        self.set_scroll_x(self.scroll_x + dx);
        if self.scroll_x != before {
            ctx.request_layout();
            ctx.request_redraw();
        }
    }

    /// Continue the strip's own armed gesture.
    fn gesture_event(
        &mut self,
        ctx: &mut EventCtx,
        mut g: Gesture,
        p: &PointerEvent,
    ) -> EventResult {
        if matches!(p.phase, PointerPhase::Down | PointerPhase::Up) && !presses(p) {
            // A chorded non-primary button: a secondary Down or Up ends the
            // held primary press as cancelled and fires nothing; the middle
            // button is ignored.
            if secondary(p) {
                self.gesture = None;
                self.long_press.cancel();
                self.secondary_press.cancel();
                ctx.request_redraw();
                return EventResult::Handled;
            }
            return EventResult::Ignored;
        }
        match p.phase {
            PointerPhase::Down => return EventResult::Handled,
            PointerPhase::Move => {
                self.long_press.track(p.position);
                if self.long_press.fired() {
                    // A fired long-press owns the rest of the press: no pan.
                    self.gesture = Some(g);
                    return EventResult::Handled;
                }
                if g.panning {
                    let dx = p.position.x - g.last.x;
                    g.last = p.position;
                    self.pan_by(ctx, -dx);
                } else if self.overflow > 0.0 && (p.position.x - g.start.x).abs() > TOUCH_SLOP {
                    // Past the slop the press becomes a pan and fires nothing.
                    g.panning = true;
                    g.inside = false;
                    g.last = p.position;
                    ctx.request_redraw();
                } else {
                    let inside = self.target_at(p.position) == Some(g.target);
                    if inside != g.inside {
                        g.inside = inside;
                        ctx.request_redraw();
                    }
                }
                self.gesture = Some(g);
            }
            PointerPhase::Up => {
                self.gesture = None;
                let fired = self.long_press.release();
                if !fired && !g.panning && self.target_at(p.position) == Some(g.target) {
                    let (callback, i) = match g.target {
                        Target::Chip(i) => (self.on_select.as_mut(), i),
                        Target::Close(i) => (self.on_close.as_mut(), i),
                        Target::Strip => (None, 0),
                    };
                    if let Some(cb) = callback {
                        cb(ctx, i);
                    }
                }
                ctx.request_redraw();
            }
            PointerPhase::Cancel => {
                self.gesture = None;
                self.long_press.cancel();
                ctx.request_redraw();
            }
        }
        EventResult::Handled
    }

    /// The chip (body or close mark) under strip-local `pos`, if any.
    fn chip_at(&self, pos: Point) -> Option<usize> {
        self.target_at(pos).and_then(Target::chip)
    }

    /// A secondary-button `Down`/`Up` pair of one press on one chip fires
    /// `on_secondary_tap`; without the handler it is ignored, as before. A
    /// record whose press a newer `Down` anywhere outdated is dropped by the
    /// next secondary `Up` that reaches the strip, which it leaves unhandled.
    fn secondary_pointer(&mut self, ctx: &mut EventCtx, p: &PointerEvent) -> EventResult {
        if self.on_secondary_tap.is_none() {
            return EventResult::Ignored;
        }
        let seq = ctx.pointer_press_seq();
        let modifiers = ctx.modifiers();
        match p.phase {
            PointerPhase::Down => {
                self.secondary_press.down(self.chip_at(p.position), seq);
                if self.secondary_press.armed() {
                    EventResult::Handled
                } else {
                    EventResult::Ignored
                }
            }
            PointerPhase::Up => {
                if !self.secondary_press.armed_for(seq) {
                    self.secondary_press.cancel();
                    return EventResult::Ignored;
                }
                if let Some(i) = self.secondary_press.up(self.chip_at(p.position), seq)
                    && let Some(cb) = self.on_secondary_tap.as_mut()
                {
                    cb(ctx, (i, SecondaryTapDetails::new(p.position, modifiers)));
                }
                EventResult::Handled
            }
            PointerPhase::Cancel => {
                self.secondary_press.cancel();
                EventResult::Ignored
            }
            PointerPhase::Move => EventResult::Ignored,
        }
    }

    fn pointer(&mut self, ctx: &mut EventCtx, p: &PointerEvent, event: &InputEvent) -> EventResult {
        if let Some(g) = self.gesture {
            return self.gesture_event(ctx, g, p);
        }
        if let Some((pod, _)) = self.pods_mut().into_iter().find(|(p, _)| p.is_active()) {
            return frust::authoring::route_event_single(pod, ctx, event);
        }
        if self.route_to_pods(ctx, event) == EventResult::Handled {
            return EventResult::Handled;
        }
        if secondary(p) && p.phase != PointerPhase::Move {
            return self.secondary_pointer(ctx, p);
        }
        match p.phase {
            PointerPhase::Down => {
                if !presses(p) {
                    return EventResult::Ignored;
                }
                self.secondary_press.cancel();
                let Some(target) = self.target_at(p.position) else {
                    return EventResult::Ignored;
                };
                if ctx.pointer_id().source == PointerSource::Mouse {
                    ctx.request_focus();
                }
                if let Target::Chip(i) | Target::Close(i) = target {
                    self.cursor = Some(i);
                }
                self.gesture = Some(Gesture {
                    target,
                    start: p.position,
                    last: p.position,
                    panning: false,
                    inside: true,
                });
                match target {
                    Target::Chip(i) if self.on_long_press.is_some() => {
                        self.long_press.arm(i, ctx.input_time(), p.position);
                    }
                    _ => self.long_press.cancel(),
                }
                ctx.capture_pointer();
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Move => {
                // The hover pass: claim after the slot pods had theirs.
                let over = self.target_at(p.position).filter(|t| *t != Target::Strip);
                if over.is_some() {
                    ctx.claim_hover();
                }
                if over != self.hover {
                    self.hover = over;
                    ctx.request_redraw();
                }
                EventResult::Ignored
            }
            PointerPhase::Up | PointerPhase::Cancel => EventResult::Ignored,
        }
    }
}

/// Paint a close cross centred at `centre`.
fn paint_close(scene: &mut dyn PaintScene, centre: Point, color: Color) {
    let a = CLOSE_ARM / 2.0;
    scene.stroke_line(
        centre + Vec2::new(-a, -a),
        centre + Vec2::new(a, a),
        CLOSE_STROKE,
        color,
    );
    scene.stroke_line(
        centre + Vec2::new(-a, a),
        centre + Vec2::new(a, -a),
        CLOSE_STROKE,
        color,
    );
}

impl Widget for TabChipsWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let theme = Theme::from_layout_ctx(ctx);
        let pal = palette(theme, self.selection_tone);
        let selected_style = text_style(theme, pal.label, FontWeight::MEDIUM);
        let plain_style = text_style(theme, pal.muted, FontWeight::MEDIUM);
        let index_style = text_style(theme, pal.muted, FontWeight::REGULAR);

        let h = self.height.clamp(bc.min().height, bc.max().height);
        let max_w = bc.max().width;
        let action_bc = BoxConstraints::loose(Size::new(max_w, h));
        let slot_bc = BoxConstraints::loose(Size::new(self.max_chip_width, h));
        let lead = self
            .leading_action
            .as_mut()
            .map(|p| p.layout_child(ctx, &action_bc));
        let trail = self
            .trailing_action
            .as_mut()
            .map(|p| p.layout_child(ctx, &action_bc));
        let (lead_w, trail_w) = (
            lead.map_or(0.0, |s| s.width),
            trail.map_or(0.0, |s| s.width),
        );

        let can_close = self.on_close.is_some();
        // The maximum wins over a larger floor.
        let floor = self.min_chip_width.min(self.max_chip_width);
        let gap = self.style.gap();
        let mut x = 0.0;
        for (i, chip) in self.chips.iter_mut().enumerate() {
            let index_w = self.show_index.then(|| {
                chip.index_size = chip.index.layout(ctx, &index_style, None);
                chip.index_size.width
            });
            let leading_w = chip
                .leading
                .as_mut()
                .map(|p| p.layout_child(ctx, &slot_bc).width);
            let status_w = chip
                .status
                .as_mut()
                .map(|p| p.layout_child(ctx, &slot_bc).width);
            chip.has_close = can_close && chip.closable.unwrap_or(true);
            let close_w = chip.has_close.then_some(CLOSE_SLOT);

            // Every part besides the label brings one gap to its neighbour.
            let fixed: f64 = [index_w, leading_w, status_w, close_w]
                .into_iter()
                .flatten()
                .map(|w| w + PART_GAP)
                .sum();
            let label_max = (self.max_chip_width - 2.0 * self.pad_x - fixed).max(LABEL_MIN);
            let style = if self.selected == Some(i) {
                &selected_style
            } else {
                &plain_style
            };
            chip.label_size = chip.label.layout(ctx, style, Some(label_max as f32));

            // Half of what the floor adds goes on each side of the content.
            let natural = 2.0 * self.pad_x + fixed + chip.label_size.width;
            let inset = (floor - natural).max(0.0) / 2.0;

            let mut cx = x + self.pad_x + inset;
            if let Some(w) = index_w {
                chip.index_x = cx;
                cx += w + PART_GAP;
            }
            if let Some(w) = leading_w {
                chip.leading_x = cx;
                cx += w + PART_GAP;
            }
            chip.label_x = cx;
            cx += chip.label_size.width;
            if let Some(w) = status_w {
                chip.status_x = cx + PART_GAP;
                cx += PART_GAP + w;
            }
            if close_w.is_some() {
                chip.close_x = cx + PART_GAP;
                cx += PART_GAP + CLOSE_SLOT;
            }
            cx += self.pad_x;
            chip.x = x;
            // A widened chip is exactly the floor, free of summing error.
            chip.width = if inset > 0.0 { floor } else { cx - x };
            x += chip.width + gap;
        }
        self.content_w = if self.chips.is_empty() { 0.0 } else { x - gap };

        let natural_w = lead_w + self.content_w + trail_w;
        let strip_w = if max_w.is_finite() { max_w } else { natural_w };
        let size = bc.constrain(Size::new(strip_w, h));
        self.size = size;
        self.view_x = lead_w;
        let trail_x = if natural_w <= size.width {
            self.view_w = self.content_w;
            self.overflow = 0.0;
            lead_w + self.content_w
        } else {
            self.view_w = (size.width - lead_w - trail_w).max(0.0);
            self.overflow = (self.content_w - self.view_w).max(0.0);
            size.width - trail_w
        };
        self.set_scroll_x(self.scroll_x);
        if self.reveal_selected {
            self.reveal_selected = false;
            if let Some(i) = self.selected {
                self.reveal(i);
            }
        }

        // Place the slot pods, each centred vertically; chip slots ride the pan.
        let centred = |p: &mut ChildPod, x: f64| {
            let y = (size.height - p.size().height) / 2.0;
            p.set_origin(Point::new(x, y));
        };
        if let Some(p) = self.leading_action.as_mut() {
            centred(p, 0.0);
        }
        if let Some(p) = self.trailing_action.as_mut() {
            centred(p, trail_x);
        }
        let shift = self.shift();
        for chip in &mut self.chips {
            if let Some(p) = chip.leading.as_mut() {
                centred(p, shift + chip.leading_x);
            }
            if let Some(p) = chip.status.as_mut() {
                centred(p, shift + chip.status_x);
            }
        }
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let pal = palette(theme, self.selection_tone);
        let corner = theme.map(|t| t.shape.small);
        // Time a held press; a fired one is only queued here, never run.
        self.long_press.advance(ctx);
        // The hover link is authoritative: the pointer may have left unseen.
        if !ctx.is_hovered() {
            self.hover = None;
        }
        let o = ctx.origin();
        let h = ctx.size().height;
        let ring = ctx
            .is_focused_for_ring()
            .then(|| self.cursor_index())
            .flatten();
        let fired = self.long_press.fired();
        let pressed = self
            .gesture
            .filter(|g| g.inside && !g.panning && !fired)
            .map(|g| g.target);
        let shift = self.shift();
        let n = self.chips.len();
        let detached = self.style == TabChipStyle::Detached;

        scene.push_clip(o + Vec2::new(self.view_x, 0.0), Size::new(self.view_w, h));
        for (i, chip) in self.chips.iter_mut().enumerate() {
            let chip_o = Point::new(o.x + shift + chip.x, o.y);
            let chip_s = Size::new(chip.width, h);
            let selected = self.selected == Some(i);
            // A detached chip's fills and outlines all follow this radius.
            let radius = detached.then(|| chip_radius(corner, chip_s));
            if selected {
                match radius {
                    Some(r) => {
                        let color = with_alpha(pal.label, DETACHED_SELECTED_ALPHA);
                        scene.fill_rounded_rect(chip_o, chip_s, r, color);
                    }
                    None => scene.fill_rect(chip_o, chip_s, pal.fill),
                }
            }
            let wash = match (pressed, self.hover) {
                (Some(Target::Chip(j) | Target::Close(j)), _) if j == i => Some(PRESS_WASH_ALPHA),
                (_, Some(Target::Chip(j) | Target::Close(j))) if j == i => Some(HOVER_WASH_ALPHA),
                _ => None,
            };
            if let Some(alpha) = wash {
                let color = with_alpha(pal.label, alpha);
                match radius {
                    Some(r) => scene.fill_rounded_rect(chip_o, chip_s, r, color),
                    None => scene.fill_rect(chip_o, chip_s, color),
                }
            }
            if let Some(r) = radius {
                let path = chip_outline(chip_s, r, CHIP_BORDER_W);
                let border = Brush::Solid(if selected { pal.line } else { pal.border });
                scene.stroke_path(chip_o, &path, CHIP_BORDER_W, &border);
            } else if selected {
                scene.fill_rect(chip_o, Size::new(chip.width, ACCENT_H), pal.line);
            }
            if self.show_index {
                let y = o.y + (h - chip.index_size.height) / 2.0;
                chip.index
                    .paint(Point::new(o.x + shift + chip.index_x, y), scene);
            }
            let y = o.y + (h - chip.label_size.height) / 2.0;
            chip.label
                .paint(Point::new(o.x + shift + chip.label_x, y), scene);
            if let Some(p) = chip.leading.as_mut() {
                p.paint_child(ctx, scene);
            }
            if let Some(p) = chip.status.as_mut() {
                p.paint_child(ctx, scene);
            }
            if chip.has_close {
                let lit = pressed == Some(Target::Close(i)) || self.hover == Some(Target::Close(i));
                let centre =
                    Point::new(o.x + shift + chip.close_x + CLOSE_SLOT / 2.0, o.y + h / 2.0);
                paint_close(scene, centre, if lit { pal.label } else { pal.muted });
            }
            if !detached && i + 1 < n {
                scene.fill_rect(
                    Point::new(chip_o.x + chip.width, o.y + DIVIDER_INSET_Y),
                    Size::new(DIVIDER_W, (h - 2.0 * DIVIDER_INSET_Y).max(0.0)),
                    pal.divider,
                );
            }
            if ring == Some(i) {
                let (path, width, color) = match radius {
                    Some(r) => (
                        chip_outline(chip_s, r, DETACHED_FOCUS_RING_W),
                        DETACHED_FOCUS_RING_W,
                        pal.line,
                    ),
                    None => {
                        let inset = FOCUS_RING_W / 2.0;
                        let rect = Rect::new(inset, inset, chip.width - inset, h - inset);
                        (rect.to_path(PATH_TOLERANCE), FOCUS_RING_W, pal.ring)
                    }
                };
                scene.stroke_path(chip_o, &path, width, &Brush::Solid(color));
            }
        }
        scene.pop_clip();

        if let Some(p) = self.leading_action.as_mut() {
            p.paint_child(ctx, scene);
        }
        if let Some(p) = self.trailing_action.as_mut() {
            p.paint_child(ctx, scene);
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if let InputEvent::Semantics(action) = event
            && ctx.semantics_slot().is_some()
        {
            return self.answer_semantics(ctx, action);
        }
        if matches!(event, InputEvent::Housekeeping)
            && let Some(i) = self.long_press.take_due()
            && i < self.chips.len()
            && let Some(cb) = self.on_long_press.as_mut()
        {
            // A long-press paint queued: the only place its callback runs.
            cb(ctx, i);
            ctx.request_redraw();
        }
        if event.is_broadcast() {
            for (pod, _) in self.pods_mut() {
                frust::authoring::route_event_single(pod, ctx, event);
            }
            return EventResult::Ignored;
        }
        if event.is_focus_routed() {
            let mut pods = self.pods_mut();
            frust::authoring::retire_stale_focus_links(pods.iter_mut().map(|(p, _)| &mut **p));
            if let Some((pod, _)) = pods.into_iter().find(|(p, _)| p.holds_live_focus()) {
                return pod.event_child(ctx, event);
            }
            return match event {
                InputEvent::Key(key) if ctx.has_focus() => self.key(ctx, key),
                _ => EventResult::Ignored,
            };
        }
        match event {
            InputEvent::Pointer(p) => self.pointer(ctx, p, event),
            InputEvent::Scroll { delta, .. } if self.overflow > 0.0 => {
                let dx = match delta {
                    ScrollDelta::Lines(x, _) => x * WHEEL_LINE_PX,
                    ScrollDelta::Pixels(x, _) => *x,
                };
                if dx == 0.0 {
                    return EventResult::Ignored;
                }
                self.pan_by(ctx, dx);
                EventResult::Handled
            }
            _ => self.route_to_pods(ctx, event),
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let origin = ctx.origin();
        let cursor = self.cursor_index();
        let mut cursor_node = None;
        ctx.push_container(
            Role::TabList,
            |_| {},
            |ctx| {
                if let Some(p) = &self.leading_action {
                    p.semantics_child(ctx);
                }
                for (i, chip) in self.chips.iter().enumerate() {
                    let name = if self.show_index {
                        format!("{} {}", i + 1, chip.text)
                    } else {
                        chip.text.clone()
                    };
                    let r = self.chip_rect(i);
                    let id = ctx.push_container(
                        Role::Tab,
                        |node| {
                            node.set_label(name.as_str());
                            node.set_selected(self.selected == Some(i));
                            node.set_bounds(frust::accesskit::Rect {
                                x0: origin.x + r.x0,
                                y0: origin.y + r.y0,
                                x1: origin.x + r.x1,
                                y1: origin.y + r.y1,
                            });
                            if self.on_select.is_some() {
                                node.add_action(Action::Click);
                            }
                            if chip.has_close {
                                node.add_action(Action::CustomAction);
                                node.set_custom_actions(vec![CustomAction {
                                    id: CLOSE_ACTION_ID,
                                    description: "Close".into(),
                                }]);
                            }
                        },
                        |ctx| {
                            for p in [&chip.leading, &chip.status].into_iter().flatten() {
                                p.semantics_child(ctx);
                            }
                        },
                    );
                    if cursor == Some(i) {
                        cursor_node = Some(id);
                    }
                }
                if let Some(p) = &self.trailing_action {
                    p.semantics_child(ctx);
                }
            },
        );
        let mut child_focused = false;
        self.visit_children(&mut |p| child_focused |= p.is_focused());
        if ctx.has_focus()
            && !child_focused
            && let Some(id) = cursor_node
        {
            ctx.set_focused(id);
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        if let Some(p) = &self.leading_action {
            visitor(p);
        }
        for chip in &self.chips {
            for p in [&chip.leading, &chip.status].into_iter().flatten() {
                visitor(p);
            }
        }
        if let Some(p) = &self.trailing_action {
            visitor(p);
        }
    }

    /// One Tab stop for the whole strip (see the module docs).
    fn is_focusable(&self) -> bool {
        !self.chips.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::SizedBox;
    use frust::authoring::text::TextContext;
    use frust::authoring::{ActionData, PointerButton};
    use frust_core::{DiscardScene, FrameTime, RenderRoot};
    use std::any::Any;

    #[derive(Default)]
    struct Log {
        selected: Vec<usize>,
        closed: Vec<usize>,
        added: u32,
        long: Vec<usize>,
        context: Vec<usize>,
    }

    #[derive(Default)]
    struct Recorder {
        rects: Vec<(Point, Size, Color)>,
        lines: Vec<(Point, Point, Color)>,
        rings: Vec<(Point, Color)>,
        glyphs: Vec<Color>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, o: Point, s: Size, c: Color) {
            self.rects.push((o, s, c));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn stroke_line(&mut self, p0: Point, p1: Point, _w: f64, c: Color) {
            self.lines.push((p0, p1, c));
        }
        fn stroke_path(&mut self, o: Point, _p: &kurbo::BezPath, _w: f64, b: &Brush) {
            if let Brush::Solid(c) = b {
                self.rings.push((o, *c));
            }
        }
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            if let Brush::Solid(c) = run.brush {
                self.glyphs.push(c);
            }
        }
    }

    impl Recorder {
        fn rects_in(&self, color: Color) -> Vec<(Point, Size)> {
            self.rects
                .iter()
                .filter(|(_, _, c)| *c == color)
                .map(|(o, s, _)| (*o, *s))
                .collect()
        }
    }

    fn labels(n: usize) -> Vec<TabChip<Log>> {
        (0..n).map(|i| tab_chip(format!("file{i}.rs"))).collect()
    }

    /// A strip over `n` chips logging selections and closes.
    fn strip(n: usize) -> TabChipsView<Log> {
        tab_chips(labels(n))
            .on_select(|s: &mut Log, i| s.selected.push(i))
            .on_close(|s: &mut Log, i| s.closed.push(i))
    }

    fn build(view: &TabChipsView<Log>) -> TabChipsWidget {
        let mut counter = 0u64;
        View::<Log>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn rebuild(
        next: &TabChipsView<Log>,
        prev: &TabChipsView<Log>,
        w: &mut TabChipsWidget,
    ) -> ChangeFlags {
        let mut counter = 0u64;
        View::<Log>::rebuild(next, prev, w, &mut BuildCtx::new(&mut counter))
    }

    fn layout_w(w: &mut TabChipsWidget, theme: Option<&Theme>, width: f64) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        w.layout(&mut lctx, &BoxConstraints::loose(Size::new(width, 200.0)))
    }

    fn paint(w: &mut TabChipsWidget, theme: Option<&Theme>) -> Recorder {
        let mut rec = Recorder::default();
        let mut ctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, w.size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, w.size),
        };
        w.paint(&mut ctx, &mut rec);
        rec
    }

    fn ptr(phase: PointerPhase, p: Point) -> InputEvent {
        InputEvent::Pointer(PointerEvent {
            phase,
            position: p,
            button: PointerButton::Primary,
        })
    }

    fn key(k: Key) -> InputEvent {
        InputEvent::Key(KeyEvent {
            key: k,
            modifiers: Modifiers::default(),
            repeat: false,
        })
    }

    fn dispatch(w: &mut TabChipsWidget, log: &mut Log, events: &[InputEvent]) {
        let size = w.size;
        let sa: &mut dyn Any = log;
        let mut ctx = EventCtx::new(sa, Point::ZERO, size);
        for e in events {
            w.event(&mut ctx, e);
        }
    }

    fn tap(w: &mut TabChipsWidget, log: &mut Log, p: Point) {
        dispatch(
            w,
            log,
            &[ptr(PointerPhase::Down, p), ptr(PointerPhase::Up, p)],
        );
    }

    /// A point on chip `i`'s label, in strip coordinates.
    fn on_label(w: &TabChipsWidget, i: usize) -> Point {
        Point::new(w.shift() + w.chips[i].label_x + 2.0, w.size.height / 2.0)
    }

    fn on_close(w: &TabChipsWidget, i: usize) -> Point {
        w.close_rect(i).center()
    }

    fn sized(width: f64, height: f64) -> impl View<Log> {
        SizedBox::<Log>(Some(width), Some(height))
    }

    #[test]
    fn parts_lay_out_as_index_leading_label_status_close() {
        let view = tab_chips(vec![
            tab_chip("main.rs")
                .leading(sized(12.0, 12.0))
                .status(sized(6.0, 6.0)),
        ])
        .show_index(true)
        .on_close(|_: &mut Log, _| {});
        let mut w = build(&view);
        let size = layout_w(&mut w, None, 800.0);
        assert_eq!(size.height, DEFAULT_HEIGHT);
        let c = &w.chips[0];
        let lead = c.leading.as_ref().unwrap().origin();
        let status = c.status.as_ref().unwrap().origin();
        assert_eq!(c.index_x, DEFAULT_PAD_X);
        assert_eq!(lead.x, c.index_x + c.index_size.width + PART_GAP);
        assert_eq!(c.label_x, lead.x + 12.0 + PART_GAP);
        assert_eq!(status.x, c.label_x + c.label_size.width + PART_GAP);
        assert_eq!(c.close_x, status.x + 6.0 + PART_GAP);
        assert_eq!(c.width, c.close_x + CLOSE_SLOT + DEFAULT_PAD_X);
        assert_eq!((lead.y, status.y), (14.0, 17.0), "slots centred vertically");
    }

    #[test]
    fn only_the_selected_chip_is_filled_with_a_top_accent_line() {
        let mut w = build(&strip(3).selected(Some(1)));
        layout_w(&mut w, None, 800.0);
        let rec = paint(&mut w, None);
        let c = &w.chips[1];
        let chip_o = Point::new(c.x, 0.0);
        assert_eq!(
            rec.rects_in(SELECTED_FILL),
            vec![(chip_o, Size::new(c.width, DEFAULT_HEIGHT))]
        );
        assert_eq!(
            rec.rects_in(ACCENT),
            vec![(chip_o, Size::new(c.width, ACCENT_H))],
            "the accent runs along the top edge, inside the chip"
        );
        assert!(
            rec.glyphs.contains(&LABEL_FG),
            "selected label in on_surface"
        );
        assert!(rec.glyphs.contains(&MUTED_FG), "the rest muted");
    }

    #[test]
    fn hairlines_separate_adjacent_chips_only() {
        let mut w = build(&strip(3));
        layout_w(&mut w, None, 800.0);
        let rec = paint(&mut w, None);
        let lines = rec.rects_in(DIVIDER);
        assert_eq!(lines.len(), 2, "n - 1 dividers");
        for (i, (o, s)) in lines.iter().enumerate() {
            assert_eq!(o.x, w.chips[i].x + w.chips[i].width);
            assert_eq!(o.x + DIVIDER_W, w.chips[i + 1].x);
            assert_eq!(s.width, DIVIDER_W);
            assert_eq!(
                (o.y, s.height),
                (DIVIDER_INSET_Y, DEFAULT_HEIGHT - 2.0 * DIVIDER_INSET_Y)
            );
        }
    }

    #[test]
    fn a_tap_selects_without_self_mutating() {
        let mut w = build(&strip(3).selected(Some(0)));
        layout_w(&mut w, None, 800.0);
        let mut log = Log::default();
        let p = on_label(&w, 2);
        tap(&mut w, &mut log, p);
        assert_eq!(log.selected, vec![2]);
        assert!(log.closed.is_empty());
        assert_eq!(w.selected, Some(0), "controlled");
    }

    #[test]
    fn a_close_press_fires_only_on_close_and_its_target_is_28px() {
        let mut w = build(&strip(3));
        layout_w(&mut w, None, 800.0);
        let r = w.close_rect(1);
        assert!(r.width() >= CLOSE_HIT && r.height() >= CLOSE_HIT, "{r:?}");
        assert!(w.chip_rect(1).contains(r.origin()), "inside the chip");
        let mut log = Log::default();
        let p = on_close(&w, 1);
        tap(&mut w, &mut log, p);
        assert_eq!(log.closed, vec![1]);
        assert!(log.selected.is_empty(), "never on_select");
        // A close press released off the mark fires nothing.
        let off = Point::new(r.x0 - 30.0, r.center().y);
        dispatch(
            &mut w,
            &mut log,
            &[ptr(PointerPhase::Down, p), ptr(PointerPhase::Up, off)],
        );
        assert_eq!((log.closed.len(), log.selected.len()), (1, 0));
    }

    #[test]
    fn closable_defaults_on_with_on_close_and_a_chip_can_opt_out() {
        let view = tab_chips(vec![tab_chip("a"), tab_chip("b").closable(false)])
            .on_close(|_: &mut Log, _| {});
        let mut w = build(&view);
        layout_w(&mut w, None, 800.0);
        assert!(w.chips[0].has_close && !w.chips[1].has_close);
        let mut plain = build(&tab_chips(labels(1)));
        layout_w(&mut plain, None, 800.0);
        assert!(!plain.chips[0].has_close, "no on_close, no close mark");
        let rec = paint(&mut w, None);
        assert_eq!(rec.lines.len(), 2, "one cross, two strokes");
    }

    #[test]
    fn the_leading_action_is_pinned_while_the_chips_pan() {
        let mut w = build(&strip(10).leading_action(sized(30.0, 20.0)));
        layout_w(&mut w, None, 240.0);
        assert!(w.overflow > 0.0);
        let pinned = Point::new(0.0, 10.0);
        assert_eq!(w.leading_action.as_ref().unwrap().origin(), pinned);
        assert_eq!(w.view_x, 30.0);
        let first = w.chips[0].x + w.shift();
        let wheel = InputEvent::Scroll {
            position: Point::new(100.0, 20.0),
            delta: ScrollDelta::Pixels(50.0, 0.0),
        };
        dispatch(&mut w, &mut Log::default(), &[wheel]);
        layout_w(&mut w, None, 240.0);
        assert_eq!(w.scroll_x, 50.0);
        assert_eq!(w.leading_action.as_ref().unwrap().origin(), pinned);
        assert_eq!(w.chips[0].x + w.shift(), first - 50.0, "chips moved");
        assert_eq!(
            w.target_at(Point::new(10.0, 20.0)),
            None,
            "no chip under it"
        );
    }

    #[test]
    fn the_trailing_action_follows_the_chips_then_pins_on_overflow() {
        let mut w = build(&strip(2).trailing_action(sized(24.0, 24.0)));
        let size = layout_w(&mut w, None, 800.0);
        assert_eq!(size.width, 800.0);
        let after_last = w.chips[1].x + w.chips[1].width;
        assert_eq!(w.trailing_action.as_ref().unwrap().origin().x, after_last);

        let mut w = build(&strip(10).trailing_action(sized(24.0, 24.0)));
        layout_w(&mut w, None, 300.0);
        assert!(w.overflow > 0.0);
        assert_eq!(w.trailing_action.as_ref().unwrap().origin().x, 300.0 - 24.0);
        assert_eq!(w.view_w, 300.0 - 24.0, "chips pan in front of it");
        w.set_scroll_x(f64::MAX);
        layout_w(&mut w, None, 300.0);
        assert_eq!(w.trailing_action.as_ref().unwrap().origin().x, 300.0 - 24.0);
        let last = w.chips.len() - 1;
        let right = w.shift() + w.chips[last].x + w.chips[last].width;
        assert!(
            (right - (300.0 - 24.0)).abs() < 1e-9,
            "panned fully to the end"
        );
    }

    #[test]
    fn a_trailing_button_tap_reaches_the_button_only() {
        fn logic(_: &mut Log) -> TabChipsView<Log> {
            strip(2).trailing_action(frust::button("+", |s: &mut Log| s.added += 1))
        }
        let mut root: RenderRoot<Log, TabChipsView<Log>> = RenderRoot::new();
        let mut state = Log::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(600.0, 100.0), &mut tcx as &mut dyn Any);
        let button = root
            .inspect()
            .into_iter()
            .find(|n| n.type_name.contains("Button"))
            .expect("the trailing button")
            .bounds;
        root.event(&mut state, &ptr(PointerPhase::Down, button.center()));
        root.event(&mut state, &ptr(PointerPhase::Up, button.center()));
        assert_eq!(state.added, 1);
        assert!(state.selected.is_empty() && state.closed.is_empty());
    }

    #[test]
    fn the_selected_chip_is_scrolled_into_view() {
        let prev = strip(10);
        let mut w = build(&prev);
        layout_w(&mut w, None, 300.0);
        assert_eq!(w.scroll_x, 0.0);
        let next = strip(10).selected(Some(9));
        assert!(rebuild(&next, &prev, &mut w).contains(ChangeFlags::LAYOUT));
        layout_w(&mut w, None, 300.0);
        let c = &w.chips[9];
        assert!(
            (c.x + c.width - (w.scroll_x + w.view_w)).abs() < 1e-9,
            "right edge shown"
        );
        let back = strip(10).selected(Some(0));
        rebuild(&back, &next, &mut w);
        layout_w(&mut w, None, 300.0);
        assert_eq!(w.scroll_x, 0.0, "left edge shown");

        // A strip built selected reveals its chip on the first layout.
        let mut fresh = build(&strip(10).selected(Some(9)));
        layout_w(&mut fresh, None, 300.0);
        assert_eq!(fresh.scroll_x, fresh.overflow);
    }

    #[test]
    fn a_drag_pans_and_never_selects() {
        let mut w = build(&strip(10));
        layout_w(&mut w, None, 300.0);
        let start = on_label(&w, 1);
        let mut log = Log::default();
        dispatch(
            &mut w,
            &mut log,
            &[
                ptr(PointerPhase::Down, start),
                ptr(PointerPhase::Move, start - Vec2::new(30.0, 0.0)),
                ptr(PointerPhase::Move, start - Vec2::new(80.0, 0.0)),
                ptr(PointerPhase::Up, start - Vec2::new(80.0, 0.0)),
            ],
        );
        assert_eq!(
            w.scroll_x, 50.0,
            "panned by the distance moved past the takeover"
        );
        assert!(log.selected.is_empty());
    }

    #[test]
    fn a_long_label_ellipsizes_at_the_max_chip_width() {
        let long = "a_very_long_file_name_that_cannot_fit.rs".repeat(4);
        let view = tab_chips(vec![tab_chip::<Log>(long), tab_chip("a.rs")]).max_chip_width(120.0);
        let mut w = build(&view);
        layout_w(&mut w, None, 800.0);
        let (wide, short) = (&w.chips[0], &w.chips[1]);
        assert!(wide.width <= 120.0 + 1e-6, "{}", wide.width);
        assert!(wide.label_size.width <= 120.0 - 2.0 * DEFAULT_PAD_X + 1e-3);
        assert!(
            (wide.label_size.height - short.label_size.height).abs() < 1e-6,
            "one line"
        );
    }

    #[test]
    fn hover_and_press_wash_the_chip_under_the_pointer() {
        fn logic(_: &mut Log) -> TabChipsView<Log> {
            strip(3)
        }
        let mut probe = build(&strip(3));
        layout_w(&mut probe, None, 600.0);
        let p = on_label(&probe, 1);
        let x1 = probe.chips[1].x;

        let mut root: RenderRoot<Log, TabChipsView<Log>> = RenderRoot::new();
        let mut state = Log::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(600.0, 100.0), &mut tcx as &mut dyn Any);
        root.paint(&mut DiscardScene, FrameTime::ZERO);
        root.event(&mut state, &ptr(PointerPhase::Move, p));
        let mut rec = Recorder::default();
        root.paint(&mut rec, FrameTime::ZERO);
        let hover = with_alpha(LABEL_FG, HOVER_WASH_ALPHA);
        assert_eq!(rec.rects_in(hover).len(), 1);
        assert_eq!(rec.rects_in(hover)[0].0.x, x1);

        let mut w = build(&strip(3));
        layout_w(&mut w, None, 600.0);
        dispatch(&mut w, &mut Log::default(), &[ptr(PointerPhase::Down, p)]);
        let rec = paint(&mut w, None);
        let press = rec.rects_in(with_alpha(LABEL_FG, PRESS_WASH_ALPHA));
        assert_eq!(press.len(), 1);
        assert_eq!(press[0].0.x, x1);
    }

    #[test]
    fn keyboard_moves_a_cursor_selects_and_closes() {
        fn logic(_: &mut Log) -> TabChipsView<Log> {
            strip(3)
        }
        let mut root: RenderRoot<Log, TabChipsView<Log>> = RenderRoot::new();
        let mut state = Log::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(600.0, 100.0), &mut tcx as &mut dyn Any);
        root.paint(&mut DiscardScene, FrameTime::ZERO);
        root.event(&mut state, &key(Key::Named(NamedKey::Enter)));
        assert!(state.selected.is_empty(), "no focus, no keys");

        root.event(&mut state, &key(Key::Named(NamedKey::Tab)));
        assert!(root.is_focus_active(), "one Tab stop");
        let mut rec = Recorder::default();
        root.paint(&mut rec, FrameTime::ZERO);
        assert_eq!(rec.rings.len(), 1, "a keyboard focus ring on the cursor");

        root.event(&mut state, &key(Key::Named(NamedKey::ArrowRight)));
        root.event(&mut state, &key(Key::Named(NamedKey::Enter)));
        root.event(&mut state, &key(Key::Character(" ".into())));
        assert_eq!(state.selected, vec![1, 1]);
        for _ in 0..5 {
            root.event(&mut state, &key(Key::Named(NamedKey::ArrowRight)));
        }
        root.event(&mut state, &key(Key::Named(NamedKey::Delete)));
        root.event(&mut state, &key(Key::Named(NamedKey::ArrowLeft)));
        root.event(&mut state, &key(Key::Named(NamedKey::Backspace)));
        assert_eq!(state.closed, vec![2, 1], "the cursor clamps at the end");
    }

    #[test]
    fn semantics_is_a_tablist_of_tabs_with_click_and_close() {
        fn logic(_: &mut Log) -> TabChipsView<Log> {
            tab_chips(vec![
                tab_chip("a"),
                tab_chip("b"),
                tab_chip("c").closable(false),
            ])
            .selected(Some(1))
            .show_index(true)
            .on_select(|s: &mut Log, i| s.selected.push(i))
            .on_close(|s: &mut Log, i| s.closed.push(i))
        }
        let mut root: RenderRoot<Log, TabChipsView<Log>> = RenderRoot::new();
        let mut state = Log::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(600.0, 100.0), &mut tcx as &mut dyn Any);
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
                .map(|(id, n)| (*id, n.clone()))
                .expect(label)
        };
        let (_, b) = tab("2 b");
        assert_eq!(b.is_selected(), Some(true));
        let (a_id, a) = tab("1 a");
        assert_eq!(a.is_selected(), Some(false));
        assert!(a.supports_action(Action::Click));
        let close: Vec<_> = a
            .custom_actions()
            .iter()
            .map(|c| c.description.to_string())
            .collect();
        assert_eq!(close, ["Close"]);
        let (c_id, c) = tab("3 c");
        assert!(
            !c.supports_action(Action::CustomAction),
            "an opted-out chip offers no close"
        );

        let close_a = Some(ActionData::CustomAction(CLOSE_ACTION_ID));
        let outcome = root.perform_accessibility_action_with_data(
            &mut state,
            a_id,
            Action::CustomAction,
            close_a,
        );
        assert!(outcome.handled);
        root.perform_accessibility_action(&mut state, c_id, Action::Click);
        assert_eq!(
            (state.closed.clone(), state.selected.clone()),
            (vec![0], vec![2])
        );
    }

    #[test]
    fn a_non_baseline_theme_recolours_the_fill_and_accent() {
        let accent = Color::from_rgb8(0x12, 0x34, 0x56);
        let fill = Color::from_rgb8(0x65, 0x43, 0x21);
        let mut theme = crate::baseline();
        for scheme in [&mut theme.light, &mut theme.dark] {
            scheme.primary = accent;
            scheme.surface_dim = fill;
        }
        let mut w = build(&strip(2).selected(Some(0)));
        layout_w(&mut w, Some(&theme), 800.0);
        let rec = paint(&mut w, Some(&theme));
        assert_eq!(rec.rects_in(fill).len(), 1);
        assert_eq!(rec.rects_in(accent).len(), 1);
        assert!(rec.rects_in(ACCENT).is_empty() && rec.rects_in(SELECTED_FILL).is_empty());
    }

    fn chip_rects(w: &TabChipsWidget) -> Vec<Rect> {
        (0..w.chips.len()).map(|i| w.chip_rect(i)).collect()
    }

    #[test]
    fn a_narrow_chip_is_widened_to_the_floor_with_its_label_centred() {
        let view = tab_chips(vec![tab_chip::<Log>("a"), tab_chip("b")]);
        let mut plain = build(&view);
        layout_w(&mut plain, None, 800.0);
        assert!(plain.chips[0].width < 44.0, "narrow without a floor");

        let view = tab_chips(vec![tab_chip::<Log>("a"), tab_chip("b")]).min_chip_width(44.0);
        let mut w = build(&view);
        layout_w(&mut w, None, 800.0);
        for c in &w.chips {
            assert_eq!(c.width, 44.0);
            let before = c.label_x - c.x;
            let after = c.x + c.width - (c.label_x + c.label_size.width);
            assert!((before - after).abs() < 1e-9, "{before} {after}");
        }
        assert_eq!(w.chips[1].x, 44.0 + DIVIDER_W);
        assert_eq!(w.content_w, 88.0 + DIVIDER_W);
    }

    #[test]
    fn a_chip_already_wider_than_the_floor_is_unchanged() {
        let mut plain = build(&strip(3));
        layout_w(&mut plain, None, 800.0);
        let mut w = build(&strip(3).min_chip_width(44.0));
        layout_w(&mut w, None, 800.0);
        assert_eq!(chip_rects(&w), chip_rects(&plain));
        for (a, b) in w.chips.iter().zip(&plain.chips) {
            assert_eq!((a.label_x, a.close_x), (b.label_x, b.close_x));
        }
    }

    #[test]
    fn a_widened_chip_centres_every_part_and_moves_its_targets() {
        let view = || {
            tab_chips(vec![
                tab_chip("a")
                    .leading(sized(12.0, 12.0))
                    .status(sized(6.0, 6.0)),
            ])
            .show_index(true)
            .on_select(|s: &mut Log, i| s.selected.push(i))
            .on_close(|s: &mut Log, i| s.closed.push(i))
        };
        let mut plain = build(&view());
        layout_w(&mut plain, None, 800.0);
        let mut w = build(&view().min_chip_width(160.0));
        layout_w(&mut w, None, 800.0);
        let (p, c) = (&plain.chips[0], &w.chips[0]);
        assert_eq!(c.width, 160.0);
        let inset = (160.0 - p.width) / 2.0;
        assert!(inset > 0.0);
        let origin_x = |pod: &Option<ChildPod>| pod.as_ref().unwrap().origin().x;
        for (moved, from) in [
            (c.index_x, p.index_x),
            (c.label_x, p.label_x),
            (c.close_x, p.close_x),
            (origin_x(&c.leading), origin_x(&p.leading)),
            (origin_x(&c.status), origin_x(&p.status)),
        ] {
            assert!((moved - from - inset).abs() < 1e-9, "{moved} {from}");
        }
        let shift = w.close_rect(0).center().x - plain.close_rect(0).center().x;
        assert!((shift - inset).abs() < 1e-9, "the close target follows");

        // The added width selects; the moved close mark still closes.
        let mut log = Log::default();
        tap(&mut w, &mut log, Point::new(1.0, 20.0));
        tap(&mut w, &mut log, Point::new(159.0, 20.0));
        assert_eq!(log.selected, vec![0, 0]);
        let close = on_close(&w, 0);
        tap(&mut w, &mut log, close);
        assert_eq!(log.closed, vec![0]);
    }

    #[test]
    fn the_max_chip_width_wins_over_a_larger_floor() {
        let view = tab_chips(vec![tab_chip::<Log>("a")])
            .min_chip_width(120.0)
            .max_chip_width(60.0);
        let mut w = build(&view);
        layout_w(&mut w, None, 800.0);
        assert_eq!(w.chips[0].width, 60.0);
    }

    #[test]
    fn a_non_finite_or_negative_floor_counts_as_zero() {
        let mut plain = build(&strip(2));
        layout_w(&mut plain, None, 800.0);
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -10.0] {
            let view = strip(2).min_chip_width(bad);
            assert_eq!(view.min_chip_width, 0.0, "{bad}");
            let mut w = build(&view);
            layout_w(&mut w, None, 800.0);
            assert_eq!(chip_rects(&w), chip_rects(&plain));
        }
    }

    #[test]
    fn a_floor_change_relayouts_and_a_tone_change_repaints() {
        let prev = strip(2);
        let mut w = build(&prev);
        let floored = strip(2).min_chip_width(160.0);
        assert!(rebuild(&floored, &prev, &mut w).contains(ChangeFlags::LAYOUT));
        layout_w(&mut w, None, 800.0);
        assert_eq!(w.chips[0].width, 160.0);

        let neutral = strip(2)
            .min_chip_width(160.0)
            .selection_tone(SelectionTone::Neutral);
        assert_eq!(rebuild(&neutral, &floored, &mut w), ChangeFlags::PAINT);
        assert_eq!(w.selection_tone, SelectionTone::Neutral);
    }

    /// The top line and focus ring colours a focused, selected strip paints
    /// under the neutral tone and `theme`, plus its text colours.
    fn neutral_marks(theme: Theme) -> (Vec<Color>, Vec<Color>, Vec<Color>) {
        fn logic(_: &mut Log) -> TabChipsView<Log> {
            strip(2)
                .selected(Some(0))
                .selection_tone(SelectionTone::Neutral)
        }
        let mut root: RenderRoot<Log, TabChipsView<Log>> = RenderRoot::new();
        root.set_theme(Box::new(theme));
        let mut state = Log::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(600.0, 100.0), &mut tcx as &mut dyn Any);
        root.paint(&mut DiscardScene, FrameTime::ZERO);
        root.event(&mut state, &key(Key::Named(NamedKey::Tab)));
        let mut rec = Recorder::default();
        root.paint(&mut rec, FrameTime::ZERO);
        let lines = rec
            .rects
            .iter()
            .filter(|(_, s, _)| s.height == ACCENT_H)
            .map(|(_, _, c)| *c)
            .collect();
        let rings = rec.rings.iter().map(|(_, c)| *c).collect();
        (lines, rings, rec.glyphs)
    }

    #[test]
    fn the_neutral_tone_marks_the_selection_with_foreground_roles() {
        let mut other = crate::baseline();
        for scheme in [&mut other.light, &mut other.dark] {
            scheme.primary = Color::from_rgb8(0x12, 0x34, 0x56);
            scheme.on_surface = Color::from_rgb8(0x21, 0x43, 0x65);
            scheme.outline = Color::from_rgb8(0x65, 0x43, 0x21);
        }
        for theme in [crate::baseline(), other] {
            let s = theme.scheme();
            let (on_surface, outline) = (s.on_surface, s.outline);
            let (lines, rings, glyphs) = neutral_marks(theme);
            assert_eq!(lines, vec![on_surface]);
            assert_eq!(rings, vec![outline]);
            assert!(glyphs.contains(&on_surface), "selected label");
        }

        // Unthemed, the fallback roles are used.
        let view = strip(2)
            .selected(Some(0))
            .selection_tone(SelectionTone::Neutral);
        let mut w = build(&view);
        layout_w(&mut w, None, 800.0);
        let rec = paint(&mut w, None);
        assert!(rec.rects_in(ACCENT).is_empty());
        assert!(
            rec.rects_in(LABEL_FG)
                .iter()
                .any(|(_, s)| s.height == ACCENT_H)
        );
    }

    #[test]
    fn rebuild_adds_and_removes_tabs_with_their_slots() {
        let with_status = |n: usize| {
            tab_chips(
                (0..n)
                    .map(|i| tab_chip(format!("t{i}")).status(sized(6.0, 6.0)))
                    .collect(),
            )
            .on_select(|_: &mut Log, _| {})
        };
        let three = with_status(3);
        let mut w = build(&three);
        layout_w(&mut w, None, 800.0);
        let width3 = w.content_w;

        let five = with_status(5);
        assert!(rebuild(&five, &three, &mut w).contains(ChangeFlags::LAYOUT));
        layout_w(&mut w, None, 800.0);
        assert_eq!(w.chips.len(), 5);
        assert!(w.chips.iter().all(|c| c.status.is_some()));
        assert!(w.content_w > width3);
        assert!(w.chips[4].x > w.chips[3].x);

        let two = with_status(2).selected(Some(4));
        rebuild(&two, &five, &mut w);
        layout_w(&mut w, None, 800.0);
        assert_eq!(w.chips.len(), 2);
        assert!(w.content_w < width3);
        assert_eq!(
            w.cursor_index(),
            Some(0),
            "an out-of-range selection is ignored"
        );
        let rec = paint(&mut w, None);
        assert!(
            rec.rects_in(SELECTED_FILL).is_empty(),
            "and selects nothing"
        );

        let renamed = tab_chips(vec![tab_chip::<Log>("x"), tab_chip("t1")]);
        assert!(rebuild(&renamed, &two, &mut w).contains(ChangeFlags::LAYOUT));
        assert!(
            w.chips.iter().all(|c| c.status.is_none()),
            "dropped slots torn down"
        );
        assert_eq!(w.chips[0].text, "x");
    }

    #[test]
    fn pans_selection_and_tab_changes_stay_laid_out_under_skipping() {
        #[derive(Default)]
        struct Tabs {
            n: usize,
            selected: Option<usize>,
        }
        fn logic(s: &mut Tabs) -> TabChipsView<Tabs> {
            let tabs = (0..s.n)
                .map(|i| {
                    tab_chip(format!("t{i}.rs")).status(SizedBox::<Tabs>(Some(6.0), Some(6.0)))
                })
                .collect();
            tab_chips(tabs)
                .selected(s.selected)
                .on_select(|s: &mut Tabs, i| s.selected = Some(i))
                .trailing_action(SizedBox::<Tabs>(Some(24.0), Some(24.0)))
        }
        let mut root: RenderRoot<Tabs, TabChipsView<Tabs>> = RenderRoot::new();
        root.set_layout_audit(true);
        let mut state = Tabs {
            n: 8,
            selected: None,
        };
        let mut tcx = TextContext::new();
        let mut frame = |root: &mut RenderRoot<Tabs, _>, state: &mut Tabs| {
            root.rebuild(&mut logic, state);
            root.layout_with_text(Size::new(300.0, 100.0), &mut tcx as &mut dyn Any);
            root.paint(&mut DiscardScene, FrameTime::ZERO);
        };
        frame(&mut root, &mut state);
        root.event(
            &mut state,
            &InputEvent::Scroll {
                position: Point::new(100.0, 20.0),
                delta: ScrollDelta::Pixels(60.0, 0.0),
            },
        );
        frame(&mut root, &mut state);
        root.event(
            &mut state,
            &ptr(PointerPhase::Down, Point::new(150.0, 20.0)),
        );
        root.event(&mut state, &ptr(PointerPhase::Up, Point::new(150.0, 20.0)));
        assert!(state.selected.is_some(), "the tap selected a chip");
        frame(&mut root, &mut state);
        state.selected = Some(7);
        frame(&mut root, &mut state);
        root.event(&mut state, &key(Key::Named(NamedKey::Tab)));
        root.event(&mut state, &key(Key::Named(NamedKey::ArrowLeft)));
        frame(&mut root, &mut state);
        state.n = 3;
        frame(&mut root, &mut state);
        state.n = 12;
        frame(&mut root, &mut state);
        assert_eq!(root.layout_audit_mismatches(), 0);
    }

    // ---- Long-press and secondary tap ----------------------------------

    fn ft_ms(ms: f64) -> FrameTime {
        FrameTime::from_nanos((ms * 1_000_000.0) as u64)
    }

    /// A strip over `n` chips with every handler logging.
    fn menu_strip(n: usize) -> TabChipsView<Log> {
        strip(n)
            .on_long_press(|s: &mut Log, i| s.long.push(i))
            .on_secondary_tap(|s: &mut Log, i, _| s.context.push(i))
    }

    /// Paint at `ms` on both clocks, returning whether a frame was asked for.
    fn paint_at(w: &mut TabChipsWidget, ms: f64) -> bool {
        let mut ctx = PaintCtx::for_test(Point::ZERO, w.size, ft_ms(ms));
        w.paint(&mut ctx, &mut DiscardScene);
        ctx.needs_frame()
    }

    /// One frame: paint at `ms`, then the `Housekeeping` pass.
    fn tick(w: &mut TabChipsWidget, log: &mut Log, ms: f64) -> bool {
        let again = paint_at(w, ms);
        dispatch(w, log, &[InputEvent::Housekeeping]);
        again
    }

    fn button(phase: PointerPhase, p: Point, button: PointerButton) -> InputEvent {
        InputEvent::Pointer(PointerEvent {
            phase,
            position: p,
            button,
        })
    }

    fn send(w: &mut TabChipsWidget, log: &mut Log, e: &InputEvent) -> EventResult {
        let size = w.size;
        let sa: &mut dyn Any = log;
        let mut ctx = EventCtx::new(sa, Point::ZERO, size);
        w.event(&mut ctx, e)
    }

    #[test]
    fn a_held_chip_fires_on_long_press_once_and_its_release_nothing_else() {
        fn logic(_: &mut Log) -> TabChipsView<Log> {
            menu_strip(3)
        }
        let mut probe = build(&menu_strip(3));
        layout_w(&mut probe, None, 600.0);
        let p = on_label(&probe, 2);

        let mut root: RenderRoot<Log, TabChipsView<Log>> = RenderRoot::new();
        let mut state = Log::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(600.0, 100.0), &mut tcx as &mut dyn Any);
        root.paint(&mut DiscardScene, FrameTime::ZERO);
        root.event(&mut state, &ptr(PointerPhase::Down, p));
        for ms in [100.0, 499.0] {
            let outcome = root.paint(&mut DiscardScene, ft_ms(ms));
            assert!(outcome.needs_frame, "a timed press keeps frames coming");
            root.event(&mut state, &InputEvent::Housekeeping);
            assert!(state.long.is_empty(), "not yet at {ms} ms");
        }
        root.paint(&mut DiscardScene, ft_ms(500.0));
        assert!(state.long.is_empty(), "paint only queues it");
        root.event(&mut state, &InputEvent::Housekeeping);
        assert_eq!(state.long, vec![2]);
        root.paint(&mut DiscardScene, ft_ms(700.0));
        root.event(&mut state, &InputEvent::Housekeeping);
        root.event(&mut state, &ptr(PointerPhase::Up, p));
        root.event(&mut state, &InputEvent::Housekeeping);
        assert_eq!(state.long, vec![2], "once");
        assert!(state.selected.is_empty() && state.closed.is_empty());
        assert!(state.context.is_empty());
    }

    #[test]
    fn a_release_before_the_threshold_selects_and_fires_no_long_press() {
        let mut w = build(&menu_strip(3));
        layout_w(&mut w, None, 600.0);
        let mut log = Log::default();
        let p = on_label(&w, 1);
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Down, p)]);
        tick(&mut w, &mut log, 499.0);
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Up, p)]);
        assert!(!tick(&mut w, &mut log, 1000.0), "a released strip rests");
        assert_eq!(log.selected, vec![1]);
        assert!(log.long.is_empty());
    }

    #[test]
    fn a_drag_past_the_slop_before_the_threshold_pans_and_fires_no_long_press() {
        let mut w = build(&menu_strip(10));
        layout_w(&mut w, None, 300.0);
        let start = on_label(&w, 1);
        let mut log = Log::default();
        dispatch(
            &mut w,
            &mut log,
            &[
                ptr(PointerPhase::Down, start),
                ptr(PointerPhase::Move, start - Vec2::new(30.0, 0.0)),
                ptr(PointerPhase::Move, start - Vec2::new(80.0, 0.0)),
            ],
        );
        assert!(!tick(&mut w, &mut log, 600.0), "the timer stopped");
        dispatch(
            &mut w,
            &mut log,
            &[ptr(PointerPhase::Up, start - Vec2::new(80.0, 0.0))],
        );
        assert_eq!(w.scroll_x, 50.0, "panned as before");
        assert!(log.long.is_empty() && log.selected.is_empty());
    }

    #[test]
    fn a_fired_long_press_starts_no_pan() {
        let mut w = build(&menu_strip(10));
        layout_w(&mut w, None, 300.0);
        let start = on_label(&w, 1);
        let mut log = Log::default();
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Down, start)]);
        tick(&mut w, &mut log, 500.0);
        assert_eq!(log.long, vec![1]);
        let rec = paint(&mut w, None);
        assert!(
            rec.rects_in(with_alpha(LABEL_FG, PRESS_WASH_ALPHA))
                .is_empty(),
            "the press wash goes once it fires"
        );
        dispatch(
            &mut w,
            &mut log,
            &[
                ptr(PointerPhase::Move, start - Vec2::new(80.0, 0.0)),
                ptr(PointerPhase::Up, start - Vec2::new(80.0, 0.0)),
            ],
        );
        assert_eq!(w.scroll_x, 0.0);
        assert!(log.selected.is_empty());
        // The next press is a plain tap again.
        tap(&mut w, &mut log, start);
        assert_eq!((log.selected.clone(), log.long.len()), (vec![1], 1));
    }

    #[test]
    fn a_held_close_mark_fires_no_long_press() {
        let mut w = build(&menu_strip(3));
        layout_w(&mut w, None, 600.0);
        let mut log = Log::default();
        let p = on_close(&w, 0);
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Down, p)]);
        assert!(!paint_at(&mut w, 0.0), "a close press is not timed");
        tick(&mut w, &mut log, 800.0);
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Up, p)]);
        assert!(log.long.is_empty());
        assert_eq!(log.closed, vec![0], "the close tap still closes");
    }

    #[test]
    fn a_cancel_after_the_threshold_drops_the_queued_long_press() {
        let mut w = build(&menu_strip(3));
        layout_w(&mut w, None, 600.0);
        let mut log = Log::default();
        let p = on_label(&w, 0);
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Down, p)]);
        paint_at(&mut w, 500.0);
        dispatch(
            &mut w,
            &mut log,
            &[ptr(PointerPhase::Cancel, p), InputEvent::Housekeeping],
        );
        assert!(log.long.is_empty() && log.selected.is_empty());
    }

    /// Arm a long-press on chip 2 of a three-chip strip and let paint queue it;
    /// `up` also sends the `Up`, parking the press as released.
    fn queued_on_chip_two(up: bool) -> (TabChipsWidget, Log, TabChipsView<Log>) {
        let view = menu_strip(3);
        let mut w = build(&view);
        layout_w(&mut w, None, 600.0);
        let mut log = Log::default();
        let p = on_label(&w, 2);
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Down, p)]);
        paint_at(&mut w, 500.0);
        if up {
            dispatch(&mut w, &mut log, &[ptr(PointerPhase::Up, p)]);
        }
        (w, log, view)
    }

    #[test]
    fn a_queued_long_press_is_dropped_when_a_chip_is_removed_before_delivery() {
        let (mut w, mut log, view) = queued_on_chip_two(false);
        rebuild(&menu_strip(2), &view, &mut w);
        dispatch(&mut w, &mut log, &[InputEvent::Housekeeping]);
        assert!(log.long.is_empty());
    }

    #[test]
    fn a_released_long_press_is_dropped_when_a_chip_is_removed_before_delivery() {
        let (mut w, mut log, view) = queued_on_chip_two(true);
        rebuild(&menu_strip(2), &view, &mut w);
        dispatch(&mut w, &mut log, &[InputEvent::Housekeeping]);
        assert!(log.long.is_empty());
    }

    #[test]
    fn a_queued_long_press_is_dropped_when_a_chip_is_relabelled_before_delivery() {
        for up in [false, true] {
            let (mut w, mut log, view) = queued_on_chip_two(up);
            let relabelled = tab_chips(vec![tab_chip("a"), tab_chip("b"), tab_chip("other")])
                .on_select(|s: &mut Log, i| s.selected.push(i))
                .on_long_press(|s: &mut Log, i| s.long.push(i));
            rebuild(&relabelled, &view, &mut w);
            dispatch(&mut w, &mut log, &[InputEvent::Housekeeping]);
            assert!(log.long.is_empty(), "up = {up}");
        }
    }

    #[test]
    fn a_secondary_click_on_a_chip_fires_on_secondary_tap_and_selects_nothing() {
        let mut w = build(&menu_strip(3));
        layout_w(&mut w, None, 600.0);
        let mut log = Log::default();
        for (p, i) in [(on_label(&w, 1), 1), (on_close(&w, 2), 2)] {
            let down = send(
                &mut w,
                &mut log,
                &button(PointerPhase::Down, p, PointerButton::Secondary),
            );
            assert_eq!(down, EventResult::Handled);
            assert!(w.gesture.is_none(), "no press and no capture");
            send(
                &mut w,
                &mut log,
                &button(PointerPhase::Up, p, PointerButton::Secondary),
            );
            assert_eq!(log.context.last(), Some(&i));
        }
        assert_eq!(log.context, vec![1, 2]);
        assert!(log.selected.is_empty() && log.closed.is_empty() && log.long.is_empty());
    }

    #[test]
    fn a_secondary_up_on_another_chip_fires_nothing() {
        let mut w = build(&menu_strip(3));
        layout_w(&mut w, None, 600.0);
        let mut log = Log::default();
        let (a, b) = (on_label(&w, 0), on_label(&w, 2));
        send(
            &mut w,
            &mut log,
            &button(PointerPhase::Down, a, PointerButton::Secondary),
        );
        send(
            &mut w,
            &mut log,
            &button(PointerPhase::Up, b, PointerButton::Secondary),
        );
        assert!(log.context.is_empty() && log.selected.is_empty());
    }

    /// The chips secondary-tapped on each of two stacked strips.
    #[derive(Default)]
    struct StripPair {
        a: Vec<usize>,
        b: Vec<usize>,
    }

    /// Strip `a` over strip `b` in a `Column`, three chips each, each logging
    /// its own secondary taps.
    fn strip_pair(_: &mut StripPair) -> frust::FlexView<StripPair> {
        let strip = |second: bool| {
            tab_chips((0..3).map(|i| tab_chip(format!("file{i}.rs"))).collect()).on_secondary_tap(
                move |s: &mut StripPair, i, _| {
                    let log = if second { &mut s.b } else { &mut s.a };
                    log.push(i);
                },
            )
        };
        frust::Column((strip(false), strip(true)))
    }

    /// What a secondary tap on a chip of a strip below another reported.
    #[derive(Default)]
    struct DetailLog {
        taps: Vec<(usize, SecondaryTapDetails)>,
    }

    fn detail_strips(_: &mut DetailLog) -> frust::FlexView<DetailLog> {
        let strip = || {
            tab_chips((0..3).map(|i| tab_chip(format!("file{i}.rs"))).collect())
                .on_secondary_tap(|s: &mut DetailLog, i, d| s.taps.push((i, d)))
        };
        frust::Column((strip(), strip()))
    }

    #[test]
    fn a_secondary_tap_reports_the_strip_local_up_position_and_modifiers() {
        let mut probe = build(&menu_strip(3));
        layout_w(&mut probe, None, 600.0);
        let local = on_label(&probe, 1);
        let at = local + Vec2::new(0.0, probe.size.height);
        let mut root: RenderRoot<DetailLog, frust::FlexView<DetailLog>> = RenderRoot::new();
        let mut state = DetailLog::default();
        root.rebuild(&mut detail_strips, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(600.0, 200.0), &mut tcx as &mut dyn Any);
        root.event(
            &mut state,
            &button(PointerPhase::Down, at, PointerButton::Secondary),
        );
        root.set_modifiers(Modifiers::CTRL);
        root.event(
            &mut state,
            &button(PointerPhase::Up, at, PointerButton::Secondary),
        );
        assert_eq!(state.taps.len(), 1);
        let (i, d) = &state.taps[0];
        assert_eq!(*i, 1);
        assert_eq!(d.local_position, local, "relative to the second strip");
        assert_eq!(d.modifiers, Modifiers::CTRL);
    }

    #[test]
    fn a_secondary_press_released_on_the_other_strip_fires_neither() {
        let mut probe = build(&menu_strip(3));
        layout_w(&mut probe, None, 600.0);
        let a = on_label(&probe, 0);
        let b = a + Vec2::new(0.0, probe.size.height);
        let mut root: RenderRoot<StripPair, frust::FlexView<StripPair>> = RenderRoot::new();
        let mut state = StripPair::default();
        root.rebuild(&mut strip_pair, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(600.0, 200.0), &mut tcx as &mut dyn Any);
        // Routed: the uncaptured `Up` reaches only the strip under it, so the
        // first press leaves strip a's record behind.
        for (phase, at) in [
            (PointerPhase::Down, a),
            (PointerPhase::Up, b),
            (PointerPhase::Down, b),
            (PointerPhase::Up, a),
        ] {
            root.event(&mut state, &button(phase, at, PointerButton::Secondary));
        }
        assert!(
            state.a.is_empty() && state.b.is_empty(),
            "each press ended on the other strip: {:?} {:?}",
            state.a,
            state.b
        );
        // A plain right-click on either strip's chip still fires that strip, once.
        for at in [a, b] {
            for phase in [PointerPhase::Down, PointerPhase::Up] {
                root.event(&mut state, &button(phase, at, PointerButton::Secondary));
            }
        }
        assert_eq!((state.a.clone(), state.b.clone()), (vec![0], vec![0]));
    }

    #[test]
    fn without_the_handlers_a_secondary_press_is_ignored_and_a_hold_untimed() {
        let mut w = build(&strip(3));
        layout_w(&mut w, None, 600.0);
        let mut log = Log::default();
        let p = on_label(&w, 1);
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            let r = send(
                &mut w,
                &mut log,
                &button(phase, p, PointerButton::Secondary),
            );
            assert_eq!(r, EventResult::Ignored);
        }
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Down, p)]);
        assert!(!tick(&mut w, &mut log, 1000.0), "no timer, no frames");
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Up, p)]);
        assert_eq!(log.selected, vec![1], "the slow tap still selects");
        assert!(log.long.is_empty() && log.context.is_empty());
    }

    fn relabelled(chip: usize) -> TabChipsView<Log> {
        let tabs = (0..3)
            .map(|i| {
                tab_chip(if i == chip {
                    "other"
                } else {
                    ["a", "b", "c"][i]
                })
            })
            .collect::<Vec<_>>();
        tab_chips(tabs)
            .on_select(|s: &mut Log, i| s.selected.push(i))
            .on_long_press(|s: &mut Log, i| s.long.push(i))
            .on_secondary_tap(|s: &mut Log, i, _| s.context.push(i))
    }

    fn base3() -> TabChipsView<Log> {
        tab_chips(vec![tab_chip("a"), tab_chip("b"), tab_chip("c")])
            .on_select(|s: &mut Log, i| s.selected.push(i))
            .on_long_press(|s: &mut Log, i| s.long.push(i))
            .on_secondary_tap(|s: &mut Log, i, _| s.context.push(i))
    }

    #[test]
    fn a_relabel_after_a_delivered_long_press_leaves_its_up_selecting_nothing() {
        let view = base3();
        let mut w = build(&view);
        layout_w(&mut w, None, 600.0);
        let mut log = Log::default();
        let p = on_label(&w, 2);
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Down, p)]);
        tick(&mut w, &mut log, 500.0);
        assert_eq!(log.long, vec![2]);
        rebuild(&relabelled(2), &view, &mut w);
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Up, p)]);
        dispatch(&mut w, &mut log, &[InputEvent::Housekeeping]);
        assert!(log.selected.is_empty(), "the Up selects nothing");
        assert_eq!(log.long, vec![2], "fired exactly once");
    }

    #[test]
    fn a_relabel_of_another_chip_leaves_a_press_and_a_tap_alone() {
        let view = base3();
        let mut w = build(&view);
        layout_w(&mut w, None, 600.0);
        let mut log = Log::default();
        let p = on_label(&w, 2);
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Down, p)]);
        rebuild(&relabelled(0), &view, &mut w);
        tick(&mut w, &mut log, 500.0);
        assert_eq!(log.long, vec![2], "chip 2's long-press still delivers");
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Up, p)]);
        assert!(log.selected.is_empty());

        let mut w = build(&view);
        layout_w(&mut w, None, 600.0);
        let mut log = Log::default();
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Down, p)]);
        rebuild(&relabelled(0), &view, &mut w);
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Up, p)]);
        assert_eq!(log.selected, vec![2], "the tap still selects");
    }

    #[test]
    fn a_queued_long_press_relabelled_before_delivery_neither_fires_nor_selects() {
        let view = base3();
        let mut w = build(&view);
        layout_w(&mut w, None, 600.0);
        let mut log = Log::default();
        let p = on_label(&w, 2);
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Down, p)]);
        paint_at(&mut w, 500.0);
        rebuild(&relabelled(2), &view, &mut w);
        dispatch(&mut w, &mut log, &[InputEvent::Housekeeping]);
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Up, p)]);
        dispatch(&mut w, &mut log, &[InputEvent::Housekeeping]);
        assert!(log.long.is_empty() && log.selected.is_empty());
    }

    #[test]
    fn a_secondary_press_survives_a_relabel_of_another_chip() {
        let view = base3();
        let mut w = build(&view);
        layout_w(&mut w, None, 600.0);
        let mut log = Log::default();
        let p = on_label(&w, 2);
        send(
            &mut w,
            &mut log,
            &button(PointerPhase::Down, p, PointerButton::Secondary),
        );
        rebuild(&relabelled(0), &view, &mut w);
        send(
            &mut w,
            &mut log,
            &button(PointerPhase::Up, p, PointerButton::Secondary),
        );
        assert_eq!(log.context, vec![2]);
    }

    #[test]
    fn a_chorded_secondary_click_cancels_a_held_chip_press() {
        fn logic(_: &mut Log) -> TabChipsView<Log> {
            menu_strip(3).on_select(|s: &mut Log, i| s.selected.push(i))
        }
        let mut probe = build(&menu_strip(3));
        layout_w(&mut probe, None, 600.0);
        let p = on_label(&probe, 1);
        let mut root: RenderRoot<Log, TabChipsView<Log>> = RenderRoot::new();
        let mut state = Log::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(600.0, 100.0), &mut tcx as &mut dyn Any);
        for (phase, b) in [
            (PointerPhase::Down, PointerButton::Primary),
            (PointerPhase::Down, PointerButton::Secondary),
            (PointerPhase::Up, PointerButton::Secondary),
            (PointerPhase::Up, PointerButton::Primary),
        ] {
            root.event(&mut state, &button(phase, p, b));
            root.event(&mut state, &InputEvent::Housekeeping);
        }
        assert!(state.selected.is_empty(), "the primary press was cancelled");
        assert!(state.context.is_empty(), "and no secondary tap fires");
        root.event(&mut state, &ptr(PointerPhase::Down, p));
        root.event(&mut state, &ptr(PointerPhase::Up, p));
        assert_eq!(state.selected, vec![1], "the strip is usable afterwards");
    }

    #[test]
    fn a_relabel_of_the_pressed_chip_leaves_its_up_selecting_nothing() {
        let view = base3();
        let mut w = build(&view);
        layout_w(&mut w, None, 600.0);
        let mut log = Log::default();
        let p = on_label(&w, 2);
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Down, p)]);
        rebuild(&relabelled(2), &view, &mut w);
        assert!(w.gesture.is_none());
        dispatch(&mut w, &mut log, &[ptr(PointerPhase::Up, p)]);
        assert!(log.selected.is_empty());
    }

    // ---- Detached style -------------------------------------------------

    /// Records the shapes a detached strip paints, which [`Recorder`] drops.
    #[derive(Default)]
    struct Shapes {
        rects: Vec<(Point, Size, Color)>,
        rounded: Vec<(Point, Size, f64, Color)>,
        strokes: Vec<(Point, BezPath, f64, Color)>,
    }

    impl PaintScene for Shapes {
        fn fill_rect(&mut self, o: Point, s: Size, c: Color) {
            self.rects.push((o, s, c));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, o: Point, s: Size, radius: f64, c: Color) {
            self.rounded.push((o, s, radius, c));
        }
        fn stroke_path(&mut self, o: Point, p: &BezPath, width: f64, b: &Brush) {
            if let Brush::Solid(c) = b {
                self.strokes.push((o, p.clone(), width, *c));
            }
        }
    }

    fn shapes(w: &mut TabChipsWidget, theme: Option<&Theme>) -> Shapes {
        let mut rec = Shapes::default();
        let mut ctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, w.size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, w.size),
        };
        w.paint(&mut ctx, &mut rec);
        rec
    }

    fn detached(n: usize) -> TabChipsView<Log> {
        strip(n).style(TabChipStyle::Detached)
    }

    /// The border every detached chip should stroke, in chip order: `selected`'s
    /// in `marked`, the others' in `resting`.
    fn borders(
        w: &TabChipsWidget,
        radius: f64,
        selected: usize,
        marked: Color,
        resting: Color,
    ) -> Vec<(Point, BezPath, f64, Color)> {
        (0..w.chips.len())
            .map(|i| {
                let r = w.chip_rect(i);
                let path =
                    RoundedRect::new(0.5, 0.5, r.width() - 0.5, r.height() - 0.5, radius - 0.5)
                        .to_path(PATH_TOLERANCE);
                let color = if i == selected { marked } else { resting };
                (r.origin(), path, 1.0, color)
            })
            .collect()
    }

    #[test]
    fn detached_chips_are_a_gap_apart_with_no_divider() {
        let mut w = build(&detached(3));
        layout_w(&mut w, None, 800.0);
        for pair in w.chips.windows(2) {
            assert_eq!(pair[1].x, pair[0].x + pair[0].width + DETACHED_GAP);
        }
        let widths: f64 = w.chips.iter().map(|c| c.width).sum();
        assert!((w.content_w - (widths + 2.0 * DETACHED_GAP)).abs() < 1e-9);
        assert!(shapes(&mut w, None).rects.is_empty(), "no divider rect");
    }

    #[test]
    fn a_detached_chip_is_bordered_and_the_selected_one_washed_with_no_top_line() {
        for (tone, line) in [
            (SelectionTone::Accent, ACCENT),
            (SelectionTone::Neutral, LABEL_FG),
        ] {
            let mut w = build(&detached(3).selected(Some(1)).selection_tone(tone));
            layout_w(&mut w, None, 800.0);
            let rec = shapes(&mut w, None);
            assert_eq!(
                rec.strokes,
                borders(&w, CHIP_RADIUS_FALLBACK, 1, line, NEUTRAL_RING),
                "{tone:?}"
            );
            let r = w.chip_rect(1);
            let fill = with_alpha(LABEL_FG, 0.10);
            assert_eq!(
                rec.rounded,
                vec![(r.origin(), r.size(), CHIP_RADIUS_FALLBACK, fill)],
                "only the selected chip is filled: {tone:?}"
            );
            assert!(rec.rects.is_empty(), "no top line: {tone:?}");
        }
    }

    /// Sentinel scheme colours for a themed detached strip, so each painted
    /// colour names the role it came from.
    struct Sentinels {
        theme: Theme,
        outline: Color,
        variant: Color,
        on_surface: Color,
        primary: Color,
        container: Color,
    }

    fn sentinels() -> Sentinels {
        let outline = Color::from_rgb8(0x12, 0x34, 0x56);
        let variant = Color::from_rgb8(0x23, 0x45, 0x67);
        let on_surface = Color::from_rgb8(0x34, 0x56, 0x78);
        let primary = Color::from_rgb8(0x45, 0x67, 0x89);
        let container = Color::from_rgb8(0x65, 0x43, 0x21);
        let mut theme = crate::baseline();
        for scheme in [&mut theme.light, &mut theme.dark] {
            scheme.outline = outline;
            scheme.outline_variant = variant;
            scheme.on_surface = on_surface;
            scheme.primary = primary;
            scheme.surface_container_high = container;
        }
        theme.shape.small = 9.0;
        Sentinels {
            theme,
            outline,
            variant,
            on_surface,
            primary,
            container,
        }
    }

    /// Every colour of the rects and outlines `rec` holds.
    fn painted(rec: &Shapes) -> impl Iterator<Item = Color> + '_ {
        rec.rects
            .iter()
            .map(|s| s.2)
            .chain(rec.rounded.iter().map(|s| s.3))
            .chain(rec.strokes.iter().map(|s| s.3))
    }

    #[test]
    fn a_themed_detached_strip_takes_its_fill_borders_and_radius_from_the_theme() {
        let Sentinels {
            theme,
            outline,
            variant,
            on_surface,
            primary,
            container,
        } = sentinels();
        for (tone, line) in [
            (SelectionTone::Accent, primary),
            (SelectionTone::Neutral, on_surface),
        ] {
            let mut w = build(&detached(3).selected(Some(0)).selection_tone(tone));
            layout_w(&mut w, Some(&theme), 800.0);
            let rec = shapes(&mut w, Some(&theme));
            let r = w.chip_rect(0);
            let fill = with_alpha(on_surface, 0.10);
            assert_eq!(rec.rounded, vec![(r.origin(), r.size(), 9.0, fill)]);
            assert_eq!(rec.strokes, borders(&w, 9.0, 0, line, outline), "{tone:?}");
            assert!(rec.rects.is_empty(), "no top line: {tone:?}");
            for color in painted(&rec) {
                assert!(color != container && color != variant, "{tone:?}");
            }
        }
    }

    #[test]
    fn a_detached_focus_ring_is_two_wide_in_the_tone_on_any_chip() {
        for (tone, line) in [
            (SelectionTone::Accent, ACCENT),
            (SelectionTone::Neutral, LABEL_FG),
        ] {
            let view = move || detached(3).selected(Some(1)).selection_tone(tone);
            let mut probe = build(&view());
            layout_w(&mut probe, None, 600.0);
            let mut logic = move |_: &mut Log| view();
            let mut root: RenderRoot<Log, TabChipsView<Log>> = RenderRoot::new();
            let mut state = Log::default();
            root.rebuild(&mut logic, &mut state);
            let mut tcx = TextContext::new();
            root.layout_with_text(Size::new(600.0, 100.0), &mut tcx as &mut dyn Any);
            root.paint(&mut DiscardScene, FrameTime::ZERO);
            root.event(&mut state, &key(Key::Named(NamedKey::Tab)));
            // The cursor starts on the selected chip; Right moves it off.
            for (chip, press_right) in [(1, false), (2, true)] {
                if press_right {
                    root.event(&mut state, &key(Key::Named(NamedKey::ArrowRight)));
                }
                let mut rec = Shapes::default();
                root.paint(&mut rec, FrameTime::ZERO);
                let r = probe.chip_rect(chip);
                let path = RoundedRect::new(
                    1.0,
                    1.0,
                    r.width() - 1.0,
                    r.height() - 1.0,
                    CHIP_RADIUS_FALLBACK - 1.0,
                )
                .to_path(PATH_TOLERANCE);
                let rings: Vec<_> = rec.strokes.iter().filter(|s| s.2 == 2.0).collect();
                assert_eq!(
                    rings,
                    vec![&(r.origin(), path, 2.0, line)],
                    "{tone:?} chip {chip}"
                );
                assert_eq!(rec.strokes.len(), 4, "three borders and one ring");
            }
        }
    }

    #[test]
    fn a_themed_detached_focus_ring_takes_the_tones_line_colour() {
        let Sentinels {
            theme,
            variant,
            on_surface,
            primary,
            container,
            ..
        } = sentinels();
        for (tone, line) in [
            (SelectionTone::Accent, primary),
            (SelectionTone::Neutral, on_surface),
        ] {
            let view = move || detached(3).selected(Some(1)).selection_tone(tone);
            let mut probe = build(&view());
            layout_w(&mut probe, Some(&theme), 600.0);
            let mut logic = move |_: &mut Log| view();
            let mut root: RenderRoot<Log, TabChipsView<Log>> = RenderRoot::new();
            root.set_theme(Box::new(theme.clone()));
            let mut state = Log::default();
            root.rebuild(&mut logic, &mut state);
            let mut tcx = TextContext::new();
            root.layout_with_text(Size::new(600.0, 100.0), &mut tcx as &mut dyn Any);
            root.paint(&mut DiscardScene, FrameTime::ZERO);
            root.event(&mut state, &key(Key::Named(NamedKey::Tab)));
            // The cursor starts on the selected chip; Right moves it off.
            for (chip, press_right) in [(1, false), (2, true)] {
                if press_right {
                    root.event(&mut state, &key(Key::Named(NamedKey::ArrowRight)));
                }
                let mut rec = Shapes::default();
                root.paint(&mut rec, FrameTime::ZERO);
                let r = probe.chip_rect(chip);
                let path = RoundedRect::new(1.0, 1.0, r.width() - 1.0, r.height() - 1.0, 8.0)
                    .to_path(PATH_TOLERANCE);
                let rings: Vec<_> = rec.strokes.iter().filter(|s| s.2 == 2.0).collect();
                assert_eq!(
                    rings,
                    vec![&(r.origin(), path, 2.0, line)],
                    "{tone:?} chip {chip}"
                );
                assert_eq!(rec.strokes.len(), 4, "three borders and one ring");
                for color in painted(&rec) {
                    assert!(
                        color != container && color != variant,
                        "{tone:?} chip {chip}"
                    );
                }
            }
        }
    }

    #[test]
    fn detached_washes_and_focus_ring_follow_the_rounded_shape() {
        let mut w = build(&detached(3));
        layout_w(&mut w, None, 600.0);
        let p = on_label(&w, 1);
        dispatch(&mut w, &mut Log::default(), &[ptr(PointerPhase::Down, p)]);
        let rec = shapes(&mut w, None);
        let r = w.chip_rect(1);
        let wash = with_alpha(LABEL_FG, PRESS_WASH_ALPHA);
        assert_eq!(
            rec.rounded,
            vec![(r.origin(), r.size(), CHIP_RADIUS_FALLBACK, wash)]
        );
        assert!(rec.rects.is_empty(), "no square wash");

        fn logic(_: &mut Log) -> TabChipsView<Log> {
            detached(3)
        }
        let mut root: RenderRoot<Log, TabChipsView<Log>> = RenderRoot::new();
        let mut state = Log::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(600.0, 100.0), &mut tcx as &mut dyn Any);
        root.paint(&mut DiscardScene, FrameTime::ZERO);
        root.event(&mut state, &ptr(PointerPhase::Move, p));
        root.event(&mut state, &key(Key::Named(NamedKey::Tab)));
        let mut rec = Shapes::default();
        root.paint(&mut rec, FrameTime::ZERO);
        let hover = with_alpha(LABEL_FG, HOVER_WASH_ALPHA);
        assert_eq!(rec.rounded.len(), 1);
        assert_eq!(
            (rec.rounded[0].2, rec.rounded[0].3),
            (CHIP_RADIUS_FALLBACK, hover)
        );
        assert_eq!(rec.strokes.len(), 4, "three borders and one ring");
        let ring = rec.strokes.iter().find(|s| s.3 == ACCENT).expect("a ring");
        assert_eq!(ring.2, DETACHED_FOCUS_RING_W);
        let size = w.chip_rect(0).size();
        assert_eq!(
            ring.1,
            chip_outline(size, CHIP_RADIUS_FALLBACK, DETACHED_FOCUS_RING_W),
            "drawn along the rounded shape"
        );
    }

    #[test]
    fn a_press_in_a_detached_gap_selects_nothing_and_each_chip_selects() {
        let mut w = build(&detached(3));
        layout_w(&mut w, None, 800.0);
        let mut log = Log::default();
        for i in 0..2 {
            let right = w.chip_rect(i).x1;
            for x in [
                right,
                right + DETACHED_GAP / 2.0,
                right + DETACHED_GAP - 0.5,
            ] {
                assert_eq!(w.target_at(Point::new(x, 20.0)), None, "{x}");
                tap(&mut w, &mut log, Point::new(x, 20.0));
            }
        }
        assert!(log.selected.is_empty() && log.closed.is_empty());
        for i in 0..3 {
            let p = on_label(&w, i);
            tap(&mut w, &mut log, p);
        }
        assert_eq!(log.selected, vec![0, 1, 2]);
        let close = on_close(&w, 2);
        assert!(w.chip_rect(2).contains(w.close_rect(2).origin()));
        tap(&mut w, &mut log, close);
        assert_eq!(log.closed, vec![2]);
        assert_eq!(
            log.selected,
            vec![0, 1, 2],
            "the close press selects nothing"
        );
    }

    #[test]
    fn a_detached_floor_widens_chips_and_keeps_the_gap() {
        let view = tab_chips(vec![tab_chip::<Log>("a"), tab_chip("b")])
            .style(TabChipStyle::Detached)
            .min_chip_width(44.0);
        let mut w = build(&view);
        layout_w(&mut w, None, 800.0);
        assert!(w.chips.iter().all(|c| c.width >= 44.0));
        assert_eq!(w.chips[1].x, 44.0 + DETACHED_GAP);
        assert_eq!(w.content_w, 88.0 + DETACHED_GAP);
        assert_eq!(w.chip_rect(1).x0, 44.0 + DETACHED_GAP);
    }

    #[test]
    fn detached_semantics_rects_follow_the_chips() {
        fn logic(_: &mut Log) -> TabChipsView<Log> {
            detached(3)
        }
        let mut probe = build(&detached(3));
        layout_w(&mut probe, None, 600.0);
        let mut root: RenderRoot<Log, TabChipsView<Log>> = RenderRoot::new();
        let mut state = Log::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(600.0, 100.0), &mut tcx as &mut dyn Any);
        let nodes = root.semantics().nodes;
        for i in 0..3 {
            let label = format!("file{i}.rs");
            let (_, node) = nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Tab && n.label() == Some(label.as_str()))
                .expect("a tab node");
            let bounds = node.bounds().expect("bounds");
            let r = probe.chip_rect(i);
            assert_eq!((bounds.x0, bounds.x1), (r.x0, r.x1), "chip {i}");
        }
    }

    #[test]
    fn a_detached_strip_scrolls_the_selected_chip_into_view() {
        let prev = detached(10);
        let mut w = build(&prev);
        layout_w(&mut w, None, 300.0);
        let next = detached(10).selected(Some(9));
        assert!(rebuild(&next, &prev, &mut w).contains(ChangeFlags::LAYOUT));
        layout_w(&mut w, None, 300.0);
        let c = &w.chips[9];
        assert!((c.x + c.width - (w.scroll_x + w.view_w)).abs() < 1e-9);
        let mut fresh = build(&detached(10).selected(Some(9)));
        layout_w(&mut fresh, None, 300.0);
        assert_eq!(fresh.scroll_x, fresh.overflow);
    }

    #[test]
    fn a_style_change_relayouts_and_repaints() {
        let attached = strip(3).selected(Some(0));
        let mut w = build(&attached);
        layout_w(&mut w, None, 800.0);
        let before = chip_rects(&w);

        let next = detached(3).selected(Some(0));
        let flags = rebuild(&next, &attached, &mut w);
        assert!(flags.contains(ChangeFlags::LAYOUT) && flags.contains(ChangeFlags::PAINT));
        layout_w(&mut w, None, 800.0);
        assert_eq!(w.chips[1].x, w.chips[0].width + DETACHED_GAP);
        assert_eq!(shapes(&mut w, None).strokes.len(), 3);

        let flags = rebuild(&attached, &next, &mut w);
        assert!(flags.contains(ChangeFlags::LAYOUT) && flags.contains(ChangeFlags::PAINT));
        layout_w(&mut w, None, 800.0);
        assert_eq!(chip_rects(&w), before);
        assert!(shapes(&mut w, None).strokes.is_empty());
    }

    #[test]
    fn an_explicit_attached_style_lays_out_like_the_default() {
        let view = |n| strip(n).min_chip_width(44.0);
        let mut plain = build(&view(3));
        layout_w(&mut plain, None, 800.0);
        let mut w = build(&view(3).style(TabChipStyle::Attached));
        layout_w(&mut w, None, 800.0);
        assert_eq!(chip_rects(&w), chip_rects(&plain));
        assert_eq!(w.content_w, plain.content_w);
    }

    #[test]
    fn an_explicit_attached_style_paints_like_the_default() {
        let mut plain = build(&strip(3).selected(Some(1)));
        layout_w(&mut plain, None, 800.0);
        let mut w = build(&strip(3).selected(Some(1)).style(TabChipStyle::Attached));
        layout_w(&mut w, None, 800.0);
        let (a, b) = (shapes(&mut w, None), shapes(&mut plain, None));
        assert_eq!(a.rects, b.rects);
        assert_eq!(a.rects.len(), 4, "fill, top line, two dividers");
        assert!(a.rounded.is_empty() && a.strokes.is_empty());
    }
}
