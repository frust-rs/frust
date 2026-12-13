//! Key capture: two minimal custom widgets that take hardware keys while they
//! hold an IME connection, shown on the Keys page for the device gate.
//!
//! Both widgets request focus on a pointer `Down`, publish an active
//! [`ImeState`] (default keyboard hints), and keep the editing state the
//! platform sends through [`ImeEvent::ApplyEditingState`]. They differ in one
//! thing only: `capture-handles` returns [`EventResult::Handled`] for every
//! key and key-up, `capture-declines` returns [`EventResult::Ignored`].
//!
//! Each widget keeps a numbered rolling log (the last [`LOG_CAPACITY`] entries)
//! that is shown as page text and mirrored through `log::info!` with the
//! `frust-gate key-capture` prefix:
//!
//! - `<name>:focus`
//! - `<name>:kd:<key token>:<modifier token>[:rep]` / `<name>:ku:...`
//! - `<name>:ime:<text>:<base>,<extent>`

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use frust::authoring::text::{
    FontFamily, GenericSlot, LineHeight, TextContext, TextLayout, TextStyle,
};
use frust::authoring::{
    BoxConstraints, BuildCtx, ChangeFlags, EditingState, EventCtx, EventResult, ImeEvent, ImeState,
    InputEvent, Key, LayoutCtx, Modifiers, PaintCtx, PaintScene, Point, PointerPhase, Rect, Size,
    View, Widget,
};
use frust::{
    Axis, Color, Component, FlexChild, FlexView, Get, RwSignal, Set, Theme, Update, inflexible,
    text, text_input, use_context,
};

use super::keys::{key_token, mods_token};

/// How many log entries each widget keeps.
pub const LOG_CAPACITY: usize = 12;

/// Prefix of every mirrored `log::info!` line.
pub const LOG_PREFIX: &str = "frust-gate key-capture";

/// Name of the widget that handles every key.
pub const HANDLES: &str = "capture-handles";

/// Name of the widget that declines every key.
pub const DECLINES: &str = "capture-declines";

const WIDGET_HEIGHT: f64 = 64.0;
const FALLBACK_WIDTH: f64 = 320.0;
const RADIUS: f64 = 10.0;
const RING: f64 = 2.0;
const LABEL_PAD: f64 = 10.0;
const LABEL_SIZE: f32 = 13.0;
const LABEL_INK: Color = Color::from_rgb8(0xE6, 0xE8, 0xEA);
const FILL: Color = Color::from_rgb8(0x1C, 0x2A, 0x3A);
const FOCUS_RING: Color = Color::from_rgb8(0x7F, 0xD1, 0xFF);
const BLUR_RING: Color = Color::from_rgb8(0x44, 0x4A, 0x52);
const BLOCK_GAP: f64 = 8.0;

// ---------------------------------------------------------------------------
// Log (pure)
// ---------------------------------------------------------------------------

/// Whether a key event is a press or a release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPhase {
    Down,
    Up,
}

/// The focus entry body.
pub fn focus_entry(name: &str) -> String {
    format!("{name}:focus")
}

/// A key entry body: `<name>:<kd|ku>:<key token>:<modifier token>[:rep]`.
pub fn key_entry(name: &str, phase: KeyPhase, key: &Key, mods: Modifiers, repeat: bool) -> String {
    let phase = match phase {
        KeyPhase::Down => "kd",
        KeyPhase::Up => "ku",
    };
    let rep = if repeat { ":rep" } else { "" };
    format!(
        "{name}:{phase}:{}:{}{rep}",
        key_token(key),
        mods_token(mods)
    )
}

/// An IME entry body: `<name>:ime:<text>:<base>,<extent>`.
pub fn ime_entry(name: &str, state: &EditingState) -> String {
    format!(
        "{name}:ime:{}:{},{}",
        state.text, state.selection_base, state.selection_extent
    )
}

/// One numbered line, as shown on the page and mirrored to the log.
pub fn numbered(n: u64, body: &str) -> String {
    format!("{n} {body}")
}

/// A widget's rolling log: numbered entries, oldest dropped past
/// [`LOG_CAPACITY`].
#[derive(Debug, Default)]
pub struct CaptureLog {
    next: u64,
    lines: VecDeque<String>,
}

impl CaptureLog {
    /// An empty log; the first entry is numbered 1.
    pub fn new() -> Self {
        Self::default()
    }

    /// Append an entry and return its numbered line.
    pub fn push(&mut self, body: &str) -> String {
        self.next += 1;
        let line = numbered(self.next, body);
        if self.lines.len() == LOG_CAPACITY {
            self.lines.pop_front();
        }
        self.lines.push_back(line.clone());
        line
    }

