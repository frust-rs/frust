//! The "Shortcuts" page's key-precedence matrix, as an integration suite over
//! a real `RenderRoot` (no GPU, no window).
//!
//! The matrix is `{text input focused, not focused} x {palette open, closed}
//! x {Mod+K, Mod+B, '1', Escape, Tab, typed 'a'}`; the F2 and `?` chords have
//! their own rows in `function_and_symbol_chords_follow_precedence`. For each
//! cell it asserts
//! exactly who consumed the key: the page's own readout (`last_consumer`),
//! whether the root reported the key handled, whether keyboard focus moved,
//! and the state each consumer owns (palette, pane, tab, filter text, field
//! text). The harness is this file's own: `tests/smoke.rs`'s helpers are
//! private to it.

use std::any::Any;

use frust::{AnyView, GetUntracked, Set, Update};
use frust_core::{
    DiscardScene, FrameTime, InputEvent, Key, KeyEvent, MenuCommand, MenuTrigger, Modifiers,
    NamedKey, PointerButton, PointerEvent, PointerPhase, RenderRoot,
};
use frust_reactive::ReactiveRuntime;
use frust_text::TextContext;
use kurbo::{Point, Size};
use reactive_graph::owner::Owner;

use playground::PlaygroundState;
use playground::pages::{self, SECTION_LABELS};

const W: f64 = 900.0;
const H: f64 = 700.0;

/// Index of the Shortcuts section.
const SECTION: usize = 17;

/// How many Tab presses reach the page's `TextInput` from a clean start: the
/// header "Palette" button comes first, then the focus row `Button, Checkbox, Radio, Slider, TextInput`.
const TABS_TO_INPUT: usize = 6;

/// Where a probe click may land on the focus row: below the header button and
/// above the control row's bottom edge.
const CONTROL_ROW_SCAN_Y: std::ops::Range<usize> = 56..104;

struct Harness {
    _owner: Owner,
    tcx: TextContext,
    root: RenderRoot<PlaygroundState, AnyView<PlaygroundState>>,
    state: PlaygroundState,
    t_ms: u64,
}

/// What one key press did, read off the page's own state and the root.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Effect {
    /// The root reported the key handled.
    handled: bool,
    /// The page readout's new text, `None` if no page handler ran.
    consumer: Option<String>,
    /// For Tab only: where a follow-up Space press lands, which names the
    /// widget Tab focused (`None` for every other key).
    tab_landed_on: Option<String>,
    palette_open: bool,
    pane_open: bool,
    tab: usize,
    query: String,
    field: String,
}

impl Harness {
    fn new() -> Self {
        let _ = ReactiveRuntime::init(std::sync::Arc::new(|| {}));
        let owner = Owner::new();
        owner.set();
        let mut h = Harness {
            _owner: owner,
            tcx: TextContext::new(),
            root: RenderRoot::new(),
            state: PlaygroundState::new(),
            t_ms: 0,
        };
        h.frame();
        // Paint twice: shortcut hints describe the previous frame.
        h.frame();
        h
    }

    fn frame(&mut self) {
        let mut logic = |s: &mut PlaygroundState| pages::current(SECTION, s);
        self.root.rebuild(&mut logic, &mut self.state);
        let tcx: &mut dyn Any = &mut self.tcx;
        self.root.layout_with_text(Size::new(W, H), tcx);
        self.t_ms += 16;
        self.root.paint(
            &mut DiscardScene,
            FrameTime::from_nanos(self.t_ms * 1_000_000),
        );
    }

