//! `CupertinoActionSheet`: the iOS action
//! sheet — a bottom-anchored list of action rows plus a separate cancel block,
//! over a dimming scrim.
//!
//! It is pushed as a **transparent** navigator page via the
//! [`show_action_sheet`] convenience, entering with the
//! [`PageTransition::SlideUp`](frust::PageTransition::SlideUp) preset — the
//! whole page (scrim included) translates up from the bottom, so the scrim is
//! **page-owned** and drawn here at a fixed alpha rather than driven by the
//! transition (`SlideUp`'s own docs cover the driven-vs-owned split). An
//! action tap pops carrying the action's index as a [`PopResult`]; the
//! cancel row or a scrim tap pops with an empty result (dismiss).
//!
//! Reuses [`super::alert_dialog`]'s [`CupertinoActionStyle`]/
//! [`CupertinoDialogAction`]/[`action`] vocabulary. Colors and the ~14pt corner
//! carry the same community-approximate flags documented there.
//!
//! # Safe area
//!
//! The sheet anchors to a fixed bottom margin. The home-indicator safe-area
//! inset a real iOS sheet respects is **shell-future work**, not yet wired.
//!
//! # Keyboard operability
//!
//! **Escape dismisses the action sheet with no press first.** The sheet takes
//! the focus session as it appears (an [`AppearFocus`]), so a focus-routed
//! `Key(Escape)` reaches it from its first frames and invokes the same
//! `controller.pop()` dismiss path as a scrim tap or the cancel row. It still
//! claims focus on every `Down` anywhere in it (scrim, panel, or a row) via
//! `EventCtx::request_focus` — the sheet already captures its whole area, so
//! this keeps the root's session alive with no new hit-testing. For as long as
//! its page is mounted — the navigator's exit included — it registers a
//! [`FocusScopeKey`], so once the page is gone focus goes back to the control
//! that held it as the sheet opened.
//!
//! Its semantics node is a [`Role::Menu`] container with **no** accesskit
//! modal flag, so there is no modal-audience concern to reconcile.
//!
//! # State layer
//!
//! This action sheet has no `StateLayer` surface of its own (the scrim,
//! panels, and rows are plain fills/hairlines, not an M3 interactive surface)
//! — there is nothing here for `StateLayer::set_focused` to wire into.
//!
//! # Liquid Glass panels
//!
//! When a [`Theme`] is threaded and its `glass.chrome` recipe is not the
//! opaque-material path ([`frust::GlassMaterial::is_opaque`] — true
//! on the Material baseline, false on [`crate::baseline`]), *both*
//! the main action panel and the separate cancel block paint as their own
//! `theme.glass.chrome` panel — fill-wash stack + specular hairline + drop
//! shadow, straight from the token — and each row within either block paints
//! as a nested "button" capsule inset from its own panel's edge, corner
//! radius derived via [`frust::ShapeScale::concentric_inner`] (see
//! [`super::alert_dialog`]'s identical Liquid Glass panel section for the
//! full rationale, shared verbatim here). No theme, or an opaque-chrome
//! theme, falls back to the pre-26 single flat fill + hairline-separator-row
//! layout this widget always painted. Real background blur is out of scope.
//!
//! Kit sizing evidence (community-mined from iOS system UI screenshots,
//! **partially-verified**, cited as guidance only): action-sheet containers
//! ran roughly 260×424-524px, action rows roughly 232×48px. This widget
//! keeps its established `ROW_H`/margin geometry rather than matching
//! those figures exactly — only the *material* and *corner radii* are
//! re-skinned here, not the sizing.

use frust::authoring::Role;
use frust::authoring::{
    AnyView, AppearFocus, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult,
    FocusScopeKey, InputEvent, Key, LayoutCtx, NamedKey, PaintCtx, PaintScene, PointerPhase,
    SemanticsCtx, View, Widget,
};
use frust::{
    Brightness, GlassFill, GlassMaterial, NavigatorController, PopResult, ShapeScale, Theme,
};
use kurbo::{Point, Rect, RoundedRect, Shape, Size};
use peniko::{Brush, Color};

use super::alert_dialog::{CupertinoActionStyle, CupertinoDialogAction, action, action_label_view};

use crate::press::presses;

/// Horizontal margin from the window edges to the sheet panels, in logical px.
///
/// **Community-approximate**: ~8pt matches the inset iOS action sheets sit at;
/// no published margin spec exists.
const SIDE_MARGIN: f64 = 8.0;
/// Bottom margin from the window's bottom edge to the cancel block, px
/// (**community-approximate**; the home-indicator safe area is shell-future
/// work — see the [module docs](self)).
const BOTTOM_MARGIN: f64 = 8.0;
/// Gap between the main action panel and the separate cancel block, px.
const BLOCK_GAP: f64 = 8.0;
/// Height of each action/cancel row, in logical px.
///
/// **Community-approximate**: ~56pt matches the taller iOS action-sheet row
/// (vs. an alert's ~44pt); no published spec exists.
const ROW_H: f64 = 56.0;
/// Unthemed-fallback panel corner radius, logical px (**community-approximate**,
/// ~13-14pt — see [`super::alert_dialog`]'s identical flag). A themed panel
/// uses the larger `shape.extra_large` iOS-26+ Liquid Glass radius instead
/// (see [`resolve_panel_radius`] and the module docs' Liquid Glass panels
/// section) — this constant is now only the no-theme (bare-core test) path.
const PANEL_RADIUS: f64 = 14.0;
/// Inset, in logical px, between a nested row "button" capsule and its own
/// panel's edge (see [`super::alert_dialog`]'s identical `BUTTON_INSET`
/// rationale — shared verbatim here).
const BUTTON_INSET: f64 = 4.0;
/// Flattening tolerance for a panel's specular-hairline outline path (see a
/// Material `Card`'s precedent).
const PATH_TOLERANCE: f64 = 0.1;