    /// Number of retained entries.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Whether nothing was logged yet.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The retained entries, oldest first, one per line.
    pub fn text(&self) -> String {
        if self.lines.is_empty() {
            return "(no events yet)".to_string();
        }
        self.lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// What a widget answers for a key event.
pub fn key_result(handles: bool) -> EventResult {
    if handles {
        EventResult::Handled
    } else {
        EventResult::Ignored
    }
}

// ---------------------------------------------------------------------------
// View / Widget
// ---------------------------------------------------------------------------

/// The declarative half of one capture widget.
pub struct CaptureView {
    name: &'static str,
    handles: bool,
    log: Rc<RefCell<CaptureLog>>,
    bump: RwSignal<u64>,
}

/// The retained capture widget: an IME client that takes keys.
pub struct CaptureWidget {
    name: &'static str,
    handles: bool,
    log: Rc<RefCell<CaptureLog>>,
    bump: RwSignal<u64>,
    editing: EditingState,
    paint_origin: Point,
    shaped: Option<Size>,
    label: Option<TextLayout>,
}

impl<State: 'static> View<State> for CaptureView {
    type Element = CaptureWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> CaptureWidget {
        CaptureWidget {
            name: self.name,
            handles: self.handles,
            log: Rc::clone(&self.log),
            bump: self.bump,
            editing: EditingState::default(),
            paint_origin: Point::ZERO,
            shaped: None,
            label: None,
        }
    }

    fn rebuild(
        &self,
        _prev: &Self,
        _element: &mut CaptureWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

impl CaptureWidget {
    fn record(&self, body: &str) {
        let line = self.log.borrow_mut().push(body);
        log::info!("{LOG_PREFIX} {line}");
        self.bump.update(|g| *g += 1);
    }

    fn publish(&self, ctx: &mut EventCtx) {
        let x = self.paint_origin.x + LABEL_PAD;
        let y = self.paint_origin.y + LABEL_PAD;
        ctx.publish_ime_state(ImeState {
            active: true,
            editing: self.editing.clone(),
            caret: Some(Rect::new(x, y, x + 1.0, y + 24.0)),
            ..ImeState::default()
        });
    }

    fn on_key(&self, phase: KeyPhase, key: &Key, mods: Modifiers, repeat: bool) -> EventResult {
        self.record(&key_entry(self.name, phase, key, mods, repeat));
        key_result(self.handles)
    }
}

impl Widget for CaptureWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let width = if bc.max().width.is_finite() {
            bc.max().width
        } else {
            FALLBACK_WIDTH
        };
        let size = bc.constrain(Size::new(width, WIDGET_HEIGHT));
        if self.shaped != Some(size) {
            let style = TextStyle::new(LABEL_SIZE, LABEL_INK)
                .with_family(mono())
                .with_line_height(LineHeight::FontSizeRelative(1.25));
            let caption = if self.handles {
                "capture-handles\ntap, then type (Handled)"
            } else {
                "capture-declines\ntap, then type (Ignored)"
            };
            self.label = Some(
                ctx.text_context::<TextContext>()
                    .layout(caption, &style, None),
            );
            self.shaped = Some(size);
        }
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let origin = ctx.origin();
        let size = ctx.size();
        self.paint_origin = origin;
        let ring = if ctx.has_focus() {
            FOCUS_RING
        } else {
            BLUR_RING
        };
        scene.fill_rounded_rect(origin, size, RADIUS, ring);
        let inner = Rect::new(
            origin.x,
            origin.y,
            origin.x + size.width,
            origin.y + size.height,
        )
        .inset(-RING);
        scene.fill_rounded_rect(
            inner.origin(),
            Size::new(inner.width().max(0.0), inner.height().max(0.0)),
            RADIUS,
            FILL,
        );
        if let Some(label) = &self.label {
            let at = Point::new(inner.x0 + LABEL_PAD, inner.y0 + LABEL_PAD);
            for run in label.to_scene_runs(at) {
                scene.draw_glyph_run(run);
            }
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Pointer(p) => {
                if p.phase != PointerPhase::Down {
                    return EventResult::Ignored;
                }
                let size = ctx.size();
                if p.position.x < 0.0
                    || p.position.y < 0.0
                    || p.position.x >= size.width
                    || p.position.y >= size.height
                {
                    return EventResult::Ignored;
                }
                ctx.request_focus();
                self.publish(ctx);
                self.record(&focus_entry(self.name));
                ctx.request_redraw();
                EventResult::Handled
            }
            InputEvent::Key(k) => self.on_key(KeyPhase::Down, &k.key, k.modifiers, k.repeat),
            InputEvent::KeyUp(k) => self.on_key(KeyPhase::Up, &k.key, k.modifiers, k.repeat),
            InputEvent::Ime(ImeEvent::ApplyEditingState(state)) => {
                self.editing = state.clone();
                self.record(&ime_entry(self.name, state));
                self.publish(ctx);
                EventResult::Handled
            }
            _ => EventResult::Ignored,
        }
    }
}

fn mono() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

fn accent() -> Color {
    use_context::<Theme>()
        .unwrap_or_else(frust_material::baseline)
        .scheme()
        .primary
}

fn muted() -> Color {
    use_context::<Theme>()
        .unwrap_or_else(frust_material::baseline)
        .scheme()
        .on_surface_variant
}

// ---------------------------------------------------------------------------
// Component
// ---------------------------------------------------------------------------

/// The "Key capture" block of the Keys page. Mount with
/// `component(KeyCapture)`.
pub struct KeyCapture;

/// [`KeyCapture`]'s retained state.
pub struct KeyCaptureState {
    generation: RwSignal<u64>,
    handles_log: Rc<RefCell<CaptureLog>>,
    declines_log: Rc<RefCell<CaptureLog>>,
    stock_a: RwSignal<String>,
    stock_b: RwSignal<String>,
}

impl Component for KeyCapture {
    type State = KeyCaptureState;