    /// Mod is Command on macOS/iOS and Ctrl elsewhere.
    fn mod_keys() -> Modifiers {
        if cfg!(any(target_os = "macos", target_os = "ios")) {
            Modifiers {
                meta: true,
                ..Modifiers::default()
            }
        } else {
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            }
        }
    }

    fn send(&mut self, key: Key, modifiers: Modifiers) -> bool {
        let outcome = self.root.event(
            &mut self.state,
            &InputEvent::Key(KeyEvent {
                key,
                modifiers,
                repeat: false,
            }),
        );
        self.frame();
        // A focus request made by the rebuild (autofocus, focus return) is
        // granted on the following frame, as in a running app.
        self.frame();
        outcome.handled
    }

    fn click(&mut self, x: f64, y: f64) {
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            self.root.event(
                &mut self.state,
                &InputEvent::Pointer(PointerEvent {
                    phase,
                    position: Point::new(x, y),
                    button: PointerButton::Primary,
                }),
            );
        }
        self.frame();
    }

    /// Press `key` and report what it did.
    fn press(&mut self, key: Key, modifiers: Modifiers) -> Effect {
        let sc = self.state.shortcuts;
        let before = sc.last_consumer.get_untracked();
        let handled = self.send(key.clone(), modifiers);
        let after = sc.last_consumer.get_untracked();
        let consumer = (after != before).then_some(after);
        let tab_landed_on = (key == Key::Named(NamedKey::Tab)).then(|| self.probe_focus());
        Effect {
            handled,
            consumer,
            tab_landed_on,
            palette_open: sc.palette_open.get_untracked(),
            pane_open: sc.pane_open.get_untracked(),
            tab: sc.tab.get_untracked(),
            query: sc.query.get_untracked(),
            field: sc.field.get_untracked(),
        }
    }

    /// Press Space and name what took it: a focused Button/Checkbox/Radio
    /// reports itself through the readout, a focused TextInput types a space
    /// into its own text, and nothing focused takes it at all.
    fn probe_focus(&mut self) -> String {
        let sc = self.state.shortcuts;
        // Clear the readout so a repeat consumer still shows as a change.
        sc.last_consumer.set("-".into());
        let before = sc.last_consumer.get_untracked();
        let (query, field) = (sc.query.get_untracked(), sc.field.get_untracked());
        self.send(ch(" "), Modifiers::default());
        let after = sc.last_consumer.get_untracked();
        if sc.query.get_untracked() != query {
            "palette filter".into()
        } else if sc.field.get_untracked() != field {
            "page TextInput".into()
        } else if after != before {
            after
        } else {
            "nothing".into()
        }
    }

    /// Move focus onto the page's `TextInput` with Tab.
    fn focus_page_input(&mut self) {
        for _ in 0..TABS_TO_INPUT {
            self.send(Key::Named(NamedKey::Tab), Modifiers::default());
        }
    }

    /// Click the focus row's Checkbox: scan the row from the left until a click
    /// flips the value.
    fn click_checkbox(&mut self) {
        let sc = self.state.shortcuts;
        for y in CONTROL_ROW_SCAN_Y.step_by(4) {
            for x in (16..240).step_by(4) {
                let before = sc.checked.get_untracked();
                self.click(x as f64, y as f64);
                if sc.checked.get_untracked() != before {
                    return;
                }
            }
        }
        panic!("no click on the focus row toggled the Checkbox");
    }
}

fn ch(s: &str) -> Key {
    Key::Character(s.into())
}

fn named(k: NamedKey) -> Key {
    Key::Named(k)
}

#[test]
fn the_shortcuts_section_label_is_at_its_index() {
    assert_eq!(SECTION_LABELS[SECTION], "Shortcuts");
}

#[test]
fn the_page_mounts_and_declares_its_hints() {
    let h = Harness::new();
    let hints = h.root.shortcut_hints(|_| true);
    let labels: Vec<&str> = hints.iter().map(|hint| hint.label.as_str()).collect();
    for want in [
        "Open palette",
        "Toggle side pane",
        "Select tab one",
        "Select tab two",
        "Select tab three",
    ] {
        assert!(labels.contains(&want), "{want} missing from {labels:?}");
    }
}

#[test]
fn the_helpers_reach_the_intended_widgets() {
    // Tab x5 lands on the page TextInput: a typed character reaches it.
    let mut h = Harness::new();
    h.focus_page_input();
    let e = h.press(ch("a"), Modifiers::default());
    assert_eq!(e.field, "a");
}

/// One matrix cell: the setup, the key and the expected effect.
struct Cell {
    input_focused: bool,
    palette_open: bool,
    name: &'static str,
    key: Key,
    mods: Modifiers,
}

fn run(cell: &Cell) -> Effect {
    let mut h = Harness::new();
    if cell.input_focused && !cell.palette_open {
        h.focus_page_input();
    }
    if cell.palette_open {
        // The filter autofocuses on open, so an open palette always has a
        // focused input.
        h.press(ch("k"), Harness::mod_keys());
        assert!(h.state.shortcuts.palette_open.get_untracked());
    }
    h.press(cell.key.clone(), cell.mods)
}