/// Unthemed fallback panel fill (a theme resolves this from
/// `colors.surface_container_high`).
const PANEL_FILL: Color = Color::from_rgb8(0xF2, 0xF2, 0xF7);
/// Unthemed fallback hairline color (a theme resolves this from
/// `colors.outline_variant`).
///
/// **Composite-derived** (re-derived for the 2026-07-18 kit refresh — see
/// [`super::navbar`]'s `SEPARATOR` for the full derivation, mirrored here):
/// `0.12` black over white ≈ `0xE0E0E0`, superseding the pre-refresh
/// `#C6C6C8` approximation of the old translucent `rgba(60,60,67,0.29)`
/// token.
const SEPARATOR: Color = Color::from_rgb8(0xE0, 0xE0, 0xE0);
/// The scrim alpha the modal dims the page below with (see
/// [`super::alert_dialog`]'s identical flag).
const SCRIM_ALPHA: f32 = 0.2;
/// Hairline stroke width, logical px.
const HAIRLINE_W: f64 = 1.0;

/// Push a Cupertino action sheet onto `controller`'s stack. `on_result`
/// receives the tapped action's index (`usize`) as a [`PopResult`], or an empty
/// result when the cancel row or scrim was tapped.
pub fn show_action_sheet<State: 'static>(
    controller: &NavigatorController<State>,
    actions: Vec<CupertinoDialogAction>,
    cancel: Option<String>,
    on_result: impl Fn(&mut State, PopResult) + 'static,
) {
    let controller_for_builder = controller.clone();
    controller.push_transparent_for_result(
        move || {
            frust::authoring::any::<State, _>(CupertinoActionSheetView {
                actions: actions.clone(),
                cancel: cancel.clone(),
                controller: controller_for_builder.clone(),
            })
        },
        frust::TransitionSpec::duration(frust::PageTransition::SlideUp),
        on_result,
    );
}

/// A declarative iOS action sheet page. Usually created via
/// [`show_action_sheet`]; exposed so it can also be tested/embedded directly.
pub struct CupertinoActionSheetView<State: 'static> {
    pub actions: Vec<CupertinoDialogAction>,
    pub cancel: Option<String>,
    pub controller: NavigatorController<State>,
}

/// The retained widget for a [`CupertinoActionSheetView`].
pub struct CupertinoActionSheetWidget<State: 'static> {
    actions: Vec<ChildPod>,
    cancel: Option<ChildPod>,
    controller: NavigatorController<State>,
    /// Main action panel rect in local coordinates (computed in layout).
    main_rect: Rect,
    /// Each action row's rect in local coordinates.
    action_rects: Vec<Rect>,
    /// The cancel block rect in local coordinates (if a cancel row exists).
    cancel_rect: Option<Rect>,
    /// Armed by a `Down`, cleared on `Up`/`Cancel` (fire-on-up-inside).
    captured: bool,
    /// Set the moment this sheet pops itself: from the next paint on it asks
    /// for no focus, while the navigator plays its exit.
    popped: bool,
    /// Takes the focus session as the sheet appears (see the module docs'
    /// Keyboard operability note); every pushed sheet is a fresh widget.
    appear: AppearFocus,
    /// The focus-return scope registered every paint the page is mounted.
    focus_scope: FocusScopeKey,
}

/// Return `color` with its alpha channel replaced by `alpha` (mirrors
/// [`super::alert_dialog`]'s helper of the same shape).
fn with_alpha(color: Color, alpha: f32) -> Color {
    let c = color.components;
    Color::new([c[0], c[1], c[2], alpha])
}

/// The resolved panel corner radius (shared by the main panel and the
/// cancel block). Themed: `shape.extra_large` (the iOS-26+ Liquid Glass
/// idiom's larger panel radius). Unthemed: [`PANEL_RADIUS`] exactly.
fn resolve_panel_radius(theme: Option<&Theme>) -> f64 {
    match theme {
        Some(theme) => theme.shape.extra_large,
        None => PANEL_RADIUS,
    }
}

/// The chrome-tier glass material — a one-line accessor kept so the paint
/// code below reads `theme.glass.chrome` in exactly one place (mirrors
/// [`super::alert_dialog::resolve_chrome`]).
fn resolve_chrome(theme: &Theme) -> &GlassMaterial {
    &theme.glass.chrome
}

/// The chrome material's fill-wash stack for `theme`'s active brightness.
fn resolve_fills<'a>(theme: &Theme, material: &'a GlassMaterial) -> &'a [GlassFill] {
    if theme.brightness == Brightness::Dark {
        &material.fills_dark
    } else {
        &material.fills_light
    }
}

