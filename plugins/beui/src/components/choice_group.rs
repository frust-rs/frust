//! A choice group: a single-select group of described cards.
//!
//! Each card carries a title, an optional one-line description and an optional
//! leading view. The group is one Tab stop with radio-group arrow keys, and it
//! publishes radio-group semantics with the selected card marked.
//!
//! - **Controlled.** A press, a key or an accessibility Click only reports the
//!   card's id through `on_select`; the group paints the `selected` it was
//!   given until the app passes another one.
//! - **One widget.** The group lays out and paints its cards itself (a beUI
//!   card surface, `radius_card`, [`CARD_PADDING`]) and owns only the leading
//!   views as child pods, so hit testing, roving focus and the semantics slots
//!   live in one place. The leading views receive events ahead of the cards.
//! - **Selection never moves layout.** The selected card's 2 px primary border
//!   is stroked inside the same box the unselected 1 px border is, and its
//!   check disc sits in a corner every card reserves, so the two look different
//!   by more than colour and measure the same.
//! - **Columns.** `.columns_min_width(w)` splits the width into as many equal
//!   columns of at least `w` as fit (the `grid()` arithmetic); a row's cards
//!   share the row's height. No minimum means one column.
//! - **Keyboard.** Focus lands on the selected card, else the first enabled
//!   one; the arrows move it and select as they move, wrapping and skipping
//!   disabled cards; Space and Enter select the focused card.

use std::rc::Rc;

use frust::Theme;
use frust::authoring::text::{FontWeight, LocaleStamp, TextContext, TextLayout, TextStyle};
use frust::authoring::{
    Action, AnyView, BezPath, BoxConstraints, Brush, BuildCtx, ChangeFlags, ChildPod, Color,
    ErasedArgCallback, EventCtx, EventResult, InputEvent, Key, KeyEvent, LayoutCtx, NamedKey,
    PaintCtx, PaintScene, Point, PointerEvent, PointerPhase, Rect, Role, RoundedRect,
    SemanticsAction, SemanticsCtx, Shape, Size, Vec2, View, Widget, any, build_child,
    event_child_reporting_claim, rebuild_child, retire_stale_focus_links, route_event_single,
    teardown_child,
};

use super::card::CARD_PADDING;
use crate::press::{draw_focus_ring, is_activation_key, lerp_color, presses, stroke_outline};
use crate::style::{
    ACTIVE_CURSOR, DISABLED_CURSOR, DISABLED_OPACITY, PATH_TOLERANCE, SPACING_UNIT, disabled_tint,
    resolve_radius,
};
use crate::text::{ThemeTextType, label_style, themed_style};
use crate::tokens::{BeuiMetrics, BeuiTokens, color_scheme_light};

/// Width of the selected card's primary border.
const SELECTED_BORDER: f64 = 2.0;
/// Edge of the selected card's check disc, which every card reserves room for.
const CHECK_SIZE: f64 = 18.0;
/// Width of the check mark stroked on the disc.
const CHECK_STROKE: f64 = 1.75;
/// Gap between a card's title and its description.
const TEXT_GAP: f64 = SPACING_UNIT;
/// Offset between the focus ring and the focused card's edge.
const RING_OFFSET: f64 = 2.0;
/// Share of the ink mixed into a pressed card's fill.
const PRESSED_WASH: f64 = 0.08;
/// Share of the ink mixed into a hovered card's fill.
const HOVER_WASH: f64 = 0.04;

/// A view-held, typed select callback (erased on build).
type OnSelect<State, Id> = Rc<dyn Fn(&mut State, Id)>;

/// One card of a [`ChoiceGroupView`]: a title, an optional description and an
/// optional leading view.
///
/// ```
/// use frust_beui::components::choice_group::choice_card;
///
/// let card = choice_card::<()>("Pro").description("Unlimited projects");
/// ```
pub struct ChoiceCard<State: 'static> {
    title: String,
    description: Option<String>,
    leading: Option<AnyView<State>>,
    disabled: bool,
}

/// A card titled `title`, for [`ChoiceGroupView::option`].
///
/// ```
/// use frust_beui::components::choice_group::choice_card;
///
/// let card = choice_card::<()>("Free").disabled(true);
/// ```
pub fn choice_card<State: 'static>(title: impl Into<String>) -> ChoiceCard<State> {
    ChoiceCard {
        title: title.into(),
        description: None,
        leading: None,
        disabled: false,
    }
}

impl<State: 'static> ChoiceCard<State> {
    /// The line under the title, wrapped to the card's width and published as
    /// the card's accessibility description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// A view before the text, such as an avatar or an icon.
    #[must_use]
    pub fn leading<V: View<State>>(mut self, leading: V) -> Self {
        self.leading = Some(any(leading));
        self
    }

    /// Dim the card and take no press, key or accessibility action on it.
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// A single-select group of [`ChoiceCard`]s. See the [module docs](self).
///
/// ```
/// use frust_beui::components::choice_group::{choice_card, choice_group};
///
/// struct App(Option<&'static str>);
/// let plans = choice_group(None, |app: &mut App, plan| app.0 = Some(plan))
///     .label("Plan")
///     .columns_min_width(180.0)
///     .option("free", choice_card("Free").description("One project"))
///     .option("pro", choice_card("Pro").description("Unlimited projects"));
/// ```
pub struct ChoiceGroupView<State: 'static, Id: 'static> {
    selected: Option<Id>,
    on_select: OnSelect<State, Id>,
    options: Vec<(Id, ChoiceCard<State>)>,
    columns_min_width: Option<f64>,
    gap: Option<f64>,
    label: Option<String>,
}

/// A group whose selected card is the one whose id equals `selected` (none
/// when no card matches), reporting a chosen card's id through `on_select`.
///
/// ```
/// use frust_beui::components::choice_group::{choice_card, choice_group};
///
/// let group = choice_group(Some(1), |picked: &mut u32, id| *picked = id)
///     .option(1, choice_card("Daily"))
///     .option(7, choice_card("Weekly"));
/// ```
pub fn choice_group<State: 'static, Id: Clone + PartialEq + 'static>(
    selected: Option<Id>,
    on_select: impl Fn(&mut State, Id) + 'static,
) -> ChoiceGroupView<State, Id> {
    ChoiceGroupView {
        selected,
        on_select: Rc::new(on_select),
        options: Vec::new(),
        columns_min_width: None,
        gap: None,
        label: None,
    }
}