fn cells() -> Vec<Cell> {
    let keys: [(&str, Key, Modifiers); 6] = [
        ("Mod+K", ch("k"), Harness::mod_keys()),
        ("Mod+B", ch("b"), Harness::mod_keys()),
        ("1", ch("1"), Modifiers::default()),
        ("Escape", named(NamedKey::Escape), Modifiers::default()),
        ("Tab", named(NamedKey::Tab), Modifiers::default()),
        ("a", ch("a"), Modifiers::default()),
    ];
    let mut out = Vec::new();
    // Nothing focused with the palette open is unreachable: the filter
    // autofocuses on open.
    for (input_focused, palette_open) in [(false, false), (true, false), (true, true)] {
        {
            for (name, key, mods) in &keys {
                out.push(Cell {
                    input_focused,
                    palette_open,
                    name,
                    key: key.clone(),
                    mods: *mods,
                });
            }
        }
    }
    out
}

fn describe(e: &Effect) -> String {
    format!(
        "{} consumer={} palette={} pane={} tab={} query={:?} field={:?}{}",
        if e.handled { "handled" } else { "ignored" },
        e.consumer.as_deref().unwrap_or("-"),
        if e.palette_open { "open" } else { "closed" },
        if e.pane_open { "on" } else { "off" },
        e.tab,
        e.query,
        e.field,
        e.tab_landed_on
            .as_ref()
            .map(|w| format!(" focus->{w}"))
            .unwrap_or_default(),
    )
}

