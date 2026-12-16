//! `input`: shadcn's text field — the baseline [`frust::text_input`] wrapped in
//! shadcn chrome.
//!
//! Source: `apps/v4/registry/new-york-v4/ui/input.tsx` (shadcn/ui v4, rev
//! `d4fc45b1fbabfccb7a6a4333d8004cf19481caa9`, retrieved 2026-08-17) —
//! `h-9 w-full rounded-md border border-input bg-transparent px-3 py-1 text-base
//! shadow-xs`, plus the two state blocks
//! (`focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50`
//! and `aria-invalid:border-destructive aria-invalid:ring-destructive/20`) and
//! `disabled:cursor-not-allowed disabled:opacity-50`.
//!
//! # Wrapping the baseline, not forking it
//!
//! The editable itself is the framework's own text field: this widget owns a
//! single [`ChildPod`] holding a [`frust::TextInputView`] and paints shadcn's
//! chrome around it. Every editing concern — the [`TextEditor`], IME/focus
//! publication, the caret blink, selection, the controlled-value reconcile — stays
//! the baseline's. Three builder seams hand the chrome to this widget:
//!
//! - `chromeless()` — the baseline paints neither its frame nor its background,
//!   so this widget paints the one interior fill itself, under the child, from
//!   the theme resolved at paint time (*Interior fill* below), as the Material
//!   filled text field does. Text, caret, selection, placeholder, hit area and
//!   the content dim are unchanged; the accent focus border it also drops was
//!   never visible at a zero border width.
//! - `border_width(0.0)` — the baseline insets its text by the border width, so
//!   a zero width leaves the glyphs on this widget's own padding. The shadow is
//!   painted before the fill, the border and the ring after the child.
//! - `padding(px-3, py-1)` — shadcn's own inner padding, so the caret and glyphs
//!   sit where the class list puts them.
//!
//! # Interior fill
//!
//! Dark mode paints upstream's `dark:bg-input/30`: the `--input` token (the role
//! [`input_border`] reads) at 30% of its own alpha over whatever is behind the
//! field, dimmed by `disabled:opacity-50`. Light mode keeps the opaque `surface`
//! fill (shadcn `--background`) the baseline painted before, undimmed, instead
//! of upstream's `bg-transparent`: the two read the same on shadcn's
//! `bg-background` page, and keeping it leaves the light look unchanged. Both
//! use the theme's `rounded-md`, the radius the border strokes at. A
//! [`flush`](InputView::flush) field paints the light fill but no dark wash
//! (`InputGroupInput` is `dark:bg-transparent`); the
//! [`input_group`](crate::input_group) around it paints that wash.
//! [`crate::textarea`] paints the same fill. `command`'s search row (and so
//! `combobox`'s panel) and `questionnaire`'s free-text answer wrap the baseline
//! directly and keep its opaque `surface` fill.
//!
//! One fidelity gap follows from wrapping rather than forking, deliberately:
//! **disabled dims by two different factors.** This widget's chrome uses
//! shadcn's [`style::DISABLED_OPACITY`] (50%); the child's glyphs/placeholder
//! keep the baseline's own M3-derived content multiplier (38%), since
//! `enabled(false)` is what makes the field inert and the dimming rides along
//! with it.
//!
//! # Text size and family
//!
//! [`style::TEXT_BASE`] (16px) is the size the baseline's default `TextStyle`
//! already carries, so the field is left on it: shadcn authors `text-base` with a
//! `md:text-sm` step down, and this port keeps the mobile-first rung
//! ([`style::TEXT_BASE`]'s own note). The *family* comes from the theme's
//! `BodyMedium` role through [`TextInputView::themed_family`], so the typed text
//! and placeholder follow the live theme's type scale. The field does not use
//! [`TextInputView::text_style`], which is all-or-nothing and would freeze a
//! light-mode ink color into a dark-mode field; the color keeps its theme
//! `on_surface` resolution.
//!
//! [`TextEditor`]: frust::authoring::text::TextEditor

use std::rc::Rc;

use frust::authoring::{
    BoxConstraints, Brush, BuildCtx, ChangeFlags, ChildPod, Color, CursorIcon, EventCtx,
    EventResult, InputEvent, LayoutCtx, PaintCtx, PaintScene, Point, PointerPhase, Rect,
    RoundedRect, SemanticsCtx, Shape, Size, ThemeTextType, View, Widget, build_child,
    rebuild_child, route_event_single, teardown_child, visit_children,
};
use frust::{FocusHandle, KeyboardType, TextAlign, Theme, text_input};

use crate::hit::inside;
use crate::style::{self, PATH_TOLERANCE};
use crate::tokens::{ShadcnBase, ShadcnPalette, ShadcnTokens};

/// Field width used when the incoming constraints are horizontally unbounded —
/// the baseline field's own fallback, restated here because this widget resolves
/// its width before handing the child tight constraints.
const UNBOUNDED_WIDTH: f64 = 200.0;

/// Ring alpha for an invalid control in light mode: `aria-invalid:ring-destructive/20`.
const INVALID_RING_ALPHA_LIGHT: f32 = 0.20;
/// Ring alpha for an invalid control in dark mode:
/// `dark:aria-invalid:ring-destructive/40`.
const INVALID_RING_ALPHA_DARK: f32 = 0.40;

/// Alpha factor of the dark-mode field wash: `dark:bg-input/30`.
const DARK_FILL_ALPHA: f32 = 0.30;

/// The unthemed fallback token table: the `neutral` base preset's light-mode
/// palette — the same tables [`theme()`](crate::theme) folds, so a pass with no
/// theme threaded paints shadcn's own default light values rather than a
/// hand-copied hex per component.
pub(crate) const FALLBACK: ShadcnPalette = ShadcnBase::Neutral.light();

/// The `--input` border token every form control strokes: themed
/// `outline_variant` (the role `--input` folds onto), else the fallback table.
pub(crate) fn input_border(theme: Option<&Theme>) -> Color {
    theme.map_or(FALLBACK.input, |t| t.scheme().outline_variant)
}