impl<State: 'static, Id: Clone + PartialEq + 'static> ChoiceGroupView<State, Id> {
    /// Append a card reporting `id` when chosen.
    #[must_use]
    pub fn option(mut self, id: Id, card: ChoiceCard<State>) -> Self {
        self.options.push((id, card));
        self
    }

    /// Lay the cards out in equal columns at least `width` wide, as many as
    /// fit, one column when the group is narrower (default: one column).
    #[must_use]
    pub fn columns_min_width(mut self, width: f64) -> Self {
        self.columns_min_width = (width.is_finite() && width > 0.0).then_some(width);
        self
    }

    /// The space between cards, across and down (default the metrics' `gap_md`).
    #[must_use]
    pub fn gap(mut self, gap: f64) -> Self {
        self.gap = Some(if gap.is_finite() { gap.max(0.0) } else { 0.0 });
        self
    }

    /// The group's accessibility name.
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The index of the card whose id equals `selected`.
    fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.options.iter().position(|(id, _)| id == selected)
    }

    /// The select callback over card indices, mapped back to the ids.
    fn erased_select(&self) -> ErasedArgCallback<usize> {
        let on_select = self.on_select.clone();
        let ids: Vec<Id> = self.options.iter().map(|(id, _)| id.clone()).collect();
        Box::new(move |ctx: &mut EventCtx, index: usize| {
            if let Some(id) = ids.get(index) {
                on_select(ctx.state_mut::<State>(), id.clone());
            }
        })
    }
}

/// A cached text run that wraps to a width and takes its ink at paint time.
struct WrapRun {
    content: String,
    layout: Option<TextLayout>,
    key: Option<(TextStyle, Option<u32>)>,
    locale: LocaleStamp,
}

impl WrapRun {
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

    /// Shape wrapped at `max_width` (unbounded for `None`).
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
        let laid = ctx
            .text_context::<TextContext>()
            .layout(&self.content, style, width);
        let size = laid.size();
        self.layout = Some(laid);
        self.key = Some(key);
        self.locale = stamp;
        size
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

/// One card's retained state; positions other than `rect` are card-relative.
struct CardSlot {
    title: WrapRun,
    description: Option<WrapRun>,
    leading: Option<ChildPod>,
    disabled: bool,
    rect: Rect,
    title_at: Point,
    description_at: Point,
}

impl CardSlot {
    fn build<State: 'static>(card: &ChoiceCard<State>, ctx: &mut BuildCtx<'_>) -> Self {
        Self {
            title: WrapRun::new(card.title.clone()),
            description: card.description.as_deref().map(WrapRun::new),
            leading: card.leading.as_ref().map(|view| build_child(view, ctx)),
            disabled: card.disabled,
            rect: Rect::ZERO,
            title_at: Point::ZERO,
            description_at: Point::ZERO,
        }
    }

    /// Adopt `card`'s text and state, answering what changed.
    fn apply<State: 'static>(&mut self, card: &ChoiceCard<State>) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if self.title.set_content(&card.title) {
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        match (&mut self.description, card.description.as_deref()) {
            (Some(run), Some(text)) => {
                if run.set_content(text) {
                    flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
                }
            }
            (None, None) => {}
            (slot, text) => {
                *slot = text.map(WrapRun::new);
                flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
            }
        }
        if self.disabled != card.disabled {
            self.disabled = card.disabled;
            flags |= ChangeFlags::PAINT;
        }
        flags
    }

    /// Lay the card's content out at `width` (unbounded for infinity),
    /// answering the card's natural size; the group places the leading pod.
    fn layout(&mut self, ctx: &mut LayoutCtx, m: &BeuiMetrics, width: f64) -> Size {
        // Owned styles, so the theme borrow ends before the pods lay out.
        let theme = Theme::from_layout_ctx(ctx);
        let title_style = themed_style(label_style(m.text_base), ThemeTextType::TitleSmall, theme);
        let description_style = themed_style(
            label_style(m.text_sm).with_weight(FontWeight::REGULAR),
            ThemeTextType::BodyMedium,
            theme,
        );
        let pad = CARD_PADDING;
        let inner_w = (width - 2.0 * pad).max(0.0);
        let lead_bc = BoxConstraints::loose(Size::new(inner_w, f64::INFINITY));
        let lead = self
            .leading
            .as_mut()
            .map(|pod| pod.layout_child(ctx, &lead_bc));
        let lead_span = lead.map_or(0.0, |size| size.width + m.gap_md);
        let text_w = inner_w - lead_span - m.gap_sm - CHECK_SIZE;
        let text_w = text_w.is_finite().then_some(text_w.max(0.0));

        let title = self.title.layout(ctx, &title_style, text_w);
        self.title_at = Point::new(pad + lead_span, pad);
        let mut text_h = title.height;
        let mut text_natural = title.width;
        if let Some(run) = &mut self.description {
            let size = run.layout(ctx, &description_style, text_w);
            self.description_at = Point::new(pad + lead_span, pad + title.height + TEXT_GAP);
            text_h += TEXT_GAP + size.height;
            text_natural = text_natural.max(size.width);
        }
        let content_h = text_h.max(CHECK_SIZE).max(lead.map_or(0.0, |s| s.height));
        Size::new(
            2.0 * pad + lead_span + text_natural + m.gap_sm + CHECK_SIZE,
            (content_h + 2.0 * pad).max(m.min_touch_target),
        )
    }
}

/// The number of equal columns `width` holds at `min_width` each (`grid()`'s
/// rule): at least one, and one when no minimum is set.
fn column_count(width: f64, min_width: Option<f64>, gap: f64) -> usize {
    match min_width {
        Some(min) => ((width + gap) / (min + gap)).floor().max(1.0) as usize,
        None => 1,
    }
}

/// Which way an arrow key moves the focus, or `None` for any other key.
fn arrow_step(key: &KeyEvent) -> Option<isize> {
    match &key.key {
        Key::Named(NamedKey::ArrowDown | NamedKey::ArrowRight) => Some(1),
        Key::Named(NamedKey::ArrowUp | NamedKey::ArrowLeft) => Some(-1),
        _ => None,
    }
}