/// The precedence matrix. Each row is `(input focused, palette open, key,
/// expected)`; the comments say who consumed the key and why.
#[test]
fn precedence_matrix() {
    const OPEN: &str = "Button: open palette";
    #[rustfmt::skip]
    let expected: [(bool, bool, &str, String); 18] = [
        // -- nothing focused, palette closed: the registry owns the chords.
        (false, false, "Mod+K",  "handled consumer=Mod+K: palette opened palette=open pane=off tab=0 query=\"\" field=\"\"".into()),
        (false, false, "Mod+B",  "handled consumer=Mod+B: pane toggled palette=closed pane=on tab=0 query=\"\" field=\"\"".into()),
        (false, false, "1",      "handled consumer=1: tab one palette=closed pane=off tab=0 query=\"\" field=\"\"".into()),
        // Nobody consumes Escape or a bare letter; Tab is the root's, and the
        // first stop is the header button.
        (false, false, "Escape", "ignored consumer=- palette=closed pane=off tab=0 query=\"\" field=\"\"".into()),
        (false, false, "Tab",    format!("handled consumer=- palette=open pane=off tab=0 query=\"\" field=\"\" focus->{OPEN}")),
        (false, false, "a",      "ignored consumer=- palette=closed pane=off tab=0 query=\"\" field=\"\"".into()),
        // -- page TextInput focused, palette closed: the input is first in line.
        // It declines a chord it does not decode (never typed), so the
        // registry still opens the palette and toggles the pane.
        (true,  false, "Mod+K",  "handled consumer=Mod+K: palette opened palette=open pane=off tab=0 query=\"\" field=\"\"".into()),
        (true,  false, "Mod+B",  "handled consumer=Mod+B: pane toggled palette=closed pane=on tab=0 query=\"\" field=\"\"".into()),
        // A bare digit is text, not the tab chord: typed text is never lost.
        (true,  false, "1",      "handled consumer=TextInput: typed text palette=closed pane=off tab=0 query=\"\" field=\"1\"".into()),
        // Escape blurs the field and is declined, so nothing answers it.
        (true,  false, "Escape", "ignored consumer=- palette=closed pane=off tab=0 query=\"\" field=\"\"".into()),
        // The input declines Tab, so the root traverses to the next stop.
        (true,  false, "Tab",    "handled consumer=- palette=closed pane=off tab=0 query=\"\" field=\"\" focus->Button: tab 1".into()),
        (true,  false, "a",      "handled consumer=TextInput: typed text palette=closed pane=off tab=0 query=\"\" field=\"a\"".into()),
        // -- palette filter focused, palette open: same input rules, in the modal.
        // The filter declines the chord and the open modal masks it.
        (true,  true,  "Mod+K",  "ignored consumer=- palette=open pane=off tab=0 query=\"\" field=\"\"".into()),
        (true,  true,  "Mod+B",  "ignored consumer=- palette=open pane=off tab=0 query=\"\" field=\"\"".into()),
        (true,  true,  "1",      "handled consumer=- palette=open pane=off tab=0 query=\"1\" field=\"\"".into()),
        // The focused filter blurs and declines Escape, so the modal's close
        // hook takes the first press.
        (true,  true,  "Escape", "handled consumer=Escape: palette closed palette=closed pane=off tab=0 query=\"\" field=\"\"".into()),
        (true,  true,  "Tab",    "handled consumer=- palette=open pane=off tab=0 query=\" \" field=\"\" focus->palette filter".into()),
        (true,  true,  "a",      "handled consumer=- palette=open pane=off tab=0 query=\"a\" field=\"\"".into()),
    ];
    let mut failures = Vec::new();
    for ((input, palette, key, want), cell) in expected.iter().zip(cells()) {
        assert_eq!(
            (*input, *palette, *key),
            (cell.input_focused, cell.palette_open, cell.name),
            "table order must follow cells()"
        );
        let got = describe(&run(&cell));
        if &got != want {
            failures.push(format!(
                "input_focused={input} palette_open={palette} key={key}\n  want: {want}\n  got:  {got}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A single Escape closes the palette while its filter is focused: the focused
/// filter blurs and declines Escape, so the modal's close hook takes the press.
#[test]
fn a_single_escape_closes_the_palette_with_the_filter_focused() {
    let mut h = Harness::new();
    h.press(ch("k"), Harness::mod_keys());
    let e = h.press(named(NamedKey::Escape), Modifiers::default());
    assert!(e.handled, "the modal's close hook consumed the Escape");
    assert!(!e.palette_open, "the first Escape closes the palette");
    assert_eq!(e.consumer.as_deref(), Some("Escape: palette closed"));
    assert_eq!(e.query, "");
}

/// Opening the palette focuses its filter: typed text lands there at once.
#[test]
fn the_palette_filter_is_focused_on_open_and_takes_typed_text() {
    let mut h = Harness::new();
    h.press(ch("k"), Harness::mod_keys());
    assert!(h.state.shortcuts.palette_open.get_untracked());
    for c in ["p", "a"] {
        h.send(ch(c), Modifiers::default());
    }
    assert_eq!(h.state.shortcuts.query.get_untracked(), "pa");
    assert_eq!(h.probe_focus(), "palette filter");
}

/// Closing the palette returns focus to the page control that had it.
#[test]
fn focus_returns_to_the_page_input_when_the_palette_closes() {
    let mut h = Harness::new();
    h.focus_page_input();
    h.press(ch("k"), Harness::mod_keys());
    assert!(h.state.shortcuts.palette_open.get_untracked());
    let e = h.press(named(NamedKey::Escape), Modifiers::default());
    assert!(!e.palette_open);
    let e = h.press(ch("a"), Modifiers::default());
    assert_eq!(e.field, "a", "typed text reaches the page input again");
    assert_eq!(e.query, "");
}

/// A press on a baseline control keeps keyboard focus on it: Tab from the
/// Checkbox lands on Radio, the next stop, rather than restarting the row.
#[test]
fn a_click_on_a_baseline_control_keeps_keyboard_focus() {
    let mut h = Harness::new();
    h.click_checkbox();
    assert!(h.state.shortcuts.checked.get_untracked());
    h.send(named(NamedKey::Tab), Modifiers::default());
    assert_eq!(h.probe_focus(), "Radio");
}

/// F2 and `?` against the precedence rules. F2 is a function key: the focused
/// field declines it, so the registry fires, and the open modal masks it. `?` is
/// a symbol the field types as text, and opens the palette when nothing takes it.
#[test]
fn function_and_symbol_chords_follow_precedence() {
    const F2_CONSUMER: &str = "F2: tab one rename toggled";
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };

    // Nothing focused: F2 toggles the rename; `?` (shifted or not) opens the palette.
    let mut h = Harness::new();
    let e = h.press(named(NamedKey::F2), Modifiers::default());
    assert!(e.handled);
    assert_eq!(e.consumer.as_deref(), Some(F2_CONSUMER));
    assert!(h.state.shortcuts.renamed.get_untracked());
    let e = h.press(ch("?"), shift);
    assert!(e.handled);
    assert!(e.palette_open);
    assert_eq!(e.consumer.as_deref(), Some("?: palette opened"));

    // The page field focused: it declines F2, so the registry fires; it types `?`.
    let mut h = Harness::new();
    h.focus_page_input();
    let e = h.press(named(NamedKey::F2), Modifiers::default());
    assert!(e.handled);
    assert_eq!(e.consumer.as_deref(), Some(F2_CONSUMER));
    assert_eq!(e.field, "");
    let e = h.press(ch("?"), shift);
    assert!(!e.palette_open, "a focused field takes the typed `?`");
    assert_eq!(e.consumer.as_deref(), Some("TextInput: typed text"));
    assert_eq!(e.field, "?");

    // Palette open, filter focused: F2 is declined and masked; `?` is typed into the filter.
    let mut h = Harness::new();
    h.press(ch("k"), Harness::mod_keys());
    let e = h.press(named(NamedKey::F2), Modifiers::default());
    assert!(!e.handled);
    assert!(!h.state.shortcuts.renamed.get_untracked());
    let e = h.press(ch("?"), shift);
    assert!(e.palette_open);
    assert_eq!(e.query, "?");
}

/// Shift+Tab walks backward from the start to the last stop, and Tab walks the
/// focus row in order after the header button: Button, Checkbox, Radio, Slider.
#[test]
fn tab_walks_the_focus_row_in_order_and_shift_tab_reverses() {
    let mut h = Harness::new();
    // The first stop is the header's palette button; probing it would open the
    // palette, so step onto it without probing.
    h.send(named(NamedKey::Tab), Modifiers::default());
    let mut order = Vec::new();
    for _ in 0..4 {
        h.send(named(NamedKey::Tab), Modifiers::default());
        order.push(h.probe_focus());
    }
    assert_eq!(
        order,
        [
            "Button", "Checkbox", "Radio",
            // Space on a Slider changes nothing and reports nothing.
            "nothing"
        ]
    );
    let back = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    h.send(named(NamedKey::Tab), back);
    assert_eq!(h.probe_focus(), "Radio");
}

/// The palette lists the live hints, each with its `Chord::display` label, and
/// the filter narrows them.
#[test]
fn the_palette_lists_hints_and_the_filter_narrows_them() {
    let mut h = Harness::new();
    h.press(ch("k"), Harness::mod_keys());
    let hints = h.root.shortcut_hints(|_| true);
    assert!(hints.iter().any(|hint| hint.label == "Toggle side pane"));
    let shown = frust::Chord::parse("Mod+B").unwrap().display();
    assert!(
        hints
            .iter()
            .any(|hint| hint.chord.display() == shown && hint.label == "Toggle side pane")
    );
    for c in ["p", "a", "n", "e"] {
        h.send(ch(c), Modifiers::default());
    }
    assert_eq!(h.state.shortcuts.query.get_untracked(), "pane");
}

/// Mod+B toggles twice, and '1'/'2'/'3' select their tab with nothing focused.
#[test]
fn chords_drive_the_pane_and_the_tabs() {
    let mut h = Harness::new();
    assert!(h.press(ch("b"), Harness::mod_keys()).pane_open);
    assert!(!h.press(ch("b"), Harness::mod_keys()).pane_open);
    assert_eq!(h.press(ch("2"), Modifiers::default()).tab, 1);
    assert_eq!(h.press(ch("3"), Modifiers::default()).tab, 2);
    assert_eq!(h.press(ch("1"), Modifiers::default()).tab, 0);
}

const HOLD_KEY: &str = "\\";

impl Harness {
    fn key_event(key: Key, repeat: bool) -> KeyEvent {
        KeyEvent {
            key,
            modifiers: Modifiers::default(),
            repeat,
        }
    }

    fn down(&mut self, key: Key, repeat: bool) -> bool {
        let outcome = self.root.event(
            &mut self.state,
            &InputEvent::Key(Self::key_event(key, repeat)),
        );
        self.frame();
        // A focus request made by the rebuild (autofocus, focus return) is
        // granted on the following frame, as in a running app.
        self.frame();
        outcome.handled
    }

    fn up(&mut self, key: Key) {
        self.root.event(
            &mut self.state,
            &InputEvent::KeyUp(Self::key_event(key, false)),
        );
        self.frame();
    }

    fn comparing(&self) -> bool {
        self.state.shortcuts.comparing.get_untracked()
    }

    fn consumer(&self) -> String {
        self.state.shortcuts.last_consumer.get_untracked()
    }
}

/// Press sets the hold, release clears it, and the readout names each change.
#[test]
fn a_hold_chord_reports_held_then_released() {
    let mut h = Harness::new();
    assert!(!h.comparing());
    assert!(h.down(ch(HOLD_KEY), false));
    assert!(h.comparing());
    assert_eq!(h.consumer(), "\\: comparing");
    h.up(ch(HOLD_KEY));
    assert!(!h.comparing());
    assert_eq!(h.consumer(), "\\: released");
}

/// Auto-repeat neither re-fires the handler nor releases the hold.
#[test]
fn a_hold_chord_ignores_auto_repeat() {
    let mut h = Harness::new();
    h.down(ch(HOLD_KEY), false);
    h.state.shortcuts.last_consumer.set("-".into());
    assert!(h.down(ch(HOLD_KEY), true), "the repeat is still answered");
    assert!(h.comparing());
    assert_eq!(h.consumer(), "-", "the handler did not re-fire");
    h.up(ch(HOLD_KEY));
    assert!(!h.comparing());
}

/// Window focus loss cancels held keys, which releases the hold exactly once.
#[test]
fn cancel_held_keys_releases_the_hold() {
    let mut h = Harness::new();
    h.down(ch(HOLD_KEY), false);
    assert!(h.comparing());
    h.root.cancel_held_keys(&mut h.state);
    h.frame();
    assert!(!h.comparing());
    assert_eq!(h.consumer(), "\\: released");
    h.state.shortcuts.last_consumer.set("-".into());
    h.root.cancel_held_keys(&mut h.state);
    assert_eq!(h.consumer(), "-", "a second cancel is a no-op");
}

/// A focused text input types the key, so the hold never starts.
#[test]
fn a_focused_text_input_takes_the_key_before_the_hold() {
    let mut h = Harness::new();
    h.focus_page_input();
    h.down(ch(HOLD_KEY), false);
    assert!(!h.comparing());
    assert_eq!(h.state.shortcuts.field.get_untracked(), HOLD_KEY);
    assert_eq!(h.consumer(), "TextInput: typed text");
}

// ---- the Demo menu ----

/// The ids in `MENU_IDS` order, as the tests index the handler counts.
const PALETTE: usize = 0;
const COUNT: usize = 1;
const COPY: usize = 2;
const HELP: usize = 3;
const DISABLED: usize = 4;
const NOCHORD: usize = 5;

impl Harness {
    /// A harness whose root carries the app's `Demo` menu table, as the desktop
    /// shell installs it: chords with a `Mod` modifier are native (the host
    /// menu takes the key), `?` is not.
    fn with_menu() -> Self {
        let mut h = Harness::new();
        let commands = playground::demo_menu()
            .app_items()
            .into_iter()
            .map(|item| MenuCommand {
                id: item.id.into(),
                label: item.label.to_string(),
                chord: item.shortcut.cloned(),
                enabled: item.enabled,
                native: item.shortcut.is_some_and(|c| c.mods.ctrl || c.mods.meta),
            })
            .collect();
        h.root.set_menu_commands(commands);
        // Hints describe the previous paint: settle the new table.
        h.frame();
        h.frame();
        h
    }

    fn activate(&mut self, id: &str, trigger: MenuTrigger) -> bool {
        let outcome = self.root.activate_menu_item(&mut self.state, id, trigger);
        self.frame();
        self.frame();
        outcome.handled
    }

    fn counts(&self) -> [usize; 6] {
        self.state.shortcuts.menu_counts.get_untracked()
    }
}

fn shift_mod() -> Modifiers {
    Modifiers {
        shift: true,
        ..Harness::mod_keys()
    }
}

/// Each enabled item fires its handler exactly once per activation; a native
/// chord's raw key is the host's and reaches nothing, so only the accelerator
/// activation fires it.
#[test]
fn menu_items_fire_once_through_the_key_path() {
    let mut h = Harness::with_menu();

    // A native chord's key is dropped; the host reports an accelerator instead.
    assert!(!h.send(ch("j"), Harness::mod_keys()));
    assert_eq!(h.counts(), [0; 6]);
    assert!(h.activate("demo.count", MenuTrigger::Accelerator));
    let mut want = [0; 6];
    want[COUNT] = 1;
    assert_eq!(h.counts(), want);

    // The palette item's chord opens the palette.
    assert!(!h.send(ch("p"), shift_mod()));
    assert!(!h.state.shortcuts.palette_open.get_untracked());
    assert!(h.activate("demo.palette", MenuTrigger::Accelerator));
    want[PALETTE] = 1;
    assert_eq!(h.counts(), want);
    assert!(h.state.shortcuts.palette_open.get_untracked());

    // The disabled item never fires, by either trigger.
    let mut h = Harness::with_menu();
    assert!(!h.activate("demo.disabled", MenuTrigger::Pointer));
    assert!(!h.activate("demo.disabled", MenuTrigger::Accelerator));
    assert_eq!(h.counts()[DISABLED], 0);

    // The chord-less item is pointer only; the app-global `?` answers its own key
    // first, so Help fires from the menu bar.
    assert!(h.activate("demo.nochord", MenuTrigger::Pointer));
    assert_eq!(h.counts()[NOCHORD], 1);
    let e = h.press(ch("?"), Modifiers::default());
    assert!(e.handled);
    assert_eq!(e.consumer.as_deref(), Some("?: palette opened"));
    assert_eq!(h.counts()[HELP], 0, "the page's own `?` binding answered");
    // That `?` opened the modal palette, which masks the handlers: close it.
    h.press(named(NamedKey::Escape), Modifiers::default());
    assert!(h.activate("demo.help", MenuTrigger::Pointer));
    assert_eq!(h.counts()[HELP], 1);
}

/// A focused text field keeps the chord on an accelerator activation (the key
/// replays through the focus path first); a pointer activation skips the focus
/// path and fires the handler.
#[test]
fn the_copy_probe_loses_to_a_focused_field_on_an_accelerator_and_wins_on_a_pointer_activation() {
    let mut h = Harness::with_menu();
    h.focus_page_input();
    h.activate("demo.copy", MenuTrigger::Accelerator);
    assert_eq!(h.counts()[COPY], 0, "the focused field kept Mod+C");
    assert!(h.activate("demo.copy", MenuTrigger::Pointer));
    assert_eq!(h.counts()[COPY], 1);

    // With nothing focused the accelerator reaches the menu handler once.
    let mut h = Harness::with_menu();
    assert!(h.activate("demo.copy", MenuTrigger::Accelerator));
    assert_eq!(h.counts()[COPY], 1);
}

/// The palette reads `frust::shortcut_hints()`, which carries the enabled menu
/// chords; a disabled item's chord is absent.
#[test]
fn the_palette_lists_menu_chords() {
    let mut h = Harness::with_menu();
    h.press(ch("k"), Harness::mod_keys());
    assert!(h.state.shortcuts.palette_open.get_untracked());
    let hints = h.root.shortcut_hints(|_| true);
    let chord_of = |label: &str| {
        hints
            .iter()
            .find(|hint| hint.label == label)
            .map(|hint| hint.chord.display())
    };
    for (label, spec) in [
        ("Palette", "Mod+Shift+P"),
        ("Count", "Mod+J"),
        ("Copy probe", "Mod+C"),
        ("Help", "?"),
    ] {
        let want = frust::Chord::parse(spec).unwrap().display();
        assert_eq!(
            chord_of(label),
            Some(want),
            "{label} missing from the hints"
        );
    }
    assert_eq!(chord_of("Disabled"), None);
    assert_eq!(chord_of("No chord"), None);
    // The filter still narrows what the palette shows.
    for c in ["c", "o", "u", "n", "t"] {
        h.send(ch(c), Modifiers::default());
    }
    assert_eq!(h.state.shortcuts.query.get_untracked(), "count");
}

/// An open modal palette masks the page's menu handlers.
#[test]
fn the_modal_palette_masks_menu_handlers() {
    let mut h = Harness::with_menu();
    h.press(ch("k"), Harness::mod_keys());
    assert!(h.state.shortcuts.palette_open.get_untracked());
    h.activate("demo.count", MenuTrigger::Accelerator);
    h.activate("demo.nochord", MenuTrigger::Pointer);
    assert_eq!(h.counts(), [0; 6], "no handler ran under the modal");
    let e = h.press(named(NamedKey::Escape), Modifiers::default());
    assert!(!e.palette_open);
    assert!(h.activate("demo.count", MenuTrigger::Accelerator));
    assert_eq!(h.counts()[COUNT], 1, "the handlers are live again");
}

// ---- bare letters and the key probe ----

/// How many Tab presses reach the key probe from a clean start: the header
/// button, the control row's five stops and the three tab buttons come first.
const TABS_TO_PROBE: usize = TABS_TO_INPUT + 4;

impl Harness {
    fn letters(&self) -> [usize; 2] {
        self.state.shortcuts.letter_counts.get_untracked()
    }

    fn probe(&self) -> playground::pages::shortcuts::ProbeReadout {
        self.state.shortcuts.probe.get_untracked()
    }

    fn focus_probe(&mut self) {
        for _ in 0..TABS_TO_PROBE {
            self.send(Key::Named(NamedKey::Tab), Modifiers::default());
        }
    }

    /// Click down the left edge of the page until a tap lands on the probe.
    fn tap_probe(&mut self) {
        for y in (56..400).step_by(4) {
            for x in [24.0, 100.0] {
                self.click(x, y as f64);
                if self.probe().pointer.is_some() {
                    return;
                }
            }
        }
        panic!("no click reached the key probe");
    }
}

#[test]
fn bare_letters_fire_with_nothing_focused() {
    let mut h = Harness::new();
    assert_eq!(h.letters(), [0, 0]);
    let e = h.press(ch("i"), Modifiers::default());
    assert!(e.handled);
    assert_eq!(e.consumer.as_deref(), Some("I: counted"));
    assert_eq!(h.letters(), [1, 0]);
    let e = h.press(ch("z"), Modifiers::default());
    assert!(e.handled);
    assert_eq!(e.consumer.as_deref(), Some("Z: counted"));
    assert_eq!(h.letters(), [1, 1]);
    h.press(ch("I"), Modifiers::default());
    assert_eq!(h.letters(), [2, 1]);
}

#[test]
fn bare_letters_are_typed_not_fired_with_the_field_focused() {
    let mut h = Harness::new();
    h.focus_page_input();
    let e = h.press(ch("i"), Modifiers::default());
    assert_eq!(e.field, "i");
    assert_eq!(e.consumer.as_deref(), Some("TextInput: typed text"));
    let e = h.press(ch("z"), Modifiers::default());
    assert_eq!(e.field, "iz");
    assert_eq!(h.letters(), [0, 0]);
}

#[test]
fn probe_reports_press_then_release() {
    let mut h = Harness::new();
    h.focus_probe();
    assert_eq!(h.probe().press, None);

    let shifted = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    h.send(ch("q"), shifted);
    let seen = h.probe().press.expect("the probe saw the press");
    assert_eq!(seen.key, "q");
    assert_eq!(seen.modifiers, shifted);
    assert!(!seen.repeat);
    assert_eq!(h.probe().held, 1);

    // An auto-repeat updates the press line but holds no second key.
    h.down(ch("q"), true);
    assert!(h.probe().press.expect("press").repeat);
    assert_eq!(h.probe().held, 1);

    h.send(Key::Named(NamedKey::Enter), Modifiers::default());
    assert_eq!(h.probe().held, 2);

    h.up(ch("q"));
    let released = h.probe().release.expect("the probe saw the release");
    assert_eq!(released.key, "q");
    assert_eq!(h.probe().held, 1);
    h.up(Key::Named(NamedKey::Enter));
    assert_eq!(h.probe().held, 0);

    // The probe declines every key: a bare letter still counts.
    h.press(ch("i"), Modifiers::default());
    assert_eq!(h.letters(), [1, 0]);
    assert!(
        h.state.shortcuts.field.get_untracked().is_empty(),
        "the probe is not editable"
    );
}

#[test]
fn probe_reports_pointer_modifiers() {
    let mut h = Harness::new();
    assert_eq!(h.probe().pointer, None);
    let held = Modifiers {
        shift: true,
        alt: true,
        ..Modifiers::default()
    };
    h.root.set_modifiers(held);
    h.tap_probe();
    assert_eq!(h.probe().pointer, Some(held));

    // The tap focused the probe: keys now reach it.
    h.send(ch("w"), Modifiers::default());
    assert_eq!(h.probe().press.expect("press").key, "w");

    h.root.set_modifiers(Modifiers::default());
    h.tap_probe_again();
    assert_eq!(h.probe().pointer, Some(Modifiers::default()));
}

impl Harness {
    /// A second tap on the probe, found by the same scan with the readout reset.
    fn tap_probe_again(&mut self) {
        self.state.shortcuts.probe.update(|p| p.pointer = None);
        self.tap_probe();
    }
}