/// The `--destructive` token: themed `error`, else the fallback table.
pub(crate) fn destructive(theme: Option<&Theme>) -> Color {
    theme.map_or(FALLBACK.destructive, |t| t.scheme().error)
}

/// The interaction state a form control's chrome is painted from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct FieldChrome {
    /// Whether the control (or, for a group, its inner control) holds focus.
    pub focused: bool,
    /// Whether the control is in its `aria-invalid` state.
    pub invalid: bool,
    /// Whether the control is disabled.
    pub disabled: bool,
}

/// A form control's chrome, resolved off the theme.
///
/// Resolved *before* the wrapped child paints and consumed after it, because the
/// child paint borrows the `PaintCtx` mutably while a live `&Theme` borrows it
/// immutably — so the theme reads all happen up front and only owned colors
/// cross the child's paint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FieldBorder {
    /// `rounded-md`, resolved from the theme's radius scale.
    pub radius: f64,
    /// The 1px border color, with the disabled treatment already applied.
    pub border: Color,
    /// The ring to paint, if any.
    pub ring: FieldRing,
}

/// Which ring a focused control paints (none when it is not focused).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FieldRing {
    /// No ring: the control is not focused. The `aria-invalid:ring-*` classes
    /// only *re-color* the ring — its width comes from `focus-visible:ring-[3px]`
    /// alone — so an unfocused invalid control rings at zero width.
    None,
    /// `focus-visible:ring-ring/50`, painted through [`style::draw_focus_ring`]
    /// (which owns that opacity). The carried color is the raw `--ring`.
    Focus(Color),
    /// `aria-invalid:ring-destructive/20` (light) or `/40` (dark) — a ring at an
    /// alpha [`style::draw_focus_ring`] does not paint, so the color travels
    /// pre-alpha'd for [`paint_ring`].
    Invalid(Color),
}

/// Resolve a shadcn form control's border/ring — shared by `input`, `textarea`,
/// `native_select` and `input_group`, whose class lists carry byte-identical
/// border/focus/invalid blocks.
pub(crate) fn resolve_field_border(theme: Option<&Theme>, chrome: FieldChrome) -> FieldBorder {
    // `aria-invalid:border-destructive` outranks `focus-visible:border-ring`
    // (later in the class list, and the state it reports is the more important
    // one).
    let border = if chrome.invalid {
        destructive(theme)
    } else {
        style::focus_border(input_border(theme), chrome.focused, theme)
    };
    let ring = match (chrome.focused, chrome.invalid) {
        (false, _) => FieldRing::None,
        (true, false) => FieldRing::Focus(style::ring_color(None, theme)),
        (true, true) => {
            let alpha = if style::is_dark(theme) {
                INVALID_RING_ALPHA_DARK
            } else {
                INVALID_RING_ALPHA_LIGHT
            };
            FieldRing::Invalid(style::with_alpha(destructive(theme), alpha))
        }
    };
    FieldBorder {
        radius: field_radius(theme),
        border: style::disabled_tint(border, chrome.disabled),
        ring,
    }
}

/// Paint a resolved form-control border and its ring.
///
/// Called **after** the wrapped child has painted, so the stroke sits over
/// anything the child fills (a baseline field that is not `chromeless` paints an
/// opaque background).
pub(crate) fn paint_field_border(
    scene: &mut dyn PaintScene,
    origin: Point,
    size: Size,
    resolved: FieldBorder,
) {
    let rr = RoundedRect::from_rect(Rect::from_origin_size(Point::ORIGIN, size), resolved.radius);
    scene.stroke_path(
        origin,
        &rr.to_path(PATH_TOLERANCE),
        style::BORDER_WIDTH,
        &Brush::Solid(resolved.border),
    );
    match resolved.ring {
        FieldRing::None => {}
        FieldRing::Focus(ring) => {
            style::draw_focus_ring(scene, origin, size, resolved.radius, ring);
        }
        FieldRing::Invalid(tinted) => {
            paint_ring(scene, origin, size, resolved.radius, tinted);
        }
    }
}

/// Paint a ring in an explicitly-alpha'd `color` — the alpha-parameterized
/// counterpart to [`style::draw_focus_ring`], which bakes the `ring/50` opacity
/// its own class list names.
///
/// The invalid state needs `destructive/20` (light) or `destructive/40` (dark),
/// so it cannot go through the shared helper; the geometry is identical and
/// reads the same [`style::FOCUS_RING_WIDTH`], so the two cannot drift on width
/// or offset.
pub(crate) fn paint_ring(
    scene: &mut dyn PaintScene,
    origin: Point,
    size: Size,
    radius: f64,
    color: Color,
) {
    let half = style::FOCUS_RING_WIDTH / 2.0;
    let rr = RoundedRect::new(
        -half,
        -half,
        size.width + half,
        size.height + half,
        radius + half,
    );
    scene.stroke_path(
        origin,
        &rr.to_path(PATH_TOLERANCE),
        style::FOCUS_RING_WIDTH,
        &Brush::Solid(color),
    );
}

/// The interior fill of a shadcn text field whose wrapped baseline is
/// `chromeless`, painted under the child; `None` paints nothing.
///
/// Dark: `dark:bg-input/30`, the `--input` token at 30% of its own alpha, dimmed
/// by `disabled:opacity-50`; a `flush` field paints none
/// (`dark:bg-transparent`), its group paints the wash. Light: the `surface`
/// role undimmed, the fill the baseline painted before (see the module docs).
pub(crate) fn field_fill(theme: Option<&Theme>, disabled: bool, flush: bool) -> Option<Color> {
    if style::is_dark(theme) {
        (!flush).then(|| dark_field_wash(theme, disabled))
    } else {
        Some(theme.map_or(FALLBACK.background, |t| t.scheme().surface))
    }
}

/// `dark:bg-input/30` under `disabled:opacity-50`: the wash a text field (or an
/// input group around a flush one) paints in dark mode.
pub(crate) fn dark_field_wash(theme: Option<&Theme>, disabled: bool) -> Color {
    style::disabled_tint(
        style::scale_alpha(input_border(theme), DARK_FILL_ALPHA),
        disabled,
    )
}