/// Paint one glass-chrome panel (the main action panel or the cancel block):
/// the fill-wash stack, a specular hairline outline, the tier's drop shadow,
/// and a nested "button" capsule per `rows` inset from the panel's own edge
/// at the concentric-inner radius. Shared by both panels in
/// [`CupertinoActionSheetWidget::paint`] — see the module docs' Liquid Glass
/// panels section.
#[allow(clippy::too_many_arguments)]
fn paint_glass_panel(
    scene: &mut dyn PaintScene,
    page_origin: Point,
    panel_local: Rect,
    panel_radius: f64,
    theme: &Theme,
    material: &GlassMaterial,
    rows: &[Rect],
) {
    let panel_origin = Point::new(
        page_origin.x + panel_local.x0,
        page_origin.y + panel_local.y0,
    );
    let panel_size = Size::new(panel_local.width(), panel_local.height());

    if material.shadow.color_alpha > 0.0 {
        let shadow_color = with_alpha(theme.scheme().shadow, material.shadow.color_alpha);
        scene.draw_shadow(
            Point::new(panel_origin.x, panel_origin.y + material.shadow.y_offset),
            panel_size,
            panel_radius,
            material.shadow.blur_std_dev,
            shadow_color,
        );
    }

    let fills = resolve_fills(theme, material);
    for wash in fills {
        scene.fill_rounded_rect(panel_origin, panel_size, panel_radius, wash.color);
    }

    // Specular hairline — white at the token's alpha (see
    // `GlassMaterial::hairline_alpha`'s docs: the color is always white,
    // only the alpha is thematic).
    let hairline = Color::new([1.0, 1.0, 1.0, material.hairline_alpha]);
    if material.hairline_alpha > 0.0 {
        let local = Rect::new(0.0, 0.0, panel_size.width, panel_size.height);
        let path = RoundedRect::from_rect(local, panel_radius).to_path(PATH_TOLERANCE);
        scene.stroke_path(panel_origin, &path, HAIRLINE_W, &Brush::Solid(hairline));
    }

    let nested_radius = ShapeScale::concentric_inner(panel_radius, BUTTON_INSET);
    let nested_fill = fills.last().map(|w| w.color).unwrap_or(hairline);
    for rect in rows {
        let btn_origin = Point::new(
            page_origin.x + rect.x0 + BUTTON_INSET,
            page_origin.y + rect.y0 + BUTTON_INSET,
        );
        let btn_size = Size::new(
            (rect.width() - 2.0 * BUTTON_INSET).max(0.0),
            (rect.height() - 2.0 * BUTTON_INSET).max(0.0),
        );
        scene.fill_rounded_rect(btn_origin, btn_size, nested_radius, nested_fill);
    }
}

/// Build the cancel row's type-erased child view (bold systemBlue, centered).
fn cancel_view<State: 'static>(label: String) -> AnyView<State> {
    action_label_view::<State>(&action(label).style(CupertinoActionStyle::Cancel))
}

impl<State: 'static> View<State> for CupertinoActionSheetView<State> {
    type Element = CupertinoActionSheetWidget<State>;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> CupertinoActionSheetWidget<State> {
        let actions = self
            .actions
            .iter()
            .map(|a| frust::authoring::build_child(&action_label_view::<State>(a), ctx))
            .collect();
        let cancel = self
            .cancel
            .as_ref()
            .map(|c| frust::authoring::build_child(&cancel_view::<State>(c.clone()), ctx));
        CupertinoActionSheetWidget {
            actions,
            cancel,
            controller: self.controller.clone(),
            main_rect: Rect::ZERO,
            action_rects: Vec::new(),
            cancel_rect: None,
            captured: false,
            popped: false,
            appear: AppearFocus::new(),
            focus_scope: FocusScopeKey::new(),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut CupertinoActionSheetWidget<State>,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        element.controller = self.controller.clone();
        let common = prev.actions.len().min(self.actions.len());
        for i in 0..common {
            flags |= frust::authoring::rebuild_child(
                &action_label_view::<State>(&prev.actions[i]),
                &action_label_view::<State>(&self.actions[i]),
                &mut element.actions[i],
                ctx,
            );
        }
        if let (Some(pc), Some(nc), Some(elem_c)) =
            (&prev.cancel, &self.cancel, element.cancel.as_mut())
        {
            flags |= frust::authoring::rebuild_child(
                &cancel_view::<State>(pc.clone()),
                &cancel_view::<State>(nc.clone()),
                elem_c,
                ctx,
            );
        }
        flags
    }

    fn teardown(&self, element: &mut CupertinoActionSheetWidget<State>, ctx: &mut BuildCtx<'_>) {
        for (a, pod) in self.actions.iter().zip(element.actions.iter_mut()) {
            frust::authoring::teardown_child(&action_label_view::<State>(a), pod, ctx);
        }
        if let (Some(c), Some(elem_c)) = (&self.cancel, element.cancel.as_mut()) {
            frust::authoring::teardown_child(&cancel_view::<State>(c.clone()), elem_c, ctx);
        }
    }
}