/// The check mark on the selected card's disc, in disc-local space.
fn check_path() -> BezPath {
    let mut path = BezPath::new();
    path.move_to((CHECK_SIZE * 0.28, CHECK_SIZE * 0.52));
    path.line_to((CHECK_SIZE * 0.44, CHECK_SIZE * 0.68));
    path.line_to((CHECK_SIZE * 0.72, CHECK_SIZE * 0.36));
    path
}

/// The retained widget behind [`choice_group`]. See the [module docs](self).
///
/// ```
/// use frust::View;
/// use frust_beui::components::choice_group::{ChoiceGroupWidget, choice_card, choice_group};
///
/// fn element_of<V: View<()>>(_: &V) -> std::any::TypeId {
///     std::any::TypeId::of::<V::Element>()
/// }
/// let group = choice_group(None, |_: &mut (), _: u8| {}).option(0, choice_card("A"));
/// assert_eq!(element_of(&group), std::any::TypeId::of::<ChoiceGroupWidget>());
/// ```
pub struct ChoiceGroupWidget {
    cards: Vec<CardSlot>,
    selected: Option<usize>,
    columns_min_width: Option<f64>,
    gap: Option<f64>,
    label: Option<String>,
    /// The card the keyboard focus sits on; `None` falls back to the selected
    /// card, then the first enabled one. Cleared at paint while unfocused.
    cursor: Option<usize>,
    /// The card a primary `Down` armed, until `Up` or `Cancel`.
    armed: Option<usize>,
    /// Whether the pointer is still over the armed card.
    over_armed: bool,
    /// The latched hovered card, self-corrected at paint.
    hovered: Option<usize>,
    on_select: ErasedArgCallback<usize>,
}

impl ChoiceGroupWidget {
    fn enabled(&self, index: usize) -> bool {
        self.cards.get(index).is_some_and(|card| !card.disabled)
    }

    /// The card the keyboard focus is on: the cursor, else the selected card,
    /// else the first enabled one.
    fn current(&self) -> Option<usize> {
        self.cursor
            .filter(|&i| self.enabled(i))
            .or_else(|| self.selected.filter(|&i| self.enabled(i)))
            .or_else(|| (0..self.cards.len()).find(|&i| self.enabled(i)))
    }

    /// The next enabled card `step` places from `from`, wrapping.
    fn step_enabled(&self, from: usize, step: isize) -> Option<usize> {
        let len = self.cards.len() as isize;
        let mut index = from as isize;
        for _ in 0..len {
            index = (index + step).rem_euclid(len);
            if self.enabled(index as usize) {
                return Some(index as usize);
            }
        }
        None
    }

    fn hit_card(&self, pos: Point) -> Option<usize> {
        self.cards.iter().position(|card| card.rect.contains(pos))
    }

    fn select(&mut self, ctx: &mut EventCtx, index: usize) {
        (self.on_select)(ctx, index);
    }

    fn pods_mut(&mut self) -> Vec<&mut ChildPod> {
        self.cards
            .iter_mut()
            .filter_map(|card| card.leading.as_mut())
            .collect()
    }

    /// The leading pods of enabled cards: the only ones that take a press, a
    /// focus-routed event or an accessibility action. A disabled card's
    /// leading view is dimmed with it and is just as inert.
    fn enabled_pods_mut(&mut self) -> Vec<&mut ChildPod> {
        self.cards
            .iter_mut()
            .filter(|card| !card.disabled)
            .filter_map(|card| card.leading.as_mut())
            .collect()
    }

    fn child_holds_focus(&self) -> bool {
        self.cards
            .iter()
            .filter_map(|card| card.leading.as_ref())
            .any(ChildPod::holds_live_focus)
    }

    /// Hit-route a positional event to the leading pods; a claim through one
    /// ends every other pod's focus link.
    fn route_pods(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let mut pods = self.enabled_pods_mut();
        retire_stale_focus_links(pods.iter_mut().map(|pod| &mut **pod));
        if let Some(pod) = pods.iter_mut().find(|pod| pod.is_active()) {
            return route_event_single(pod, ctx, event);
        }
        let position = event.position();
        let mut handled = EventResult::Ignored;
        let mut claimant = None;
        for (i, pod) in pods.iter_mut().enumerate() {
            if !pod.contains(position) {
                continue;
            }
            let (result, claimed) = event_child_reporting_claim(pod, ctx, event);
            if claimed {
                claimant = Some(i);
            }
            if result == EventResult::Handled {
                handled = result;
                break;
            }
        }
        if let Some(k) = claimant {
            for (i, pod) in pods.iter_mut().enumerate() {
                if i != k && pod.is_focused() {
                    pod.set_focused(false);
                }
            }
        }
        handled
    }

    /// The focused group's keys.
    fn key(&mut self, ctx: &mut EventCtx, key: &KeyEvent) -> EventResult {
        let Some(current) = self.current() else {
            return EventResult::Ignored;
        };
        if let Some(step) = arrow_step(key) {
            let Some(next) = self.step_enabled(current, step) else {
                return EventResult::Ignored;
            };
            self.cursor = Some(next);
            ctx.request_redraw();
            self.select(ctx, next);
            return EventResult::Handled;
        }
        if is_activation_key(key) && !key.repeat {
            self.cursor = Some(current);
            self.select(ctx, current);
            return EventResult::Handled;
        }
        EventResult::Ignored
    }