/// The corner radius a form control's chrome paints at: `rounded-md`.
pub(crate) fn field_radius(theme: Option<&Theme>) -> f64 {
    ShadcnTokens::resolve_radius(None, theme).md
}

/// A view-held, typed text callback (erased by the wrapped baseline field on
/// build).
type OnText<State> = Rc<dyn Fn(&mut State, String)>;
type OnFlag<State> = Rc<dyn Fn(&mut State, bool)>;
type OnKey<State> = Rc<dyn Fn(&mut State, &frust::authoring::KeyEvent) -> frust::KeyEventResult>;

/// A declarative shadcn text field. See the [module docs](self).
pub struct InputView<State: 'static> {
    value: String,
    placeholder: String,
    invalid: bool,
    disabled: bool,
    password: bool,
    flush: bool,
    on_change: OnText<State>,
    on_submit: Option<OnText<State>>,
    on_key: Option<OnKey<State>>,
    text_align: Option<TextAlign>,
    keyboard_type: KeyboardType,
    focus_handle: Option<FocusHandle>,
    autofocus: bool,
    on_focus_change: Option<OnFlag<State>>,
    on_composing_change: Option<OnFlag<State>>,
}

/// Create a controlled shadcn text field showing `value`, reporting each edit
/// through `on_change(state, new_text)`.
///
/// Controlled exactly like the baseline field it wraps: the widget never owns the
/// durable value, and an app that rejects or transforms the requested text in
/// `on_change` sees its own value win on the next rebuild.
pub fn input<State: 'static, F: Fn(&mut State, String) + 'static>(
    value: impl Into<String>,
    on_change: F,
) -> InputView<State> {
    InputView {
        value: value.into(),
        placeholder: String::new(),
        invalid: false,
        disabled: false,
        password: false,
        flush: false,
        on_change: Rc::new(on_change),
        on_submit: None,
        on_key: None,
        text_align: None,
        keyboard_type: KeyboardType::Text,
        focus_handle: None,
        autofocus: false,
        on_focus_change: None,
        on_composing_change: None,
    }
}

impl<State: 'static> InputView<State> {
    /// Set the placeholder shown while the field is empty
    /// (`placeholder:text-muted-foreground`).
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Set the Enter handler (the baseline field's `on_submit`).
    pub fn on_submit<F: Fn(&mut State, String) + 'static>(mut self, on_submit: F) -> Self {
        self.on_submit = Some(Rc::new(on_submit));
        self
    }

    /// Consult `on_key` before the field's own key handling (the baseline
    /// field's `on_key`; see `TextInputView::on_key` for the semantics).
    pub fn on_key<
        F: Fn(&mut State, &frust::authoring::KeyEvent) -> frust::KeyEventResult + 'static,
    >(
        mut self,
        on_key: F,
    ) -> Self {
        self.on_key = Some(Rc::new(on_key));
        self
    }

    /// Align the entered text, caret and placeholder inside the field
    /// (default: start); forwarded to the baseline field's `text_align`.
    pub fn text_align(mut self, align: TextAlign) -> Self {
        self.text_align = Some(align);
        self
    }

    /// Ask the platform soft keyboard for a layout suited to the content
    /// (default [`KeyboardType::Text`]); forwarded to the baseline field's
    /// `keyboard_type`. A hint only, so validate the value in `on_change`.
    pub fn keyboard_type(mut self, keyboard_type: KeyboardType) -> Self {
        self.keyboard_type = keyboard_type;
        self
    }

    /// Take, release and observe the field's focus from app code; forwarded to
    /// the baseline field's `focus_handle`.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Focus the field once when it first paints; forwarded to the baseline
    /// field's `autofocus`.
    pub fn autofocus(mut self, autofocus: bool) -> Self {
        self.autofocus = autofocus;
        self
    }

    /// Be told when the field gains or loses focus; forwarded to the baseline
    /// field's `on_focus_change`.
    pub fn on_focus_change<F: Fn(&mut State, bool) + 'static>(mut self, f: F) -> Self {
        self.on_focus_change = Some(Rc::new(f));
        self
    }

    /// Be told when an IME composition starts or ends; forwarded to the
    /// baseline field's `on_composing_change`.
    pub fn on_composing_change<F: Fn(&mut State, bool) + 'static>(mut self, f: F) -> Self {
        self.on_composing_change = Some(Rc::new(f));
        self
    }

    /// Put the field in its `aria-invalid` state: a `destructive` border, and a
    /// `destructive`-tinted ring while focused.
    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    /// Disable the field: inert (it refuses focus, so keyboard and IME editing
    /// are unreachable), dimmed, and asking for
    /// [`style::DISABLED_CURSOR`].
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Mask the rendered glyphs (`type="password"` upstream; the baseline
    /// field's `obscured` mode, which also publishes the secret IME hint).
    pub fn password(mut self, password: bool) -> Self {
        self.password = password;
        self
    }

    /// Suppress this field's own border, shadow and ring, for a field nested in
    /// an [`input_group`](crate::input_group) — the port of upstream's
    /// `InputGroupInput` (`border-0 shadow-none focus-visible:ring-0`), whose
    /// chrome the group paints instead.
    pub fn flush(mut self, flush: bool) -> Self {
        self.flush = flush;
        self
    }

    /// The wrapped baseline field, configured with its own chrome suppressed.
    fn control(&self) -> impl View<State> + use<State> {
        let on_change = self.on_change.clone();
        let mut field = text_input(self.value.clone(), move |state: &mut State, text| {
            on_change(state, text)
        })
        .placeholder(self.placeholder.clone())
        .enabled(!self.disabled)
        .obscured(self.password)
        .themed_family(ThemeTextType::BodyMedium)
        .padding(style::spacing(3.0), style::spacing(1.0))
        .border_width(0.0)
        .chromeless();
        if let Some(on_submit) = self.on_submit.clone() {
            field = field.on_submit(move |state: &mut State, text| on_submit(state, text));
        }
        if let Some(on_key) = self.on_key.clone() {
            field = field.on_key(move |state: &mut State, key| on_key(state, key));
        }
        if let Some(align) = self.text_align {
            field = field.text_align(align);
        }
        field = field.keyboard_type(self.keyboard_type);
        if let Some(handle) = self.focus_handle.clone() {
            field = field.focus_handle(handle);
        }
        field = field.autofocus(self.autofocus);
        if let Some(f) = self.on_focus_change.clone() {
            field = field.on_focus_change(move |state: &mut State, focused| f(state, focused));
        }
        if let Some(f) = self.on_composing_change.clone() {
            field =
                field.on_composing_change(move |state: &mut State, composing| f(state, composing));
        }
        field
    }
}