impl<State: 'static> Widget for CupertinoActionSheetWidget<State> {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let full = bc.max();
        let panel_w = (full.width - 2.0 * SIDE_MARGIN).max(0.0);
        let panel_x = SIDE_MARGIN;
        let row_bc = BoxConstraints::loose(Size::new(panel_w, ROW_H));

        for pod in &mut self.actions {
            pod.layout_child(ctx, &row_bc);
        }
        if let Some(c) = self.cancel.as_mut() {
            c.layout_child(ctx, &row_bc);
        }

        // Cancel block hugs the bottom; the main panel sits above it.
        let (cancel_top, main_bottom) = if self.cancel.is_some() {
            let cancel_bottom = full.height - BOTTOM_MARGIN;
            let cancel_top = cancel_bottom - ROW_H;
            self.cancel_rect = Some(Rect::new(
                panel_x,
                cancel_top,
                panel_x + panel_w,
                cancel_bottom,
            ));
            (cancel_top, cancel_top - BLOCK_GAP)
        } else {
            self.cancel_rect = None;
            (0.0, full.height - BOTTOM_MARGIN)
        };
        let _ = cancel_top;

        let main_h = self.actions.len() as f64 * ROW_H;
        let main_top = main_bottom - main_h;
        self.main_rect = Rect::new(panel_x, main_top, panel_x + panel_w, main_bottom);

        // Action rows stacked top-to-bottom in the main panel; center labels.
        self.action_rects.clear();
        for (i, pod) in self.actions.iter_mut().enumerate() {
            let row_y = main_top + i as f64 * ROW_H;
            let rect = Rect::new(panel_x, row_y, panel_x + panel_w, row_y + ROW_H);
            let ls = pod.size();
            pod.set_origin(Point::new(
                panel_x + (panel_w - ls.width) / 2.0,
                row_y + (ROW_H - ls.height) / 2.0,
            ));
            self.action_rects.push(rect);
        }

        // Center the cancel label in its block.
        if let (Some(c), Some(rect)) = (self.cancel.as_mut(), self.cancel_rect) {
            let ls = c.size();
            c.set_origin(Point::new(
                panel_x + (panel_w - ls.width) / 2.0,
                rect.y0 + (ROW_H - ls.height) / 2.0,
            ));
        }

        bc.constrain(full)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        // Before anything paints: the scope first, so it records the opener,
        // then the host's own bind, so the sheet holds the keys from its
        // first frames. The scope is held for as long as the page paints —
        // through the navigator's exit too — so it closes once that page is
        // gone and the opener is back in the traversal walk; the session
        // itself is dropped as the sheet pops.
        ctx.register_focus_scope(self.focus_scope);
        self.appear.paint(ctx, !self.popped);
        let theme = Theme::from_paint_ctx(ctx);
        let scrim_base = theme.map(|t| t.scheme().scrim).unwrap_or(Color::BLACK);

        let origin = ctx.origin();
        let size = ctx.size();
        // Page-owned scrim (mechanism unchanged — restyled values only, per
        // the module docs; SlideUp does not fade layers — see the module docs).
        scene.fill_rect(origin, size, with_alpha(scrim_base, SCRIM_ALPHA));

        let panel_radius = resolve_panel_radius(theme);
        let chrome = theme.map(resolve_chrome);

        match chrome {
            Some(material) if !material.is_opaque() => {
                let theme = theme.expect("chrome resolved from a threaded theme");
                paint_glass_panel(
                    scene,
                    origin,
                    self.main_rect,
                    panel_radius,
                    theme,
                    material,
                    &self.action_rects,
                );
                if let Some(rect) = self.cancel_rect {
                    paint_glass_panel(
                        scene,
                        origin,
                        rect,
                        panel_radius,
                        theme,
                        material,
                        std::slice::from_ref(&rect),
                    );
                }
            }
            _ => {
                // No theme, or an opaque-chrome (Material-baseline) theme:
                // the pre-26 single flat fill + hairline-separated rows.
                let panel_fill = theme
                    .map(|t| t.scheme().surface_container_high)
                    .unwrap_or(PANEL_FILL);
                let separator = theme
                    .map(|t| t.scheme().outline_variant)
                    .unwrap_or(SEPARATOR);

                let main_origin =
                    Point::new(origin.x + self.main_rect.x0, origin.y + self.main_rect.y0);
                scene.fill_rounded_rect(
                    main_origin,
                    Size::new(self.main_rect.width(), self.main_rect.height()),
                    panel_radius,
                    panel_fill,
                );
                // Hairlines between action rows (skip the first row's top).
                for rect in self.action_rects.iter().skip(1) {
                    let y = origin.y + rect.y0 + HAIRLINE_W / 2.0;
                    scene.stroke_line(
                        Point::new(origin.x + rect.x0, y),
                        Point::new(origin.x + rect.x1, y),
                        HAIRLINE_W,
                        separator,
                    );
                }

                // Separate cancel block.
                if let Some(rect) = self.cancel_rect {
                    let c_origin = Point::new(origin.x + rect.x0, origin.y + rect.y0);
                    scene.fill_rounded_rect(
                        c_origin,
                        Size::new(rect.width(), rect.height()),
                        panel_radius,
                        panel_fill,
                    );
                }
            }
        }

        for pod in &mut self.actions {
            pod.paint_child(ctx, scene);
        }
        if let Some(c) = self.cancel.as_mut() {
            c.paint_child(ctx, scene);
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // Escape (focused from the first frames) dismisses through the same
        // `controller.pop()` path as a scrim tap / cancel row — see the
        // module docs' Keyboard operability note.
        if let InputEvent::Key(key_event) = event {
            if key_event.key == Key::Named(NamedKey::Escape) {
                self.popped = true;
                self.controller.pop();
                ctx.request_redraw();
                return EventResult::Handled;
            }
            return EventResult::Ignored;
        }
        let InputEvent::Pointer(p) = event else {
            return EventResult::Ignored;
        };
        match p.phase {
            PointerPhase::Down => {
                // Claim focus on every Down anywhere in the action sheet.
                // Load-bearing: the root treats a Down that bubbles no claim
                // as a blur (`release_focus_session` drops focus + IME
                // state), so the re-claim is what keeps the session alive
                // while this sheet is up. Re-claiming while already focused
                // is a change-guarded no-op (no generation bump) — do not
                // add a claim-once guard, it kills the session on the second
                // tap.
                ctx.request_focus();
                // The barrier swallows a secondary press like every other one —
                // it blocks the page behind it whatever button pressed — but it
                // arms nothing, so a right-click can neither pick an action row
                // nor dismiss. (The focus re-claim above stays button-agnostic:
                // any `Down` bubbling no claim is a blur at the root.)
                if !presses(p) {
                    return EventResult::Handled;
                }
                self.captured = true;
                ctx.capture_pointer();
                EventResult::Handled
            }
            PointerPhase::Move => {
                if !self.captured {
                    return EventResult::Ignored;
                }
                EventResult::Handled
            }
            PointerPhase::Up => {
                if !self.captured {
                    return EventResult::Ignored;
                }
                self.captured = false;
                let pos = p.position;
                if let Some(idx) = self.action_rects.iter().position(|r| r.contains(pos)) {
                    self.popped = true;
                    self.controller.pop_with_result(PopResult::of(idx));
                    ctx.request_redraw();
                } else if self.cancel_rect.map(|r| r.contains(pos)).unwrap_or(false) {
                    // Cancel row → dismiss (empty result).
                    self.popped = true;
                    self.controller.pop();
                    ctx.request_redraw();
                } else if !self.main_rect.contains(pos) {
                    // Scrim tap → dismiss.
                    self.popped = true;
                    self.controller.pop();
                    ctx.request_redraw();
                }
                EventResult::Handled
            }
            PointerPhase::Cancel => {
                self.captured = false;
                EventResult::Handled
            }
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let actions = &self.actions;
        let cancel = &self.cancel;
        // An action sheet reads to a screen reader like a menu of choices.
        ctx.push_container(
            Role::Menu,
            |_| {},
            |ctx| {
                for pod in actions {
                    pod.semantics_child(ctx);
                }
                if let Some(c) = cancel {
                    c.semantics_child(ctx);
                }
            },
        );
    }

    frust::authoring::visit_children!(actions, cancel);
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::FrameTime;
    use frust::NavigatorView;
    use frust::authoring::{KeyEvent, Modifiers, PointerButton, PointerEvent};
    use frust_core::RenderRoot;
    use frust_widgets::navigator;
    use std::any::Any;

    const WINDOW: Size = Size::new(400.0, 800.0);

    fn ft_secs(s: f64) -> FrameTime {
        FrameTime::from_nanos((s * 1_000_000_000.0) as u64)
    }

    fn escape_event() -> InputEvent {
        InputEvent::Key(KeyEvent {
            key: Key::Named(NamedKey::Escape),
            modifiers: Modifiers::default(),
            repeat: false,
        })
    }

    fn sheet_view() -> CupertinoActionSheetView<()> {
        CupertinoActionSheetView {
            actions: vec![
                action("Save"),
                action("Delete").style(CupertinoActionStyle::Destructive),
            ],
            cancel: Some("Cancel".into()),
            controller: NavigatorController::new(),
        }
    }

    fn build(view: &CupertinoActionSheetView<()>) -> CupertinoActionSheetWidget<()> {
        let mut counter = 0u64;
        View::<()>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn layout(w: &mut CupertinoActionSheetWidget<()>, window: Size) {
        let mut tcx = frust::authoring::text::TextContext::new();
        let mut lctx = LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), None);
        w.layout(&mut lctx, &BoxConstraints::tight(window));
    }

    /// Records filled rounded rects, shadows, and stroked paths — enough to
    /// assert both glass panels' fill stacks, hairlines, and nested
    /// concentric-radius button capsules reach paint.
    #[derive(Default)]
    struct Recorder {
        rrects: Vec<(Point, Size, f64, Color)>,
        shadows: Vec<(Point, Size, f64, f64, Color)>,
        strokes: Vec<(Point, f64, Color)>,
    }
    impl PaintScene for Recorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, o: Point, s: Size, radius: f64, color: Color) {
            self.rrects.push((o, s, radius, color));
        }
        fn draw_shadow(&mut self, o: Point, s: Size, radius: f64, std_dev: f64, color: Color) {
            self.shadows.push((o, s, radius, std_dev, color));
        }
        fn stroke_path(
            &mut self,
            origin: Point,
            _path: &kurbo::BezPath,
            width: f64,
            brush: &Brush,
        ) {
            if let Brush::Solid(color) = brush {
                self.strokes.push((origin, width, *color));
            }
        }
    }

    fn paint_with_theme(
        w: &mut CupertinoActionSheetWidget<()>,
        window: Size,
        theme: Option<&Theme>,
    ) -> Recorder {
        let mut rec = Recorder::default();
        let mut pctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, window).with_theme(t),
            None => PaintCtx::new(Point::ZERO, window),
        };
        w.paint(&mut pctx, &mut rec);
        rec
    }

    #[test]
    fn glass_chrome_theme_paints_both_panels_fill_stack_hairline_and_shadow() {
        let theme = crate::baseline();
        let mut w = build(&sheet_view());
        layout(&mut w, WINDOW);
        let rec = paint_with_theme(&mut w, WINDOW, Some(&theme));

        let radius = resolve_panel_radius(Some(&theme));
        for wash in &theme.glass.chrome.fills_light {
            // Each wash paints on the main panel *and* the cancel block —
            // two matching rounded rects per wash color.
            let count = rec
                .rrects
                .iter()
                .filter(|(_, _, r, c)| *r == radius && *c == wash.color)
                .count();
            assert_eq!(
                count, 2,
                "wash {:?} reaches both the main panel and the cancel block",
                wash
            );
        }
        assert!(
            rec.strokes.len() >= 2,
            "both panels stroke their own specular hairline"
        );
        assert!(
            rec.shadows.len() >= 2,
            "both panels paint their own drop shadow"
        );
    }

    #[test]
    fn nested_row_capsule_radius_is_concentric_with_its_panel() {
        let theme = crate::baseline();
        let mut w = build(&sheet_view());
        layout(&mut w, WINDOW);
        let rec = paint_with_theme(&mut w, WINDOW, Some(&theme));

        let panel_radius = resolve_panel_radius(Some(&theme));
        let expected = ShapeScale::concentric_inner(panel_radius, BUTTON_INSET);
        assert!(expected < panel_radius);
        assert!(
            rec.rrects
                .iter()
                .any(|(_, _, r, _)| (*r - expected).abs() < 1e-9),
            "a nested row capsule (action row or cancel row) paints at the \
             concentric-inner radius"
        );
    }

    #[test]
    fn opaque_material_theme_keeps_the_pre_26_flat_panels() {
        let theme = Theme::neutral();
        let mut w = build(&sheet_view());
        layout(&mut w, WINDOW);
        let rec = paint_with_theme(&mut w, WINDOW, Some(&theme));

        assert!(theme.glass.chrome.is_opaque());
        // One flat fill for the main panel, one for the cancel block — no
        // chrome washes or nested capsules.
        assert_eq!(rec.rrects.len(), 2);
        assert!(
            rec.rrects
                .iter()
                .all(|(_, _, _, c)| *c == theme.scheme().surface_container_high)
        );
        assert!(
            rec.shadows.is_empty(),
            "the opaque path paints no glass shadow"
        );
    }

    #[test]
    fn unthemed_paint_keeps_the_pre_26_flat_panels() {
        let mut w = build(&sheet_view());
        layout(&mut w, WINDOW);
        let rec = paint_with_theme(&mut w, WINDOW, None);

        assert_eq!(
            rec.rrects.len(),
            2,
            "one flat fill per panel, unthemed fallback"
        );
        assert!(
            rec.rrects
                .iter()
                .all(|(_, _, r, c)| *r == PANEL_RADIUS && *c == PANEL_FILL)
        );
    }

    #[test]
    fn panels_anchor_to_the_bottom_with_cancel_below_actions() {
        let mut w = build(&sheet_view());
        layout(&mut w, WINDOW);
        assert_eq!(w.action_rects.len(), 2);
        let cancel = w.cancel_rect.expect("cancel block present");
        // Cancel sits below the main panel.
        assert!(cancel.y0 > w.main_rect.y1 - 1e-6);
        // Cancel bottom respects the bottom margin.
        assert!((cancel.y1 - (WINDOW.height - BOTTOM_MARGIN)).abs() < 1e-6);
        // The whole sheet hugs the bottom half of the window.
        assert!(w.main_rect.y0 > WINDOW.height / 2.0);
    }

    #[test]
    fn panel_width_respects_side_margins() {
        let mut w = build(&sheet_view());
        layout(&mut w, WINDOW);
        assert!((w.main_rect.width() - (WINDOW.width - 2.0 * SIDE_MARGIN)).abs() < 1e-6);
        assert_eq!(w.main_rect.x0, SIDE_MARGIN);
    }

    // --- Modal wiring through a real navigator (mirrors alert_dialog's
    //     harness), settling the entering SlideUp transition first. ---

    #[derive(Default)]
    struct SheetState {
        calls: u32,
        received: Option<usize>,
    }

    struct Harness {
        root: RenderRoot<SheetState, NavigatorView<SheetState>>,
        controller: NavigatorController<SheetState>,
        state: SheetState,
        tcx: frust::authoring::text::TextContext,
        probe: CupertinoActionSheetWidget<()>,
        /// The base page's focusable control, when a test asks for one.
        opener: Option<frust::FocusHandle>,
        /// The clock [`Harness::frames`] advances.
        clock: f64,
    }

    impl Harness {
        fn new() -> Self {
            let controller: NavigatorController<SheetState> = NavigatorController::new();
            let root: RenderRoot<SheetState, NavigatorView<SheetState>> = RenderRoot::new();
            let mut probe = build(&sheet_view());
            let mut tcx = frust::authoring::text::TextContext::new();
            let mut lctx = LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), None);
            probe.layout(&mut lctx, &BoxConstraints::tight(WINDOW));
            Harness {
                root,
                controller,
                state: SheetState::default(),
                tcx: frust::authoring::text::TextContext::new(),
                probe,
                opener: None,
                clock: 2.0,
            }
        }

        fn app(&self) -> impl FnMut(&mut SheetState) -> NavigatorView<SheetState> + use<> {
            let ctrl = self.controller.clone();
            let opener = self.opener.clone();
            move |_: &mut SheetState| {
                let opener = opener.clone();
                navigator(&ctrl, move || match &opener {
                    Some(handle) => frust::authoring::any::<SheetState, _>(Opener(handle.clone())),
                    None => frust::authoring::any::<SheetState, _>(frust::text("base").size(17.0)),
                })
            }
        }

        /// Frames on a clock that keeps moving: past the navigator's exit and
        /// the rebuild a focus grant or return is owed to.
        fn frames(&mut self) {
            for _ in 0..10 {
                self.clock += 0.25;
                let mut scene = frust_widgets::test_support::RecordingScene::default();
                self.root.paint(&mut scene, ft_secs(self.clock));
                self.rebuild_layout();
                self.root
                    .event(&mut self.state, &Self::ev(PointerPhase::Move, 1.0, 1.0));
            }
        }

        fn rebuild_layout(&mut self) {
            let mut app = self.app();
            self.root.rebuild(&mut app, &mut self.state);
            self.root
                .layout_with_text(WINDOW, &mut self.tcx as &mut dyn Any);
        }

        fn show(&mut self) {
            self.rebuild_layout();
            show_action_sheet(
                &self.controller,
                vec![
                    action("Save"),
                    action("Delete").style(CupertinoActionStyle::Destructive),
                ],
                Some("Cancel".into()),
                |s: &mut SheetState, r: PopResult| {
                    s.calls += 1;
                    if let Some(i) = r.take::<usize>() {
                        s.received = Some(i);
                    }
                },
            );
            self.rebuild_layout();
        }

        fn settle(&mut self) {
            let mut scene = frust_widgets::test_support::RecordingScene::default();
            self.root.paint(&mut scene, ft_secs(0.0));
            self.root.paint(&mut scene, ft_secs(1.0));
            self.rebuild_layout();
        }

        fn ev(phase: PointerPhase, x: f64, y: f64) -> InputEvent {
            InputEvent::Pointer(PointerEvent {
                phase,
                position: Point::new(x, y),
                button: PointerButton::Primary,
            })
        }

        fn tap(&mut self, x: f64, y: f64) {
            self.root
                .event(&mut self.state, &Self::ev(PointerPhase::Down, x, y));
            self.root
                .event(&mut self.state, &Self::ev(PointerPhase::Up, x, y));
        }

        fn drain(&mut self) {
            self.rebuild_layout();
            self.root
                .event(&mut self.state, &Self::ev(PointerPhase::Move, 1.0, 1.0));
        }

        fn action_center(&self, idx: usize) -> (f64, f64) {
            let r = self.probe.action_rects[idx];
            ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0)
        }

        fn cancel_center(&self) -> (f64, f64) {
            let r = self.probe.cancel_rect.unwrap();
            ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0)
        }
    }

    #[test]
    fn action_tap_pops_with_its_index() {
        let mut h = Harness::new();
        h.show();
        h.settle();
        let (cx, cy) = h.action_center(1);
        h.tap(cx, cy);
        h.drain();
        assert_eq!(h.state.calls, 1);
        assert_eq!(h.state.received, Some(1));
    }

    #[test]
    fn cancel_tap_dismisses() {
        let mut h = Harness::new();
        h.show();
        h.settle();
        let (cx, cy) = h.cancel_center();
        h.tap(cx, cy);
        h.drain();
        assert_eq!(h.state.calls, 1, "cancel pops the sheet");
        assert_eq!(h.state.received, None, "cancel carries no action index");
    }

    #[test]
    fn scrim_tap_dismisses() {
        let mut h = Harness::new();
        h.show();
        h.settle();
        // Top-left corner — above the bottom-anchored sheet.
        h.tap(5.0, 5.0);
        h.drain();
        assert_eq!(h.state.calls, 1);
        assert_eq!(h.state.received, None);
    }

    // --- Focus + Escape opt-in. ---

    #[test]
    fn escape_after_a_press_claims_focus_and_dismisses() {
        let mut h = Harness::new();
        h.show();
        h.settle();
        // A bare `Down` on the top-left scrim claims focus; only the matching
        // `Up` decides dismissal, so this alone does not dismiss.
        h.root
            .event(&mut h.state, &Harness::ev(PointerPhase::Down, 5.0, 5.0));
        h.drain();
        assert_eq!(h.state.calls, 0, "a bare Down does not dismiss");

        // Escape now reaches the focused sheet and dismisses it, the same
        // dismiss path as a scrim tap / cancel row.
        h.root.event(&mut h.state, &escape_event());
        h.drain();
        assert_eq!(h.state.calls, 1, "Escape dismisses the focused sheet");
        assert_eq!(h.state.received, None, "Escape carries no action index");
    }

    /// A full-window focusable leaf bound to `handle`: the control a modal is
    /// opened over. A press claims focus.
    struct Opener(frust::FocusHandle);
    struct OpenerW(frust::FocusHandle);
    impl<S: 'static> View<S> for Opener {
        type Element = OpenerW;
        fn build(&self, _c: &mut BuildCtx<'_>) -> OpenerW {
            OpenerW(self.0.clone())
        }
        fn rebuild(&self, _p: &Self, _e: &mut OpenerW, _c: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }
    impl Widget for OpenerW {
        fn layout(&mut self, _c: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
            ctx.bind_focus_handle(&self.0);
        }
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            if matches!(event, InputEvent::Pointer(p) if p.phase == PointerPhase::Down) {
                ctx.request_focus();
                return EventResult::Handled;
            }
            EventResult::Ignored
        }
        fn is_focusable(&self) -> bool {
            true
        }
    }

    #[test]
    fn escape_dismisses_action_sheet_with_no_pointer_interaction() {
        let mut h = Harness::new();
        h.show();
        h.settle();
        h.frames();
        assert!(h.root.is_focus_active(), "the sheet took the session");
        // No press anywhere: the sheet holds the keys from its first frames.
        h.root.event(&mut h.state, &escape_event());
        h.drain();
        assert_eq!(h.state.calls, 1, "one Escape dismissed it");
        assert_eq!(h.state.received, None, "Escape carries no action index");
    }

    /// The action rows are labels, not Tab stops, so a Tab finds no control
    /// inside to land on: the session stays on the sheet, and Escape still
    /// dismisses it.
    #[test]
    fn escape_dismisses_action_sheet_after_a_tab() {
        let opener = frust::FocusHandle::new();
        let mut h = Harness::new();
        h.opener = Some(opener.clone());
        h.frames();
        h.show();
        h.frames();
        let tab = InputEvent::Key(KeyEvent {
            key: Key::Named(NamedKey::Tab),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        h.root.event(&mut h.state, &tab);
        h.frames();
        assert!(h.root.is_focus_active(), "the session stayed inside");
        assert!(!opener.is_focused(), "and never reached the page behind");
        h.root.event(&mut h.state, &escape_event());
        h.drain();
        assert_eq!(h.state.calls, 1, "one Escape after the Tab dismissed it");
        assert_eq!(h.state.received, None, "Escape carries no action index");
    }

    #[test]
    fn focus_returns_to_the_opener_when_action_sheet_closes() {
        let opener = frust::FocusHandle::new();
        let mut h = Harness::new();
        h.opener = Some(opener.clone());
        h.frames();
        h.tap(5.0, 5.0);
        h.frames();
        assert!(opener.is_focused(), "the opener holds the session");
        h.show();
        h.frames();
        assert!(!opener.is_focused(), "the sheet took the session");
        h.root.event(&mut h.state, &escape_event());
        h.frames();
        assert_eq!(h.state.calls, 1);
        assert!(opener.is_focused(), "and handed it back as it left");
    }

    #[test]
    fn a_down_reclaims_focus_after_an_external_blur() {
        use frust::authoring::ChildPod;

        let view = sheet_view();
        let w = build(&view);
        let mut pod = ChildPod::new(Box::new(w));
        let mut tcx = frust::authoring::text::TextContext::new();
        let mut lctx = LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), None);
        pod.layout_child(&mut lctx, &BoxConstraints::tight(WINDOW));

        let mut dummy = ();
        {
            let s: &mut dyn Any = &mut dummy;
            let mut ctx = EventCtx::new(s, Point::ZERO, WINDOW);
            pod.event_child(&mut ctx, &Harness::ev(PointerPhase::Down, 5.0, 5.0));
        }
        assert!(pod.is_focused(), "the first Down claims focus");
        {
            let s: &mut dyn Any = &mut dummy;
            let mut ctx = EventCtx::new(s, Point::ZERO, WINDOW);
            pod.event_child(&mut ctx, &Harness::ev(PointerPhase::Up, 5.0, 5.0));
        }

        // Simulate an external blur (mirrors the root's own `Down`-with-no-
        // claim release path) so the second Down's own re-claim is what's
        // under test, not a leftover flag.
        pod.set_focused(false);
        {
            let s: &mut dyn Any = &mut dummy;
            let mut ctx = EventCtx::new(s, Point::ZERO, WINDOW);
            pod.event_child(&mut ctx, &Harness::ev(PointerPhase::Down, 5.0, 5.0));
        }
        assert!(
            pod.is_focused(),
            "a second Down must re-claim focus after an external blur — this is what \
             keeps the root's focus/IME session alive while the sheet is up"
        );
    }

    #[test]
    fn semantics_is_a_menu_container() {
        fn logic(_s: &mut ()) -> CupertinoActionSheetView<()> {
            sheet_view()
        }
        let mut root: RenderRoot<(), CupertinoActionSheetView<()>> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = frust::authoring::text::TextContext::new();
        root.layout_with_text(WINDOW, &mut tcx as &mut dyn Any);
        let update = root.semantics();
        assert!(
            update.nodes.iter().any(|(_, n)| n.role() == Role::Menu),
            "a Menu container node is contributed"
        );
    }

    // --- Render-time typeface identity: action/cancel rows follow the theme.
    //     Every row here shares `super::alert_dialog::action_label_view`'s
    //     single `bodyLarge` role (the cancel row reuses it too — see
    //     `cancel_view`), so the sheet's full fixture (2 actions + cancel)
    //     needs no isolation: every run must resolve the same probe face.

    #[test]
    fn action_and_cancel_rows_paint_in_the_themes_body_large_family() {
        use crate::tokens::typeface_probe::{TUFFY, assert_paints_only_in, baseline_with_family};
        let theme = baseline_with_family(|scale, family| scale.body_large.family = family, "Tuffy");
        assert_paints_only_in(
            "the action sheet's action/cancel rows",
            |_: &mut ()| sheet_view(),
            theme,
            &[TUFFY],
            WINDOW,
            TUFFY,
        );
    }

    #[test]
    fn action_and_cancel_rows_follow_a_live_theme_family_change() {
        use crate::tokens::typeface_probe::{
            TUFFY, TUFFY_AS_HELVETICA, assert_paints_only_in, baseline_with_family,
        };
        let faces = [TUFFY, TUFFY_AS_HELVETICA];

        let tuffy_theme =
            baseline_with_family(|scale, family| scale.body_large.family = family, "Tuffy");
        assert_paints_only_in(
            "the action sheet's action/cancel rows",
            |_: &mut ()| sheet_view(),
            tuffy_theme,
            &faces,
            WINDOW,
            TUFFY,
        );

        let helvetica_theme = baseline_with_family(
            |scale, family| scale.body_large.family = family,
            "Helvetica",
        );
        assert_paints_only_in(
            "the action sheet's action/cancel rows",
            |_: &mut ()| sheet_view(),
            helvetica_theme,
            &faces,
            WINDOW,
            TUFFY_AS_HELVETICA,
        );
    }
}