    fn init(&self) -> KeyCaptureState {
        KeyCaptureState {
            generation: RwSignal::new(0),
            handles_log: Rc::new(RefCell::new(CaptureLog::new())),
            declines_log: Rc::new(RefCell::new(CaptureLog::new())),
            stock_a: RwSignal::new(String::new()),
            stock_b: RwSignal::new(String::new()),
        }
    }

    fn build(&self, state: &mut KeyCaptureState) -> impl View<KeyCaptureState> {
        // Tracked read: a capture event's bump wakes this rebuild.
        let _generation = state.generation.get();
        let handles_text = state.handles_log.borrow().text();
        let declines_text = state.declines_log.borrow().text();
        let (a, b) = (state.stock_a, state.stock_b);

        // Fixed-length child list: the capture widgets keep their positions, so
        // a focused one survives every rebuild.
        let children: Vec<FlexChild<KeyCaptureState>> = vec![
            inflexible(text("Key capture").size(13.0).color(accent())),
            inflexible(
                text(
                    "Custom widgets that hold an IME connection and take keys. The first \
                     handles every key, the second declines every key; stock fields below \
                     for comparison.",
                )
                .size(11.0)
                .color(muted()),
            ),
            inflexible(CaptureView {
                name: HANDLES,
                handles: true,
                log: Rc::clone(&state.handles_log),
                bump: state.generation,
            }),
            inflexible(text(handles_text).size(10.0).family(mono())),
            inflexible(CaptureView {
                name: DECLINES,
                handles: false,
                log: Rc::clone(&state.declines_log),
                bump: state.generation,
            }),
            inflexible(text(declines_text).size(10.0).family(mono())),
            inflexible(
                text_input(a.get(), move |_s: &mut KeyCaptureState, next: String| {
                    a.set(next)
                })
                .placeholder("Stock field 1"),
            ),
            inflexible(
                text_input(b.get(), move |_s: &mut KeyCaptureState, next: String| {
                    b.set(next)
                })
                .placeholder("Stock field 2"),
            ),
        ];
        FlexView::new(Axis::Vertical, children).gap(BLOCK_GAP)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::authoring::NamedKey;

    #[test]
    fn entry_formats() {
        assert_eq!(focus_entry("w"), "w:focus");
        let mods = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        assert_eq!(
            key_entry(
                "w",
                KeyPhase::Down,
                &Key::Character("a".into()),
                mods,
                false
            ),
            "w:kd:char:a:s---"
        );
        assert_eq!(
            key_entry(
                "w",
                KeyPhase::Up,
                &Key::Named(NamedKey::Enter),
                Modifiers::default(),
                true
            ),
            "w:ku:named:enter:----:rep"
        );
        let state = EditingState {
            text: "hi".into(),
            selection_base: 1,
            selection_extent: 2,
            composing_base: -1,
            composing_extent: -1,
        };
        assert_eq!(ime_entry("w", &state), "w:ime:hi:1,2");
        assert_eq!(numbered(3, "x"), "3 x");
    }

    #[test]
    fn log_is_numbered_and_capped() {
        let mut log = CaptureLog::new();
        assert!(log.is_empty());
        assert_eq!(log.text(), "(no events yet)");
        for i in 0..20 {
            let line = log.push(&format!("e{i}"));
            assert_eq!(line, format!("{} e{i}", i + 1));
        }
        assert_eq!(log.len(), LOG_CAPACITY);
        let text = log.text();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.first(), Some(&"9 e8"));
        assert_eq!(lines.last(), Some(&"20 e19"));
    }

    #[test]
    fn key_results() {
        assert!(matches!(key_result(true), EventResult::Handled));
        assert!(matches!(key_result(false), EventResult::Ignored));
    }
}