/// The retained widget for an [`InputView`].
pub struct InputWidget {
    child: ChildPod,
    invalid: bool,
    disabled: bool,
    flush: bool,
}

impl<State: 'static> View<State> for InputView<State> {
    type Element = InputWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> InputWidget {
        InputWidget {
            child: build_child(&self.control(), ctx),
            invalid: self.invalid,
            disabled: self.disabled,
            flush: self.flush,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut InputWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = rebuild_child(&prev.control(), &self.control(), &mut element.child, ctx);
        if element.invalid != self.invalid || element.flush != self.flush {
            element.invalid = self.invalid;
            element.flush = self.flush;
            flags |= ChangeFlags::PAINT;
        }
        if element.disabled != self.disabled {
            element.disabled = self.disabled;
            flags |= ChangeFlags::PAINT;
        }
        flags
    }

    fn teardown(&self, element: &mut InputWidget, ctx: &mut BuildCtx<'_>) {
        teardown_child(&self.control(), &mut element.child, ctx);
    }
}

impl Widget for InputWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let width = if bc.max().width.is_finite() {
            bc.max().width
        } else {
            UNBOUNDED_WIDTH
        };
        // Tight constraints are what pin the wrapped field to `h-9`: the baseline
        // would otherwise report its own text-derived height, leaving its hit
        // area and its vertically centred text short of this widget's border box.
        let size = Size::new(width, style::HEIGHT_DEFAULT);
        self.child.layout_child(ctx, &BoxConstraints::tight(size));
        self.child.set_origin(Point::ORIGIN);
        bc.constrain(size)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        // The pod's focus path is authoritative (a container-routed blur never
        // reaches this widget's `event`); a disabled field never reads as focused.
        let chrome = FieldChrome {
            focused: ctx.has_focus() && !self.disabled,
            invalid: self.invalid,
            disabled: self.disabled,
        };
        let (origin, size) = (ctx.origin(), ctx.size());
        let theme = Theme::from_paint_ctx(ctx);
        let resolved = resolve_field_border(theme, chrome);
        let fill = field_fill(theme, self.disabled, self.flush);
        if !self.flush {
            style::draw_shadow(
                scene,
                origin,
                size,
                resolved.radius,
                style::SHADOW_XS,
                theme,
            );
        }
        if let Some(fill) = fill {
            scene.fill_rounded_rect(origin, size, resolved.radius, fill);
        }
        self.child.paint_child(ctx, scene);
        if !self.flush {
            paint_field_border(scene, origin, size, resolved);
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let result = route_event_single(&mut self.child, ctx, event);
        // The cursor is asked for from the uncaptured `Move` arm only, and after
        // routing so this widget's shape wins over the child's (the baseline field
        // asks for none of its own): `Text` over an editable, `NotAllowed` when
        // disabled.
        if let InputEvent::Pointer(p) = event
            && matches!(p.phase, PointerPhase::Move)
            && inside(p.position, ctx.size())
        {
            ctx.set_cursor(if self.disabled {
                style::DISABLED_CURSOR
            } else {
                CursorIcon::Text
            });
        }
        result
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // Chrome only: the wrapped field contributes the `TextInput`/
        // `PasswordInput` node, its label/value and its disabled/read-only state.
        self.child.semantics_child(ctx);
    }

    visit_children!(child);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::ShadcnRadius;
    use frust::authoring::text::TextContext;
    use frust::authoring::{PointerButton, PointerEvent};
    use frust::{Brightness, FrameTime};
    use frust_core::RenderRoot;
    use std::any::Any;

    /// A recording `PaintScene` capturing the ops these tests assert on: the
    /// rounded-rect fills (the wrapped field's background), the stroked paths
    /// (border + ring, as `(bbox, width, color)`), and the shadows.
    #[derive(Default)]
    pub(crate) struct Recorder {
        pub rrects: Vec<(Point, Size, f64, Color)>,
        pub strokes: Vec<(Rect, f64, Color)>,
        pub shadows: Vec<(Point, Size, f64, f64, Color)>,
        /// The solid brush of each glyph run, in paint order.
        pub glyph_colors: Vec<Color>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, _origin: Point, _size: Size, _color: Color) {}
        fn draw_text(&mut self, _origin: Point, _text: &str) {}
        fn fill_rounded_rect(&mut self, origin: Point, size: Size, radius: f64, color: Color) {
            self.rrects.push((origin, size, radius, color));
        }
        fn stroke_path(
            &mut self,
            origin: Point,
            path: &frust::authoring::BezPath,
            width: f64,
            brush: &Brush,
        ) {
            let bbox = path.bounding_box() + origin.to_vec2();
            let color = match brush {
                Brush::Solid(c) => *c,
                _ => Color::TRANSPARENT,
            };
            self.strokes.push((bbox, width, color));
        }
        fn draw_shadow(
            &mut self,
            origin: Point,
            size: Size,
            radius: f64,
            std_dev: f64,
            color: Color,
        ) {
            self.shadows.push((origin, size, radius, std_dev, color));
        }
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            if let Brush::Solid(c) = &run.brush {
                self.glyph_colors.push(*c);
            }
        }
    }

    impl Recorder {
        /// The single 1px border stroke of the pass.
        fn border(&self) -> (Rect, f64, Color) {
            *self
                .strokes
                .iter()
                .find(|(_, w, _)| *w == style::BORDER_WIDTH)
                .expect("a 1px border was stroked")
        }

        /// The ring stroke of the pass, if any.
        fn ring(&self) -> Option<(Rect, f64, Color)> {
            self.strokes
                .iter()
                .find(|(_, w, _)| *w == style::FOCUS_RING_WIDTH)
                .copied()
        }
    }

    #[test]
    fn autofocus_and_on_focus_change_reach_the_wrapped_field() {
        #[derive(Default)]
        struct FocusLog {
            focus: Vec<bool>,
        }
        let handle = FocusHandle::new();
        let mut logic = {
            let handle = handle.clone();
            move |_: &mut FocusLog| {
                input::<FocusLog, _>("", |_: &mut FocusLog, _t| {})
                    .autofocus(true)
                    .focus_handle(handle.clone())
                    .on_focus_change(|s: &mut FocusLog, focused| s.focus.push(focused))
                    .on_composing_change(|_: &mut FocusLog, _| {})
            }
        };
        let mut root: RenderRoot<FocusLog, InputView<FocusLog>> = RenderRoot::new();
        let mut state = FocusLog::default();
        let mut tcx = TextContext::new();
        // A few frames: the grant and its report arrive in later passes.
        for frame in 0..6u64 {
            root.rebuild(&mut logic, &mut state);
            root.layout_with_text(WINDOW, &mut tcx as &mut dyn Any);
            root.paint(
                &mut Recorder::default(),
                FrameTime::from_nanos(frame * 16_000_000),
            );
        }
        assert!(handle.is_focused(), "autofocus focused the wrapped field");
        assert_eq!(state.focus, [true]);
    }

    /// The window the harness lays out in.
    const WINDOW: Size = Size::new(240.0, 80.0);

    /// A field driven through a real `RenderRoot`, which is what makes the
    /// focus-path read (`PaintCtx::has_focus`) — and therefore the focus ring —
    /// observable at all: the root seeds it from its own focus mirror.
    struct Harness {
        root: RenderRoot<String, InputView<String>>,
        state: String,
        tcx: TextContext,
        invalid: bool,
        disabled: bool,
    }

    impl Harness {
        fn new() -> Self {
            Self::with(false, false)
        }

        fn with(invalid: bool, disabled: bool) -> Self {
            let mut h = Harness {
                root: RenderRoot::new(),
                state: String::new(),
                tcx: TextContext::new(),
                invalid,
                disabled,
            };
            h.pass();
            h
        }

        fn theme(&mut self, brightness: Brightness) {
            self.root
                .set_theme(Box::new(crate::theme().with_brightness(brightness)));
            self.pass();
        }

        fn pass(&mut self) {
            let (invalid, disabled) = (self.invalid, self.disabled);
            let mut logic = move |state: &mut String| {
                input::<String, _>(state.clone(), |s: &mut String, t| *s = t)
                    .placeholder("Email")
                    .invalid(invalid)
                    .disabled(disabled)
            };
            self.root.rebuild(&mut logic, &mut self.state);
            self.root
                .layout_with_text(WINDOW, &mut self.tcx as &mut dyn Any);
        }

        fn paint(&mut self) -> Recorder {
            let mut rec = Recorder::default();
            self.root.paint(&mut rec, FrameTime::ZERO);
            rec
        }

        fn pointer(&mut self, phase: PointerPhase, x: f64, y: f64) {
            self.root.event(
                &mut self.state,
                &InputEvent::Pointer(PointerEvent {
                    phase,
                    position: Point::new(x, y),
                    button: PointerButton::Primary,
                }),
            );
        }
    }

    fn build<S: 'static>(view: &InputView<S>) -> InputWidget {
        let mut counter = 0u64;
        View::<S>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn layout(w: &mut InputWidget, width: f64) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        w.layout(&mut lctx, &BoxConstraints::loose(Size::new(width, 400.0)))
    }

    #[test]
    fn the_field_is_h9_and_the_wrapped_control_fills_it() {
        let view: InputView<String> = input("hi", |_s: &mut String, _t| {});
        let mut w = build(&view);
        let size = layout(&mut w, 200.0);
        assert_eq!(size, Size::new(200.0, style::HEIGHT_DEFAULT));
        // Tight constraints, so the baseline field reports exactly the border box
        // and its hit area covers it.
        assert_eq!(w.child.size(), size);
        assert_eq!(w.child.origin(), Point::ORIGIN);
    }

    #[test]
    fn an_unbounded_width_falls_back_to_the_baseline_default() {
        let view: InputView<String> = input("", |_s: &mut String, _t| {});
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        let size = w.layout(
            &mut lctx,
            &BoxConstraints::loose(Size::new(f64::INFINITY, 400.0)),
        );
        assert_eq!(size.width, UNBOUNDED_WIDTH);
    }

    #[test]
    fn unthemed_chrome_is_the_input_token_at_rounded_md() {
        let mut h = Harness::new();
        let rec = h.paint();
        let (bbox, width, color) = rec.border();
        assert_eq!(width, style::BORDER_WIDTH);
        assert_eq!(color, FALLBACK.input, "border-input");
        assert_eq!(bbox.width(), WINDOW.width);
        assert_eq!(bbox.height(), style::HEIGHT_DEFAULT);
        // shadow-xs under the field, at the rounded-md radius.
        let (_, _, radius, std_dev, shadow) = rec.shadows[0];
        assert_eq!(radius, ShadcnRadius::shadcn().md);
        assert_eq!(std_dev, style::SHADOW_XS.std_dev);
        assert_eq!(shadow.components[3], style::SHADOW_XS.alpha);
        assert!(rec.ring().is_none(), "no ring at rest");
    }

    #[test]
    fn themed_chrome_resolves_the_input_role_and_the_theme_radius() {
        let mut h = Harness::new();
        h.theme(Brightness::Dark);
        let theme = crate::theme().with_brightness(Brightness::Dark);
        let rec = h.paint();
        assert_eq!(rec.border().2, theme.scheme().outline_variant);
        assert_eq!(
            rec.shadows[0].2,
            ShadcnTokens::resolve_radius(None, Some(&theme)).md
        );
        // The chromeless baseline paints no background, so the one rounded-rect
        // fill is this widget's `dark:bg-input/30`, never the `surface` role.
        assert_eq!(
            rec.rrects.iter().map(|r| r.3).collect::<Vec<_>>(),
            [style::scale_alpha(
                theme.scheme().outline_variant,
                DARK_FILL_ALPHA
            )]
        );
    }

    /// The interior fill of a bare baseline field built with the seams this
    /// widget used before it went chromeless (zero border, `rounded-md`), as
    /// `(radius, color)`: the light look the shadcn fill keeps.
    fn baseline_light_fill(themed: bool, enabled: bool) -> (f64, Color) {
        let mut root: RenderRoot<String, frust::TextInputView<String>> = RenderRoot::new();
        if themed {
            root.set_theme(Box::new(crate::theme().with_brightness(Brightness::Light)));
        }
        let mut state = String::new();
        let mut logic = move |s: &mut String| {
            text_input(s.clone(), |s: &mut String, t| *s = t)
                .enabled(enabled)
                .border_width(0.0)
                .corner_radius(ShadcnRadius::shadcn().md)
        };
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(WINDOW, &mut tcx as &mut dyn Any);
        let mut rec = Recorder::default();
        root.paint(&mut rec, FrameTime::ZERO);
        // The opaque path fills the border colour, then the background over it.
        let (_, _, radius, color) = *rec.rrects.last().expect("the baseline painted a fill");
        (radius, color)
    }

    #[test]
    fn the_light_fill_is_the_one_the_baseline_painted_before() {
        for themed in [false, true] {
            for disabled in [false, true] {
                let mut h = Harness::with(false, disabled);
                if themed {
                    h.theme(Brightness::Light);
                }
                let rec = h.paint();
                let case = format!("themed {themed}, disabled {disabled}");
                assert_eq!(rec.rrects.len(), 1, "one interior fill ({case})");
                let (_, size, radius, color) = rec.rrects[0];
                assert_eq!(size, Size::new(WINDOW.width, style::HEIGHT_DEFAULT));
                assert_eq!(
                    (radius, color),
                    baseline_light_fill(themed, !disabled),
                    "{case}"
                );
            }
        }
    }

    #[test]
    fn the_dark_fill_is_the_input_token_at_30_percent_inside_the_rounded_rect() {
        let dark = crate::theme().with_brightness(Brightness::Dark);
        let input = dark.scheme().outline_variant;
        let wash = style::scale_alpha(input, DARK_FILL_ALPHA);
        assert!((wash.components[3] - input.components[3] * 0.30).abs() < 1e-6);

        let mut h = Harness::new();
        h.theme(Brightness::Dark);
        let rec = h.paint();
        assert_eq!(rec.rrects.len(), 1, "exactly one interior fill");
        let (_, size, radius, color) = rec.rrects[0];
        assert_eq!(size, Size::new(WINDOW.width, style::HEIGHT_DEFAULT));
        assert_eq!(radius, field_radius(Some(&dark)), "rounded-md");
        assert_eq!(color, wash, "dark:bg-input/30");
        // The border still strokes the same rounded rect over it.
        assert_eq!(rec.border().0.width(), size.width);

        // Focus adds the ring but no second fill.
        h.pointer(PointerPhase::Down, 40.0, 18.0);
        h.pointer(PointerPhase::Up, 40.0, 18.0);
        let rec = h.paint();
        assert!(rec.ring().is_some());
        assert_eq!(rec.rrects.iter().map(|r| r.3).collect::<Vec<_>>(), [wash]);
    }

    #[test]
    fn a_disabled_dark_field_dims_its_wash_with_the_chrome() {
        let dark = crate::theme().with_brightness(Brightness::Dark);
        let wash = style::scale_alpha(dark.scheme().outline_variant, DARK_FILL_ALPHA);
        let mut h = Harness::with(false, true);
        h.theme(Brightness::Dark);
        let rec = h.paint();
        assert_eq!(
            rec.rrects.iter().map(|r| r.3).collect::<Vec<_>>(),
            [style::scale_alpha(wash, style::DISABLED_OPACITY)],
            "disabled:opacity-50 over dark:bg-input/30"
        );
        assert_eq!(
            rec.border().2,
            style::scale_alpha(dark.scheme().outline_variant, style::DISABLED_OPACITY),
            "the border dims as before"
        );
    }

    #[test]
    fn a_flush_field_paints_the_light_fill_but_leaves_the_dark_wash_to_its_group() {
        let flush = |theme: Option<&Theme>| {
            let view: InputView<String> = input("", |_s: &mut String, _t| {}).flush(true);
            let mut w = build(&view);
            let size = layout(&mut w, 200.0);
            let mut rec = Recorder::default();
            let mut ctx = PaintCtx::for_test(Point::ORIGIN, size, FrameTime::ZERO);
            if let Some(theme) = theme {
                ctx = ctx.with_theme(theme);
            }
            w.paint(&mut ctx, &mut rec);
            rec.rrects.iter().map(|r| r.3).collect::<Vec<_>>()
        };
        let light = crate::theme().with_brightness(Brightness::Light);
        assert_eq!(flush(Some(&light)), [light.scheme().surface]);
        let dark = crate::theme().with_brightness(Brightness::Dark);
        assert!(flush(Some(&dark)).is_empty(), "dark:bg-transparent");
    }

    #[test]
    fn focus_swaps_the_border_to_ring_and_paints_the_3px_ring() {
        let mut h = Harness::new();
        h.theme(Brightness::Light);
        let theme = crate::theme().with_brightness(Brightness::Light);
        // A `Down` inside the field focuses the wrapped editable; the root records
        // the focus path, and the next paint threads it back in.
        h.pointer(PointerPhase::Down, 40.0, 18.0);
        h.pointer(PointerPhase::Up, 40.0, 18.0);
        let rec = h.paint();
        let ring_color = style::ring_color(None, Some(&theme));
        assert_eq!(rec.border().2, ring_color, "focus-visible:border-ring");
        let (bbox, width, color) = rec.ring().expect("focus-visible:ring-[3px]");
        assert_eq!(width, style::FOCUS_RING_WIDTH);
        assert_eq!(
            color,
            style::with_alpha(ring_color, style::FOCUS_RING_OPACITY)
        );
        // Painted outside the border box, per Tailwind's non-inset ring.
        assert!(bbox.x0 < 0.0 && bbox.y0 < 0.0);
    }

    #[test]
    fn a_focused_empty_field_keeps_painting_its_placeholder() {
        let mut h = Harness::new();
        h.theme(Brightness::Light);
        let idle = h.paint().glyph_colors;
        assert_eq!(idle.len(), 1, "the placeholder run is painted when idle");
        h.pointer(PointerPhase::Down, 40.0, 18.0);
        h.pointer(PointerPhase::Up, 40.0, 18.0);
        let rec = h.paint();
        assert!(rec.ring().is_some(), "the field took focus");
        assert_eq!(rec.glyph_colors, idle, "same placeholder run while focused");
    }

    #[test]
    fn tab_focus_paints_the_same_ring_as_a_click() {
        use frust::authoring::{Key, KeyEvent, Modifiers, NamedKey};
        let mut h = Harness::new();
        h.theme(Brightness::Light);
        assert!(h.paint().ring().is_none());
        let tab = InputEvent::Key(KeyEvent {
            key: Key::Named(NamedKey::Tab),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        h.root.event(&mut h.state, &tab);
        let keyboard = h.paint();
        h.pointer(PointerPhase::Down, 40.0, 18.0);
        h.pointer(PointerPhase::Up, 40.0, 18.0);
        let clicked = h.paint();
        assert_eq!(keyboard.border(), clicked.border());
        assert_eq!(keyboard.ring(), clicked.ring());
        assert!(keyboard.ring().is_some(), "a field rings for either focus");
    }

    #[test]
    fn invalid_paints_a_destructive_border_and_only_rings_while_focused() {
        let mut h = Harness::with(true, false);
        h.theme(Brightness::Light);
        let theme = crate::theme().with_brightness(Brightness::Light);
        let rec = h.paint();
        assert_eq!(rec.border().2, theme.scheme().error, "border-destructive");
        assert!(
            rec.ring().is_none(),
            "the aria-invalid classes only re-color the ring; its width is focus-only"
        );

        h.pointer(PointerPhase::Down, 40.0, 18.0);
        h.pointer(PointerPhase::Up, 40.0, 18.0);
        let rec = h.paint();
        let (_, _, color) = rec.ring().expect("a focused invalid field rings");
        assert_eq!(
            color,
            style::with_alpha(theme.scheme().error, INVALID_RING_ALPHA_LIGHT)
        );
        // The border stays destructive, not ring — the invalid state outranks it.
        assert_eq!(rec.border().2, theme.scheme().error);

        // Dark mode rings at 40%.
        h.theme(Brightness::Dark);
        h.pointer(PointerPhase::Down, 40.0, 18.0);
        h.pointer(PointerPhase::Up, 40.0, 18.0);
        let dark = crate::theme().with_brightness(Brightness::Dark);
        let rec = h.paint();
        assert_eq!(
            rec.ring().expect("ring").2,
            style::with_alpha(dark.scheme().error, INVALID_RING_ALPHA_DARK)
        );
    }

    #[test]
    fn a_disabled_field_dims_its_border_refuses_focus_and_asks_not_allowed() {
        let mut h = Harness::with(false, true);
        let rec = h.paint();
        assert_eq!(
            rec.border().2.components[3],
            style::DISABLED_OPACITY,
            "disabled:opacity-50 on the chrome"
        );

        // Inert: the wrapped field refuses focus, so no ring can appear.
        h.pointer(PointerPhase::Down, 40.0, 18.0);
        h.pointer(PointerPhase::Up, 40.0, 18.0);
        assert!(h.paint().ring().is_none());
    }

    #[test]
    fn the_cursor_is_text_over_the_field_and_not_allowed_when_disabled() {
        let mut h = Harness::new();
        h.pointer(PointerPhase::Move, 40.0, 18.0);
        assert_eq!(h.root.cursor(), CursorIcon::Text);
        // Off the field: the pass resolves nothing, so the root falls back.
        h.pointer(PointerPhase::Move, 40.0, 70.0);
        assert_eq!(h.root.cursor(), CursorIcon::Default);

        let mut h = Harness::with(false, true);
        h.pointer(PointerPhase::Move, 40.0, 18.0);
        assert_eq!(h.root.cursor(), style::DISABLED_CURSOR);
    }

    #[test]
    fn typing_round_trips_through_the_callback_and_never_self_mutates() {
        let mut h = Harness::new();
        h.pointer(PointerPhase::Down, 40.0, 18.0);
        h.pointer(PointerPhase::Up, 40.0, 18.0);
        let key = |h: &mut Harness, ch: char| {
            h.root.event(
                &mut h.state,
                &InputEvent::Key(frust::authoring::KeyEvent {
                    key: frust::authoring::Key::Character(ch.to_string()),
                    modifiers: frust::authoring::Modifiers::default(),
                    repeat: false,
                }),
            );
        };
        key(&mut h, 'a');
        key(&mut h, 'b');
        assert_eq!(h.state, "ab", "each edit reported through on_change");

        // The app rejecting an edit wins: the next rebuild feeds its own value back
        // down, which is the controlled contract the baseline implements.
        h.state = "frozen".to_string();
        h.pass();
        assert_eq!(h.state, "frozen");
    }

    #[test]
    fn a_flush_field_paints_no_chrome_of_its_own() {
        let view: InputView<String> = input("", |_s: &mut String, _t| {}).flush(true);
        let mut w = build(&view);
        let size = layout(&mut w, 200.0);
        let mut rec = Recorder::default();
        let mut ctx = PaintCtx::for_test(Point::ORIGIN, size, FrameTime::ZERO);
        w.paint(&mut ctx, &mut rec);
        assert!(rec.strokes.is_empty(), "no border, no ring");
        assert!(rec.shadows.is_empty(), "no shadow-xs");
        assert_eq!(
            rec.rrects.iter().map(|r| r.3).collect::<Vec<_>>(),
            [FALLBACK.background],
            "the light interior fill, painted once"
        );
    }

    #[test]
    fn visit_children_publishes_the_wrapped_field() {
        let view: InputView<String> = input("", |_s: &mut String, _t| {});
        let w = build(&view);
        let mut seen = 0usize;
        Widget::visit_children(&w, &mut |_pod| seen += 1);
        assert_eq!(seen, 1);
    }

    #[test]
    fn semantics_forwards_the_wrapped_fields_node() {
        // A closure rather than an `fn` item: `rebuild` wants
        // `FnMut(&mut String)` exactly, which an `fn(&mut str)` cannot satisfy.
        let mut logic = |state: &mut String| {
            input(state.clone(), |s: &mut String, t| *s = t).placeholder("Email")
        };
        let mut root: RenderRoot<String, InputView<String>> = RenderRoot::new();
        let mut state = String::new();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(WINDOW, &mut tcx as &mut dyn Any);
        let update = root.semantics();
        assert!(
            update
                .nodes
                .iter()
                .any(|(_, n)| n.role() == frust::authoring::Role::TextInput),
            "the wrapped editable's node reaches the tree through the chrome"
        );
    }

    // ---- Typeface: the field text follows the theme's body role ----

    /// A field with typed text and a placeholder, the two runs the family
    /// applies to.
    #[cfg(feature = "bundled-fonts")]
    fn themed_field(_: &mut ()) -> InputView<()> {
        input("Hello", |_: &mut (), _: String| {}).placeholder("Email")
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn the_field_text_paints_in_the_theme_face() {
        crate::text::typeface_probe::assert_paints_in_the_theme_face(
            "the input's text",
            themed_field,
        );
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn the_field_text_follows_a_live_theme_swap() {
        crate::text::typeface_probe::assert_follows_a_live_theme_swap(
            "the input's text",
            themed_field,
        );
    }

    /// Focus a field built by `shape` over `value` and return its published IME surface.
    fn focused_ime(
        value: &str,
        shape: fn(InputView<String>) -> InputView<String>,
    ) -> frust::authoring::ImeState {
        let mut root: RenderRoot<String, InputView<String>> = RenderRoot::new();
        let mut state = value.to_string();
        let mut tcx = TextContext::new();
        let mut logic = move |state: &mut String| {
            shape(input::<String, _>(state.clone(), |s: &mut String, t| {
                *s = t
            }))
        };
        root.rebuild(&mut logic, &mut state);
        root.layout_with_text(WINDOW, &mut tcx as &mut dyn Any);
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            root.event(
                &mut state,
                &InputEvent::Pointer(PointerEvent {
                    phase,
                    position: Point::new(4.0, 18.0),
                    button: PointerButton::Primary,
                }),
            );
        }
        root.ime_state().expect("focus publishes an IME surface")
    }

    #[test]
    fn keyboard_type_reaches_the_published_ime_surface() {
        assert_eq!(
            focused_ime("", |v| v).keyboard_type,
            frust::KeyboardType::Text
        );
        let ime = focused_ime("", |v| v.keyboard_type(frust::KeyboardType::Number));
        assert_eq!(ime.keyboard_type, frust::KeyboardType::Number);
    }

    #[test]
    fn text_align_end_moves_the_painted_text_to_the_trailing_edge() {
        let start = focused_ime("hi", |v| v).caret.expect("caret");
        let end = focused_ime("hi", |v| v.text_align(frust::TextAlign::End))
            .caret
            .expect("caret");
        assert!(end.x0 > start.x0 + 50.0, "{end:?} vs {start:?}");
    }

    #[test]
    fn on_key_reaches_the_inner_field() {
        use frust::KeyEventResult;
        use frust::authoring::{Key, KeyEvent, Modifiers, NamedKey};

        /// Click into a field over "ab", press ArrowLeft, then type "X":
        /// whether the arrow was answered and the text the field ended on.
        fn run(hooked: bool) -> (bool, String) {
            let mut root: RenderRoot<String, InputView<String>> = RenderRoot::new();

            let mut state = "ab".to_string();
            let mut tcx = TextContext::new();
            let mut logic = move |state: &mut String| {
                let view = input::<String, _>(state.clone(), |s: &mut String, t| *s = t);
                if hooked {
                    view.on_key(|_: &mut String, key: &KeyEvent| {
                        if matches!(key.key, Key::Named(NamedKey::ArrowLeft)) {
                            KeyEventResult::SkipRemainingHandlers
                        } else {
                            KeyEventResult::Ignored
                        }
                    })
                } else {
                    view
                }
            };
            root.rebuild(&mut logic, &mut state);
            root.layout_with_text(WINDOW, &mut tcx as &mut dyn Any);
            for phase in [PointerPhase::Down, PointerPhase::Up] {
                root.event(
                    &mut state,
                    &InputEvent::Pointer(PointerEvent {
                        phase,
                        position: Point::new(40.0, 18.0),
                        button: PointerButton::Primary,
                    }),
                );
            }
            let mut key = |key: Key| {
                root.event(
                    &mut state,
                    &InputEvent::Key(KeyEvent {
                        key,
                        modifiers: Modifiers::default(),
                        repeat: false,
                    }),
                )
                .handled
            };
            let handled = key(Key::Named(NamedKey::ArrowLeft));
            key(Key::Character("X".to_string()));
            (handled, state)
        }

        let (handled, text) = run(false);
        assert!(handled, "without a hook the field answers ArrowLeft");
        assert_eq!(text, "aXb", "and ArrowLeft moved the caret");

        let (handled, text) = run(true);
        assert!(
            !handled,
            "the hook declined ArrowLeft before the field saw it"
        );
        assert_eq!(text, "abX", "the caret stayed where the click left it");
    }
}