    fn pointer(&mut self, ctx: &mut EventCtx, p: &PointerEvent) -> EventResult {
        match p.phase {
            PointerPhase::Down => {
                let Some(index) = self.hit_card(p.position) else {
                    return EventResult::Ignored;
                };
                if !presses(p) || !self.enabled(index) {
                    return EventResult::Ignored;
                }
                self.armed = Some(index);
                self.over_armed = true;
                self.cursor = Some(index);
                ctx.capture_pointer();
                ctx.request_focus();
                // The group's own claim ends a leading view's focus link.
                for pod in self.pods_mut() {
                    if pod.is_focused() {
                        pod.set_focused(false);
                    }
                }
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Move => {
                if let Some(armed) = self.armed {
                    let over = self.cards[armed].rect.contains(p.position);
                    if over != self.over_armed {
                        self.over_armed = over;
                        ctx.request_redraw();
                    }
                    ctx.set_cursor(ACTIVE_CURSOR);
                    return EventResult::Handled;
                }
                let hit = self.hit_card(p.position);
                if let Some(index) = hit {
                    ctx.claim_hover();
                    ctx.set_cursor(if self.enabled(index) {
                        ACTIVE_CURSOR
                    } else {
                        DISABLED_CURSOR
                    });
                }
                let hovered = hit.filter(|&i| self.enabled(i));
                if hovered != self.hovered {
                    self.hovered = hovered;
                    ctx.request_redraw();
                }
                EventResult::Ignored
            }
            PointerPhase::Up => {
                let Some(armed) = self.armed.take() else {
                    return EventResult::Ignored;
                };
                self.over_armed = false;
                if self.cards[armed].rect.contains(p.position) && self.enabled(armed) {
                    self.select(ctx, armed);
                }
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Cancel => {
                if self.armed.take().is_none() {
                    return EventResult::Ignored;
                }
                self.over_armed = false;
                ctx.request_redraw();
                EventResult::Handled
            }
        }
    }

    /// Answer an action aimed at a card's node: slot 0 is the group, card `i`
    /// is slot `i + 1`.
    fn answer_semantics(&mut self, ctx: &mut EventCtx, action: &SemanticsAction) -> EventResult {
        let Some(index) = ctx
            .semantics_slot()
            .and_then(|slot| (slot as usize).checked_sub(1))
            .filter(|&i| i < self.cards.len())
        else {
            return EventResult::Ignored;
        };
        if action.action != Action::Click || !self.enabled(index) {
            return EventResult::Ignored;
        }
        self.cursor = Some(index);
        self.select(ctx, index);
        ctx.request_redraw();
        EventResult::Handled
    }
}

impl<State: 'static, Id: Clone + PartialEq + 'static> View<State> for ChoiceGroupView<State, Id> {
    type Element = ChoiceGroupWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> ChoiceGroupWidget {
        ChoiceGroupWidget {
            cards: self
                .options
                .iter()
                .map(|(_, card)| CardSlot::build(card, ctx))
                .collect(),
            selected: self.selected_index(),
            columns_min_width: self.columns_min_width,
            gap: self.gap,
            label: self.label.clone(),
            cursor: None,
            armed: None,
            over_armed: false,
            hovered: None,
            on_select: self.erased_select(),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut ChoiceGroupWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        // Closures are not comparable, and the ids may have changed.
        element.on_select = self.erased_select();
        let mut flags = ChangeFlags::NONE;
        if element.columns_min_width != self.columns_min_width || element.gap != self.gap {
            element.columns_min_width = self.columns_min_width;
            element.gap = self.gap;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if element.label != self.label {
            element.label.clone_from(&self.label);
            // Semantics only, but `PAINT` is what marks the semantics dirty.
            flags |= ChangeFlags::PAINT;
        }
        let count = self.options.len();
        if element.cards.len() > count {
            for (i, slot) in element.cards.iter_mut().enumerate().skip(count) {
                let view = prev.options.get(i).and_then(|(_, c)| c.leading.as_ref());
                if let (Some(view), Some(pod)) = (view, slot.leading.as_mut()) {
                    teardown_child(view, pod, ctx);
                }
            }
            element.cards.truncate(count);
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        for (i, (_, card)) in self.options.iter().enumerate() {
            let Some(slot) = element.cards.get_mut(i) else {
                element.cards.push(CardSlot::build(card, ctx));
                flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
                continue;
            };
            flags |= slot.apply(card);
            let prev_leading = prev.options.get(i).and_then(|(_, c)| c.leading.as_ref());
            flags |= rebuild_leading(prev_leading, card.leading.as_ref(), &mut slot.leading, ctx);
        }
        let selected = self.selected_index();
        if element.selected != selected {
            // The app confirmed a selection: the keyboard focus follows it.
            element.selected = selected;
            element.cursor = None;
            flags |= ChangeFlags::PAINT;
        }
        // A card that went away or went disabled keeps no press or hover.
        if element.armed.is_some_and(|i| !element.enabled(i)) {
            element.armed = None;
            element.over_armed = false;
            flags |= ChangeFlags::PAINT;
        }
        if element.hovered.is_some_and(|i| !element.enabled(i)) {
            element.hovered = None;
            flags |= ChangeFlags::PAINT;
        }
        if element.cursor.is_some_and(|i| i >= count) {
            element.cursor = None;
        }
        flags
    }

    fn teardown(&self, element: &mut ChoiceGroupWidget, ctx: &mut BuildCtx<'_>) {
        for ((_, card), slot) in self.options.iter().zip(element.cards.iter_mut()) {
            if let (Some(view), Some(pod)) = (&card.leading, &mut slot.leading) {
                teardown_child(view, pod, ctx);
            }
        }
    }
}

/// Reconcile a card's optional leading pod across a rebuild.
fn rebuild_leading<State: 'static>(
    prev: Option<&AnyView<State>>,
    next: Option<&AnyView<State>>,
    pod: &mut Option<ChildPod>,
    ctx: &mut BuildCtx<'_>,
) -> ChangeFlags {
    match (prev, next) {
        (Some(p), Some(n)) => match pod {
            Some(existing) => rebuild_child(p, n, existing, ctx),
            None => {
                *pod = Some(build_child(n, ctx));
                ChangeFlags::LAYOUT | ChangeFlags::PAINT
            }
        },
        (None, Some(n)) => {
            *pod = Some(build_child(n, ctx));
            ChangeFlags::LAYOUT | ChangeFlags::PAINT
        }
        (Some(p), None) => {
            if let Some(mut old) = pod.take() {
                teardown_child(p, &mut old, ctx);
            }
            ChangeFlags::LAYOUT | ChangeFlags::PAINT
        }
        (None, None) => ChangeFlags::NONE,
    }
}

impl Widget for ChoiceGroupWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let m = BeuiMetrics::resolve(Theme::from_layout_ctx(ctx));
        let gap = self.gap.unwrap_or(m.gap_md);
        let count = self.cards.len();
        if count == 0 {
            return bc.constrain(Size::ZERO);
        }
        let max_w = bc.max().width;
        let (cols, col_w) = if max_w.is_finite() {
            let cols = column_count(max_w, self.columns_min_width, gap);
            (
                cols,
                ((max_w - (cols - 1) as f64 * gap) / cols as f64).max(0.0),
            )
        } else {
            // No width to divide: one column as wide as the widest card wants.
            let natural = self
                .cards
                .iter_mut()
                .map(|card| card.layout(ctx, &m, f64::INFINITY).width)
                .fold(self.columns_min_width.unwrap_or(0.0), f64::max);
            (1, natural)
        };

        let mut y = 0.0;
        let mut start = 0;
        while start < count {
            let end = (start + cols).min(count);
            let row_h = self.cards[start..end]
                .iter_mut()
                .map(|card| card.layout(ctx, &m, col_w).height)
                .fold(0.0, f64::max);
            for (col, card) in self.cards[start..end].iter_mut().enumerate() {
                let origin = Point::new(col as f64 * (col_w + gap), y);
                card.rect = Rect::from_origin_size(origin, Size::new(col_w, row_h));
                if let Some(pod) = &mut card.leading {
                    pod.set_origin(Point::new(origin.x + CARD_PADDING, origin.y + CARD_PADDING));
                }
            }
            y += row_h;
            if end < count {
                y += gap;
            }
            start = end;
        }
        let width = if max_w.is_finite() { max_w } else { col_w };
        bc.constrain(Size::new(width, y))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        if !ctx.is_hovered() {
            self.hovered = None;
        }
        if !ctx.has_focus() {
            self.cursor = None;
        }
        let theme = Theme::from_paint_ctx(ctx);
        let scheme = theme.map_or_else(color_scheme_light, |t| *t.scheme());
        let ring = BeuiTokens::resolve_ring(None, theme);
        let m = BeuiMetrics::resolve(theme);
        let origin = ctx.origin();
        let ringed = (ctx.is_focused_for_ring() && !self.child_holds_focus())
            .then(|| self.current())
            .flatten();
        let pressed = self.armed.filter(|_| self.over_armed);
        let selected = self.selected;
        let hovered = self.hovered;

        for (i, card) in self.cards.iter_mut().enumerate() {
            let at = origin + card.rect.origin().to_vec2();
            let size = card.rect.size();
            let radius = resolve_radius(m.radius_card, size.width, size.height);
            let disabled = card.disabled;
            let dim = |color: Color| disabled_tint(color, disabled, DISABLED_OPACITY);

            let wash = if disabled {
                0.0
            } else if pressed == Some(i) {
                PRESSED_WASH
            } else if hovered == Some(i) && pressed.is_none() {
                HOVER_WASH
            } else {
                0.0
            };
            let fill = lerp_color(scheme.surface_container_low, scheme.on_surface, wash);
            scene.fill_rounded_rect(at, size, radius, dim(fill));
            if selected == Some(i) {
                let half = SELECTED_BORDER / 2.0;
                let border = RoundedRect::new(
                    half,
                    half,
                    (size.width - half).max(half),
                    (size.height - half).max(half),
                    (radius - half).max(0.0),
                );
                scene.stroke_path(
                    at,
                    &border.to_path(PATH_TOLERANCE),
                    SELECTED_BORDER,
                    &Brush::Solid(dim(scheme.primary)),
                );
                let disc = at + Vec2::new(size.width - CARD_PADDING - CHECK_SIZE, CARD_PADDING);
                scene.fill_rounded_rect(
                    disc,
                    Size::new(CHECK_SIZE, CHECK_SIZE),
                    CHECK_SIZE / 2.0,
                    dim(scheme.primary),
                );
                scene.stroke_path(
                    disc,
                    &check_path(),
                    CHECK_STROKE,
                    &Brush::Solid(dim(scheme.on_primary)),
                );
            } else {
                stroke_outline(scene, at, size, radius, dim(scheme.outline_variant));
            }

            card.title
                .paint(at + card.title_at.to_vec2(), dim(scheme.on_surface), scene);
            if let Some(run) = &card.description {
                let ink = dim(scheme.on_surface_variant);
                run.paint(at + card.description_at.to_vec2(), ink, scene);
            }
            if let Some(pod) = &mut card.leading {
                if disabled {
                    scene.push_layer(at, size, DISABLED_OPACITY);
                    pod.paint_child(ctx, scene);
                    scene.pop_layer();
                } else {
                    pod.paint_child(ctx, scene);
                }
            }
            if ringed == Some(i) {
                draw_focus_ring(scene, at, size, radius, RING_OFFSET, ring);
            }
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if let InputEvent::Semantics(action) = event
            && ctx.semantics_slot().is_some()
        {
            return self.answer_semantics(ctx, action);
        }
        if event.is_broadcast() {
            for pod in self.pods_mut() {
                route_event_single(pod, ctx, event);
            }
            return EventResult::Ignored;
        }
        if event.is_focus_routed() {
            let mut pods = self.enabled_pods_mut();
            retire_stale_focus_links(pods.iter_mut().map(|pod| &mut **pod));
            if let Some(pod) = pods.into_iter().find(|pod| pod.holds_live_focus()) {
                return pod.event_child(ctx, event);
            }
            return match event {
                InputEvent::Key(key) if ctx.has_focus() => self.key(ctx, key),
                _ => EventResult::Ignored,
            };
        }
        // The leading views come first unless a card holds the gesture.
        if self.armed.is_none() {
            let child_holds = self
                .cards
                .iter()
                .filter_map(|card| card.leading.as_ref())
                .any(ChildPod::is_active);
            let routed = self.route_pods(ctx, event);
            if routed == EventResult::Handled || child_holds {
                return routed;
            }
        }
        match event {
            InputEvent::Pointer(p) => self.pointer(ctx, p),
            _ => EventResult::Ignored,
        }
    }

    /// One Tab stop for the whole group, while any card is enabled.
    fn is_focusable(&self) -> bool {
        self.cards.iter().any(|card| !card.disabled)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let origin = ctx.origin();
        let current = self.current();
        let mut focus_node = None;
        ctx.push_container(
            Role::RadioGroup,
            |node| {
                if let Some(label) = &self.label {
                    node.set_label(label.as_str());
                }
            },
            |ctx| {
                for (i, card) in self.cards.iter().enumerate() {
                    let r = card.rect;
                    let id = ctx.push_container(
                        Role::RadioButton,
                        |node| {
                            node.set_label(card.title.content());
                            if let Some(run) = &card.description {
                                node.set_description(run.content());
                            }
                            node.set_selected(self.selected == Some(i));
                            node.set_bounds(frust::accesskit::Rect {
                                x0: origin.x + r.x0,
                                y0: origin.y + r.y0,
                                x1: origin.x + r.x1,
                                y1: origin.y + r.y1,
                            });
                            if card.disabled {
                                node.set_disabled();
                            } else {
                                node.add_action(Action::Click);
                            }
                        },
                        |ctx| {
                            // A disabled card's leading view publishes no
                            // actions: its whole card is inert.
                            if let Some(pod) = card.leading.as_ref().filter(|_| !card.disabled) {
                                pod.semantics_child(ctx);
                            }
                        },
                    );
                    if current == Some(i) {
                        focus_node = Some(id);
                    }
                }
            },
        );
        if ctx.has_focus()
            && !self.child_holds_focus()
            && let Some(id) = focus_node
        {
            ctx.set_focused(id);
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        for pod in self.cards.iter().filter_map(|card| card.leading.as_ref()) {
            visitor(pod);
        }
    }

    /// Focus traversal skips a disabled card's leading view.
    fn visit_focus_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        for pod in self
            .cards
            .iter()
            .filter(|card| !card.disabled)
            .filter_map(|card| card.leading.as_ref())
        {
            visitor(pod);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::FOCUS_RING_WIDTH;
    use crate::tokens::{Density, theme_with_density};
    use frust::FrameTime;
    use frust::authoring::{Modifiers, PointerButton};
    use frust_core::RenderRoot;
    use std::any::Any;

    #[derive(Default)]
    struct App {
        selected: Option<&'static str>,
        log: Vec<&'static str>,
    }

    fn pick(s: &mut App, id: &'static str) {
        s.log.push(id);
        s.selected = Some(id);
    }

    /// Alpha, a disabled Beta, Gamma.
    fn trio(selected: Option<&'static str>) -> ChoiceGroupView<App, &'static str> {
        choice_group(selected, pick)
            .label("Plan")
            .option("a", choice_card("Alpha").description("The first plan"))
            .option(
                "b",
                choice_card("Beta")
                    .description("Not offered now")
                    .disabled(true),
            )
            .option("c", choice_card("Gamma").description("The third plan"))
    }

    fn comfortable() -> Theme {
        theme_with_density(Density::Comfortable)
    }

    fn build<V: View<App>>(view: &V) -> V::Element {
        let mut next_id = 0u64;
        view.build(&mut BuildCtx::new(&mut next_id))
    }

    fn layout_at(w: &mut ChoiceGroupWidget, theme: &Theme, width: f64) -> Size {
        let mut text_ctx = TextContext::new();
        let mut ctx =
            LayoutCtx::with_resources(Some(&mut text_ctx as &mut dyn Any), Some(theme as &dyn Any));
        w.layout(&mut ctx, &BoxConstraints::loose(Size::new(width, 2000.0)))
    }

    fn rects(w: &ChoiceGroupWidget) -> Vec<Rect> {
        w.cards.iter().map(|card| card.rect).collect()
    }

    /// The rounded fills and stroked paths of one paint.
    #[derive(Default)]
    struct Recorder {
        fills: Vec<(Point, Size, Color)>,
        strokes: Vec<(Rect, f64, Color)>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, o: Point, s: Size, _r: f64, c: Color) {
            self.fills.push((o, s, c));
        }
        fn stroke_path(&mut self, o: Point, path: &BezPath, width: f64, brush: &Brush) {
            let color = match brush {
                Brush::Solid(c) => *c,
                _ => Color::TRANSPARENT,
            };
            self.strokes
                .push((path.bounding_box() + o.to_vec2(), width, color));
        }
    }

    impl Recorder {
        /// The selected border: the 2 px stroke inside a card's box.
        fn selected_borders(&self, cards: &[Rect]) -> Vec<Rect> {
            self.strokes
                .iter()
                .filter(|(b, w, _)| {
                    *w == SELECTED_BORDER
                        && cards
                            .iter()
                            .any(|r| b.x0 >= r.x0 && b.y0 >= r.y0 && b.x1 <= r.x1 && b.y1 <= r.y1)
                })
                .map(|(b, _, _)| *b)
                .collect()
        }
    }

    fn paint(w: &mut ChoiceGroupWidget, size: Size, theme: &Theme) -> Recorder {
        let mut ctx =
            PaintCtx::for_test(Point::ORIGIN, size, FrameTime::from_nanos(0)).with_theme(theme);
        let mut rec = Recorder::default();
        w.paint(&mut ctx, &mut rec);
        rec
    }

    fn pointer(phase: PointerPhase, at: Point) -> InputEvent {
        InputEvent::Pointer(PointerEvent {
            phase,
            position: at,
            button: PointerButton::Primary,
        })
    }

    fn tap(w: &mut ChoiceGroupWidget, state: &mut App, size: Size, at: Point) {
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            let any_state: &mut dyn Any = state;
            let mut ctx = EventCtx::new(any_state, Point::ZERO, size);
            w.event(&mut ctx, &pointer(phase, at));
        }
    }

    #[test]
    fn a_press_reports_the_card_and_the_paint_waits_for_the_app() {
        let theme = comfortable();
        let view = trio(Some("a"));
        let mut w = build(&view);
        let size = layout_at(&mut w, &theme, 320.0);
        let mut state = App::default();
        let at = w.cards[2].rect.center();
        tap(&mut w, &mut state, size, at);
        assert_eq!(state.log, vec!["c"]);

        let cards = rects(&w);
        let borders = paint(&mut w, size, &theme).selected_borders(&cards);
        assert_eq!(borders.len(), 1);
        assert!(cards[0].contains(borders[0].center()), "still Alpha");

        let next = trio(Some("c"));
        let mut next_id = 0u64;
        let flags = next.rebuild(&view, &mut w, &mut BuildCtx::new(&mut next_id));
        assert!(flags.needs_paint());
        layout_at(&mut w, &theme, 320.0);
        let borders = paint(&mut w, size, &theme).selected_borders(&cards);
        assert_eq!(borders.len(), 1);
        assert!(
            cards[2].contains(borders[0].center()),
            "Gamma once confirmed"
        );
    }

    #[test]
    fn selection_changes_no_card_rect() {
        let theme = comfortable();
        let twins = |selected| {
            choice_group(selected, pick)
                .option("x", choice_card("Same").description("Same line"))
                .option("y", choice_card("Same").description("Same line"))
        };
        let mut w = build(&twins(Some("x")));
        layout_at(&mut w, &theme, 320.0);
        assert_eq!(w.cards[0].rect.size(), w.cards[1].rect.size());

        let mut by_selection = Vec::new();
        for selected in [None, Some("a"), Some("c")] {
            let mut w = build(&trio(selected));
            layout_at(&mut w, &theme, 320.0);
            by_selection.push(rects(&w));
        }
        assert_eq!(by_selection[0], by_selection[1]);
        assert_eq!(by_selection[0], by_selection[2]);
    }

    #[test]
    fn columns_min_width_splits_into_equal_columns_that_fit() {
        let theme = comfortable();
        let gap = BeuiMetrics::resolve(Some(&theme)).gap_md;
        let view = trio(None).columns_min_width(180.0);
        let mut w = build(&view);
        layout_at(&mut w, &theme, 400.0);
        let r = rects(&w);
        let col = (400.0 - gap) / 2.0;
        assert_eq!((r[0].x0, r[0].width()), (0.0, col));
        assert_eq!((r[1].x0, r[1].width()), (col + gap, col));
        assert_eq!(r[0].y0, r[1].y0, "Alpha and Beta share a row");
        assert_eq!(r[0].height(), r[1].height());
        assert_eq!(r[2].x0, 0.0);
        assert!(r[2].y0 >= r[0].y1 + gap - 1e-9, "Gamma starts a row");

        layout_at(&mut w, &theme, 300.0);
        for rect in rects(&w) {
            assert_eq!((rect.x0, rect.width()), (0.0, 300.0), "one column");
        }
        let mut plain = build(&trio(None));
        layout_at(&mut plain, &theme, 400.0);
        assert!(rects(&plain).iter().all(|r| r.width() == 400.0), "default");
    }

    #[test]
    fn a_card_clears_the_touch_floor() {
        let theme = theme_with_density(Density::Touch);
        let floor = BeuiMetrics::resolve(Some(&theme)).min_touch_target;
        assert!(floor >= 44.0);
        let mut w = build(&choice_group(None, pick).option("a", choice_card("A")));
        layout_at(&mut w, &theme, 320.0);
        assert!(w.cards[0].rect.height() >= floor);
    }

    #[test]
    fn a_leading_view_sits_before_the_text() {
        let theme = comfortable();
        let m = BeuiMetrics::resolve(Some(&theme));
        let chip = frust::SizedBox::<App>(Some(24.0), Some(24.0));
        let view = choice_group(None, pick).option("a", choice_card("Alpha").leading(chip));
        let mut w = build(&view);
        layout_at(&mut w, &theme, 320.0);
        let card = &w.cards[0];
        let pod = card.leading.as_ref().expect("a leading pod");
        assert_eq!(pod.origin(), Point::new(CARD_PADDING, CARD_PADDING));
        assert_eq!(card.title_at.x, CARD_PADDING + 24.0 + m.gap_md);
    }

    #[test]
    fn a_disabled_card_is_dimmed_and_ignores_a_press() {
        let theme = comfortable();
        let mut w = build(&trio(None));
        let size = layout_at(&mut w, &theme, 320.0);
        let mut state = App::default();
        let at = w.cards[1].rect.center();
        tap(&mut w, &mut state, size, at);
        assert!(state.log.is_empty() && w.armed.is_none());

        let fills = paint(&mut w, size, &theme).fills;
        let enabled = fills[0].2.components[3];
        assert!((fills[1].2.components[3] - enabled * DISABLED_OPACITY).abs() < 1e-6);

        let all_off = choice_group(None, pick).option("a", choice_card("A").disabled(true));
        assert!(!build(&all_off).is_focusable(), "nothing to focus");
    }

    // ---- Root-driven: focus, keys, semantics --------------------------------

    struct Rig<V: View<App>> {
        root: RenderRoot<App, V>,
        state: App,
        tcx: TextContext,
        logic: fn(&mut App) -> V,
    }

    impl<V: View<App>> Rig<V> {
        fn mount(logic: fn(&mut App) -> V, selected: Option<&'static str>) -> Self {
            let mut rig = Rig {
                root: RenderRoot::new(),
                state: App {
                    selected,
                    log: Vec::new(),
                },
                tcx: TextContext::new(),
                logic,
            };
            rig.root.set_theme(Box::new(comfortable()));
            rig.frame();
            rig
        }

        fn frame(&mut self) -> Recorder {
            self.root.rebuild(&mut self.logic, &mut self.state);
            self.root
                .layout_with_text(Size::new(320.0, 1000.0), &mut self.tcx as &mut dyn Any);
            let mut rec = Recorder::default();
            self.root.paint(&mut rec, FrameTime::from_nanos(0));
            rec
        }

        fn key(&mut self, key: Key) {
            let event = InputEvent::Key(KeyEvent {
                key,
                modifiers: Modifiers::default(),
                repeat: false,
            });
            self.root.event(&mut self.state, &event);
            self.frame();
        }

        /// The focused semantics node's role and label.
        fn focused(&self) -> Option<(Role, Option<String>)> {
            let update = self.root.semantics();
            let focus = update.focus?;
            let (_, node) = update.nodes.iter().find(|(id, _)| *id == focus)?;
            Some((node.role(), node.label().map(str::to_owned)))
        }
    }

    fn with_after(s: &mut App) -> impl View<App> + use<> {
        frust::column().children((
            trio(s.selected),
            frust::button::<App, _>("After", |s: &mut App| s.log.push("after")),
        ))
    }

    fn group_only(s: &mut App) -> impl View<App> + use<> {
        frust::column().children((trio(s.selected),))
    }

    #[test]
    fn tab_reaches_the_group_once_and_lands_on_the_selected_card() {
        let mut rig = Rig::mount(with_after, Some("c"));
        rig.key(Key::Named(NamedKey::Tab));
        assert!(rig.root.is_focus_active());
        assert_eq!(
            rig.focused(),
            Some((Role::RadioButton, Some("Gamma".to_owned())))
        );
        let update = rig.root.semantics();
        let gamma = update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Gamma"))
            .and_then(|(_, n)| n.bounds())
            .expect("Gamma's bounds");
        let rings: Vec<_> = rig
            .frame()
            .strokes
            .into_iter()
            .filter(|(b, w, _)| *w == FOCUS_RING_WIDTH && b.x0 < gamma.x0 && b.y0 < gamma.y0)
            .collect();
        assert_eq!(rings.len(), 1, "one ring");
        assert!(
            rings[0].0.y1 > gamma.y1 && rings[0].0.x1 > gamma.x1,
            "around Gamma"
        );

        rig.key(Key::Named(NamedKey::Tab));
        rig.key(Key::Named(NamedKey::Enter));
        assert_eq!(rig.state.log, vec!["after"], "the next stop is the button");
    }

    #[test]
    fn arrows_select_as_they_move_wrap_and_skip_a_disabled_card() {
        let mut rig = Rig::mount(group_only, Some("a"));
        rig.key(Key::Named(NamedKey::Tab));
        for key in [
            NamedKey::ArrowRight,
            NamedKey::ArrowRight,
            NamedKey::ArrowLeft,
            NamedKey::ArrowDown,
            NamedKey::ArrowUp,
        ] {
            rig.key(Key::Named(key));
        }
        assert_eq!(rig.state.log, vec!["c", "a", "c", "a", "c"]);
        assert_eq!(
            rig.focused(),
            Some((Role::RadioButton, Some("Gamma".to_owned())))
        );
    }

    #[test]
    fn space_and_enter_select_the_focused_card_starting_at_the_first_enabled() {
        fn view(s: &mut App) -> impl View<App> + use<> {
            frust::column().children((choice_group(s.selected, pick)
                .option("x", choice_card("X").disabled(true))
                .option("y", choice_card("Y"))
                .option("z", choice_card("Z")),))
        }
        let mut rig = Rig::mount(view, None);
        rig.key(Key::Named(NamedKey::Tab));
        assert_eq!(
            rig.focused(),
            Some((Role::RadioButton, Some("Y".to_owned())))
        );
        rig.key(Key::Character(" ".into()));
        rig.key(Key::Named(NamedKey::Enter));
        assert_eq!(rig.state.log, vec!["y", "y"]);
        rig.key(Key::Named(NamedKey::ArrowLeft));
        assert_eq!(rig.state.log, vec!["y", "y", "z"], "X is skipped");
    }

    fn info(s: &mut App) {
        s.log.push("info");
    }

    fn disabled_with_info(s: &mut App) -> impl View<App> + use<> {
        frust::column().children((
            choice_group(s.selected, pick)
                .option(
                    "a",
                    choice_card("Alpha")
                        .leading(frust::button::<App, _>("Info", info))
                        .disabled(true),
                )
                .option("b", choice_card("Beta")),
            frust::button::<App, _>("After", |s: &mut App| s.log.push("after")),
        ))
    }

    #[test]
    fn a_disabled_cards_leading_view_takes_no_press_focus_or_action() {
        let theme = comfortable();
        let view = choice_group(None, pick).option(
            "a",
            choice_card("Alpha")
                .leading(frust::button::<App, _>("Info", info))
                .disabled(true),
        );
        let mut w = build(&view);
        let size = layout_at(&mut w, &theme, 320.0);
        let pod = w.cards[0].leading.as_ref().expect("a leading pod");
        let at = pod.origin() + Vec2::new(4.0, 4.0);
        let mut state = App::default();
        tap(&mut w, &mut state, size, at);
        assert!(state.log.is_empty(), "the dimmed button stays inert");

        let mut rig = Rig::mount(disabled_with_info, None);
        rig.key(Key::Named(NamedKey::Tab));
        assert_eq!(
            rig.focused(),
            Some((Role::RadioButton, Some("Beta".to_owned())))
        );
        rig.key(Key::Named(NamedKey::Tab));
        assert_eq!(
            rig.focused().map(|(_, label)| label),
            Some(Some("After".to_owned())),
            "Tab skips the disabled card's button"
        );
        let update = rig.root.semantics();
        assert!(
            !update.nodes.iter().any(|(_, n)| n.label() == Some("Info")),
            "the disabled card publishes no action for its leading view"
        );
        assert!(rig.state.log.is_empty());
    }

    #[test]
    fn semantics_is_a_radio_group_of_radio_buttons_with_one_selected() {
        let mut rig = Rig::mount(group_only, Some("a"));
        let update = rig.root.semantics();
        let (_, group) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::RadioGroup)
            .expect("a RadioGroup");
        assert_eq!(group.label(), Some("Plan"));
        assert_eq!(group.children().len(), 3);
        let buttons: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::RadioButton)
            .collect();
        assert_eq!(buttons.len(), 3);
        let selected: Vec<_> = buttons
            .iter()
            .filter(|(_, n)| n.is_selected() == Some(true))
            .map(|(_, n)| n.label())
            .collect();
        assert_eq!(selected, vec![Some("Alpha")]);
        let node = |label: &str| {
            buttons
                .iter()
                .find(|(_, n)| n.label() == Some(label))
                .map(|(id, n)| (*id, (*n).clone()))
                .expect(label)
        };
        assert_eq!(node("Alpha").1.description(), Some("The first plan"));
        assert_eq!(node("Gamma").1.description(), Some("The third plan"));
        let (beta_id, beta) = node("Beta");
        assert!(beta.is_disabled() && !beta.supports_action(Action::Click));
        let (gamma_id, gamma) = node("Gamma");
        assert!(gamma.supports_action(Action::Click));

        let outcome =
            rig.root
                .perform_accessibility_action(&mut rig.state, gamma_id, Action::Click);
        assert!(outcome.handled);
        assert_eq!(rig.state.log, vec!["c"]);
        rig.root
            .perform_accessibility_action(&mut rig.state, beta_id, Action::Click);
        assert_eq!(rig.state.log, vec!["c"], "a disabled card takes no Click");
    }
}
