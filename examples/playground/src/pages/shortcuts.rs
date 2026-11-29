//! Shortcuts section: the keyboard-shortcut registry, modal key scoping and
//! Tab traversal, driven by real chords.
//!
//! # What is bound
//!
//! | Chord       | Scope                        | Effect                                 |
//! |-------------|------------------------------|----------------------------------------|
//! | `Mod+K`     | [`ShortcutScope::AppGlobal`] | opens the command palette              |
//! | `?`         | [`ShortcutScope::AppGlobal`] | opens the command palette too          |
//! | `Mod+B`     | [`ShortcutScope::Local`]     | toggles the side pane                  |
//! | `F2`        | [`ShortcutScope::Local`]     | toggles the `One*` rename of tab one   |
//! | `1`/`2`/`3` | [`ShortcutScope::Local`]     | selects tab one, two or three          |
//! | `\` (hold)  | [`ShortcutScope::Local`]     | shows "comparing" while held, "released" after |
//! | `I` / `Z`   | [`ShortcutScope::Local`]     | bump a counter in the bare-letter readout |
//! | `Mod+Shift+P` | menu `demo.palette`        | opens the palette (native chord)       |
//! | `Mod+J`     | menu `demo.count`            | counts the activation (native chord)   |
//! | `Mod+C`     | menu `demo.copy`             | copy probe: a focused field keeps the key |
//! | `?`         | menu `demo.help`             | non-native chord; the page's own `?` answers the key first |
//! | `Mod+D`     | menu `demo.disabled`         | disabled: never fires                  |
//! | (none)      | menu `demo.nochord`          | pointer only                           |
//!
//! The "Demo" menu is declared in `lib.rs` (`demo_menu`); every item is bound
//! with `on_menu`, and the readouts show a per-item handler count plus the last
//! `menu_events()` id and sequence.
//!
//! `Mod` is Command on macOS/iOS and Ctrl elsewhere. `Mod+B` stays the pane
//! toggle, chosen before function keys existed; `F2` is the page's function-key
//! chord. `?` is a symbol key, so Shift does not change whether it matches.
//!
//! # The palette
//!
//! An [`overlay_portal`] anchored to the page header, mounted while
//! [`ShortcutsState::palette_open`] is set, with [`OverlayKeys::Modal`]: while
//! it is open the page's chords are masked, and `Escape` closes it through
//! [`on_escape`](frust::OverlayPortalView::on_escape). It holds a text input (the
//! filter, autofocused on open so typing starts at once; focus returns to the
//! previously focused page control on close) and a list of the live
//! shortcut hints, each labelled with [`Chord::display`]. The hints come from
//! ambient `frust::shortcut_hints()` — the *previous* frame's declarations in
//! paint order, then the menu chords.
//!
//! # Focus and precedence
//!
//! A row of baseline controls (Button, Checkbox, Radio, Slider, TextInput) is
//! the first run of Tab stops on the page, so Tab / Shift+Tab walk it (the
//! baseline controls paint no focus cue; the field's border is the visible
//! stop). A focused text input consumes typed text, declines Tab and every
//! chord it does not decode (so `Mod+K`, `Mod+B` and `F2` still fire while it
//! has focus). A bare Escape blurs it and is declined, so an open palette closes
//! on the first press while its (autofocused) filter has focus. Bare `1`/`2`/`3`, `?` and
//! typed text reach the registry only when no focused widget takes them. A press
//! on a baseline control keeps keyboard focus on it, so Tab continues from
//! there. The readout line names the last consumer; `tests/shortcuts.rs` pins
//! the whole matrix.
//!
//! # The key probe
//!
//! A focusable, non-editable box (focus on tap, no IME state published) that
//! observes the raw key stream while it holds focus: the last press (key,
//! modifiers, repeat), the last release, how many keys it has seen go down and
//! not yet up, and the `EventCtx::modifiers()` value at the last pointer
//! down. It declines every key it sees, so the bare `I` / `Z` and the other
//! chords still answer. Each change also logs one `playground-keys:` line
//! (key name and modifiers only, never typed text) for a rig to read from
//! logcat or the Xcode console.

use frust::authoring::{
    BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, InputEvent, Key, LayoutCtx,
    Modifiers, PaintCtx, PaintScene, Point, PointerPhase, Size, Widget,
};
use frust::{
    ButtonStyle, Chord, Color, EdgeInsets, Either, FocusRingPolicy, Get, OverlayKeys,
    OverlayPlacement, OverlaySide, Padding, RwSignal, Set, ShortcutHint, ShortcutScope, SizedBox,
    Theme, Update, View, button, checkbox, column, container, menu_events, overlay_portal, radio,
    row, shortcuts, slider, text, text_input, use_context,
};

use crate::PlaygroundState;

/// The tab labels, selected by the `1`/`2`/`3` chords.
pub const TAB_LABELS: [&str; 3] = ["One", "Two", "Three"];

/// The ids of the `Demo` menu's items (see `demo_menu` in `lib.rs`), in menu order.
pub const MENU_IDS: [&str; 6] = [
    "demo.palette",
    "demo.count",
    "demo.copy",
    "demo.help",
    "demo.disabled",
    "demo.nochord",
];

/// The palette's fixed width, in logical px.
const PALETTE_W: f64 = 360.0;

/// The side pane's fixed width, in logical px.
const PANE_W: f64 = 160.0;

/// The "Shortcuts" section's state, owned by [`PlaygroundState`]. Every field
/// is a `Copy` reactive handle, so the whole struct is `Copy`.
#[derive(Clone, Copy)]
pub struct ShortcutsState {
    /// Whether the command palette is mounted.
    pub palette_open: RwSignal<bool>,
    /// The palette filter text.
    pub query: RwSignal<String>,
    /// Whether the side pane is shown.
    pub pane_open: RwSignal<bool>,
    /// The selected tab index (into [`TAB_LABELS`]).
    pub tab: RwSignal<usize>,
    /// Whether F2 has marked tab one as renamed (`One*`).
    pub renamed: RwSignal<bool>,
    /// The last consumer of a key, as a short human-readable line.
    pub last_consumer: RwSignal<String>,
    /// How many times the focusable `Button` was activated.
    pub presses: RwSignal<usize>,
    /// The focusable `Checkbox` value.
    pub checked: RwSignal<bool>,
    /// The focusable `Radio` selection.
    pub radio_on: RwSignal<bool>,
    /// The focusable `Slider` value.
    pub level: RwSignal<f64>,
    /// The focusable `TextInput` contents.
    pub field: RwSignal<String>,
    /// Whether the `\` hold binding is down: the compare swatch shows "comparing".
    pub comparing: RwSignal<bool>,
    /// How many times each [`MENU_IDS`] item's `on_menu` handler ran.
    pub menu_counts: RwSignal<[usize; 6]>,
    /// The focus-ring policy the page's button last set.
    pub ring_policy: RwSignal<FocusRingPolicy>,
    /// Whether the page's button left Tab traversal on.
    pub tab_traversal: RwSignal<bool>,
    /// How many times the bare `I` and `Z` bindings fired, in that order.
    pub letter_counts: RwSignal<[usize; 2]>,
    /// What the key probe last observed.
    pub probe: RwSignal<ProbeReadout>,
}

/// One observed key: its name, the modifiers it carried and whether it repeated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeKey {
    /// The key's name (a character as is, a named key by its variant name).
    pub key: String,
    /// The modifiers the key event carried.
    pub modifiers: Modifiers,
    /// Whether it was an auto-repeat.
    pub repeat: bool,
}

/// What the key probe shows, written by the probe widget on every observed event.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProbeReadout {
    /// The last key press the probe saw.
    pub press: Option<ProbeKey>,
    /// The last key release the probe saw.
    pub release: Option<ProbeKey>,
    /// How many keys the probe has seen go down and not come up.
    pub held: usize,
    /// `EventCtx::modifiers()` at the last pointer down on the probe.
    pub pointer: Option<Modifiers>,
}

impl ShortcutsState {
    /// Fresh state: palette and pane closed, tab one, nothing consumed yet.
    pub fn new() -> Self {
        ShortcutsState {
            palette_open: RwSignal::new(false),
            query: RwSignal::new(String::new()),
            pane_open: RwSignal::new(false),
            tab: RwSignal::new(0),
            renamed: RwSignal::new(false),
            last_consumer: RwSignal::new(String::from("none yet")),
            presses: RwSignal::new(0),
            checked: RwSignal::new(false),
            radio_on: RwSignal::new(false),
            level: RwSignal::new(0.5),
            field: RwSignal::new(String::new()),
            comparing: RwSignal::new(false),
            menu_counts: RwSignal::new([0; 6]),
            ring_policy: RwSignal::new(FocusRingPolicy::default()),
            tab_traversal: RwSignal::new(true),
            letter_counts: RwSignal::new([0; 2]),
            probe: RwSignal::new(ProbeReadout::default()),
        }
    }
}

impl Default for ShortcutsState {
    fn default() -> Self {
        Self::new()
    }
}

/// Live-theme accent-text role (`primary`), falling back to the Material
/// baseline pre-context.
fn accent() -> Color {
    theme().scheme().primary
}

/// A muted caption ink.
fn muted() -> Color {
    theme().scheme().on_surface_variant
}

fn theme() -> Theme {
    use_context::<Theme>().unwrap_or_else(frust_material::baseline)
}

/// Record `who` as the last consumer.
fn consumed(state: &PlaygroundState, who: impl Into<String>) {
    state.shortcuts.last_consumer.set(who.into());
}

/// The name tab `tab` shows: tab one reads `One*` while F2 has renamed it.
fn tab_name(renamed: bool, tab: usize) -> String {
    let base = TAB_LABELS[tab.min(2)];
    if tab == 0 && renamed {
        format!("{base}*")
    } else {
        base.to_string()
    }
}

/// The hints whose label or chord contains `query` (case-insensitive).
fn matching(hints: &[ShortcutHint], query: &str) -> Vec<(String, String)> {
    let query = query.to_lowercase();
    hints
        .iter()
        .filter(|hint| {
            query.is_empty()
                || hint.label.to_lowercase().contains(&query)
                || hint.chord.display().to_lowercase().contains(&query)
        })
        .map(|hint| {
            let scope = match hint.scope {
                ShortcutScope::Local => "local",
                ShortcutScope::AppGlobal => "global",
            };
            (hint.chord.display(), format!("{}  ({scope})", hint.label))
        })
        .collect()
}

/// The command palette: a filter input over the hint list.
fn palette(sc: ShortcutsState) -> impl View<PlaygroundState> + use<> {
    let hints = frust::shortcut_hints();
    let rows = matching(&hints, &sc.query.get());
    let empty = rows.is_empty();
    let mut list = column();
    for (chord, label) in rows {
        list = list.child(
            row()
                .child(SizedBox(Some(96.0), None).child(text(chord).size(12.0).color(accent())))
                .child(text(label).size(12.0)),
        );
    }
    if empty {
        list = list.child(text("No matching shortcut").size(12.0).color(muted()));
    }
    let theme = theme();
    let scheme = theme.scheme();
    container(Padding(
        EdgeInsets::all(12.0),
        column()
            .child(text("Command palette").size(13.0).color(accent()))
            .child(SizedBox(None, Some(8.0)))
            .child(
                text_input(
                    sc.query.get(),
                    move |_state: &mut PlaygroundState, value| {
                        sc.query.set(value);
                    },
                )
                .placeholder("Filter shortcuts")
                .autofocus(true),
            )
            .child(SizedBox(None, Some(8.0)))
            .child(list),
    ))
    .fill(scheme.surface_container_high)
    .border(scheme.outline, 1.0)
    .radius(8.0)
    .size(PALETTE_W, 220.0)
}

/// The header the palette portal anchors to.
fn header(sc: ShortcutsState) -> impl View<PlaygroundState> + use<> {
    let key = Chord::parse("Mod+K")
        .map(|c| c.display())
        .unwrap_or_default();
    row()
        .child(text("Shortcuts").size(13.0).color(accent()))
        .child(SizedBox(Some(12.0), None))
        .child(
            button(
                format!("Palette ({key})"),
                move |state: &mut PlaygroundState| {
                    sc.palette_open.set(true);
                    consumed(state, "Button: open palette");
                },
            )
            .style(ButtonStyle::Secondary)
            .small(),
        )
}

/// The focusable-control row: the first Tab stops on the page.
fn control_row(sc: ShortcutsState) -> impl View<PlaygroundState> + use<> {
    row()
        .child(
            button(
                format!("Press ({})", sc.presses.get()),
                move |state: &mut PlaygroundState| {
                    sc.presses.update(|n| *n += 1);
                    consumed(state, "Button");
                },
            )
            .style(ButtonStyle::Primary)
            .small(),
        )
        .child(SizedBox(Some(12.0), None))
        .child(checkbox(
            sc.checked.get(),
            "Check",
            move |state: &mut PlaygroundState, value| {
                sc.checked.set(value);
                consumed(state, "Checkbox");
            },
        ))
        .child(SizedBox(Some(12.0), None))
        .child(
            radio(sc.radio_on.get(), "Radio").on_select(move |state: &mut PlaygroundState| {
                sc.radio_on.set(true);
                consumed(state, "Radio");
            }),
        )
        .child(SizedBox(Some(12.0), None))
        .child(SizedBox(Some(120.0), None).child(slider(
            sc.level.get(),
            move |state: &mut PlaygroundState, value| {
                sc.level.set(value);
                consumed(state, "Slider");
            },
        )))
        .child(SizedBox(Some(12.0), None))
        .child(
            SizedBox(Some(160.0), None).child(
                text_input(sc.field.get(), move |state: &mut PlaygroundState, value| {
                    sc.field.set(value);
                    consumed(state, "TextInput: typed text");
                })
                .placeholder("Type here"),
            ),
        )
}

/// The three tab selector buttons plus the selected tab's body.
fn tab_area(sc: ShortcutsState) -> impl View<PlaygroundState> + use<> {
    let selected = sc.tab.get();
    let renamed = sc.renamed.get();
    let tab_button = move |tab: usize| {
        button(
            format!("{} ({})", tab_name(renamed, tab), tab + 1),
            move |state: &mut PlaygroundState| {
                sc.tab.set(tab);
                consumed(state, format!("Button: tab {}", tab + 1));
            },
        )
        .style(if tab == selected {
            ButtonStyle::Primary
        } else {
            ButtonStyle::Secondary
        })
        .small()
    };
    column()
        .child(
            row()
                .child(tab_button(0))
                .child(SizedBox(Some(8.0), None))
                .child(tab_button(1))
                .child(SizedBox(Some(8.0), None))
                .child(tab_button(2)),
        )
        .child(SizedBox(None, Some(8.0)))
        .child(text(format!("Tab body: {}", tab_name(renamed, selected))).size(12.0))
}

/// The side pane shown while `pane_open` is set.
fn pane() -> impl View<PlaygroundState> + use<> {
    let theme = theme();
    let scheme = theme.scheme();
    container(Padding(
        EdgeInsets::all(12.0),
        column()
            .child(text("Side pane").size(13.0).color(accent()))
            .child(text("Toggled by Mod+B").size(11.0).color(muted())),
    ))
    .fill(scheme.surface_container)
    .radius(8.0)
    .size(PANE_W, 80.0)
}

/// The hold-to-compare readout: a swatch and a line that switch while `\` is held.
fn compare(sc: ShortcutsState) -> impl View<PlaygroundState> + use<> {
    let held = sc.comparing.get();
    let (label, color) = if held {
        ("comparing", accent())
    } else {
        ("released", muted())
    };
    row()
        .child(
            container(SizedBox::<PlaygroundState>(None, None))
                .fill(color)
                .radius(4.0)
                .size(16.0, 16.0),
        )
        .child(SizedBox(Some(8.0), None))
        .child(text(format!("Hold \\ to compare: {label}")).size(12.0))
}

/// A modifier set as `shift+ctrl+alt+meta` (only the held ones), or `none`.
pub fn modifiers_name(modifiers: Modifiers) -> String {
    let held: Vec<&str> = [
        (modifiers.shift, "shift"),
        (modifiers.ctrl, "ctrl"),
        (modifiers.alt, "alt"),
        (modifiers.meta, "meta"),
    ]
    .into_iter()
    .filter_map(|(on, name)| on.then_some(name))
    .collect();
    if held.is_empty() {
        String::from("none")
    } else {
        held.join("+")
    }
}

/// A key's name for the readout and the log: never composed text, only the key.
fn key_name(key: &Key) -> String {
    match key {
        Key::Character(text) => text.clone(),
        Key::Named(named) => format!("{named:?}"),
    }
}

/// One `playground-keys:` log line.
fn emit(line: &str) {
    log::info!("playground-keys: {line}");
}

/// The key probe's box size, in logical px.
const PROBE_SIZE: (f64, f64) = (220.0, 28.0);

/// The probe's box fill and its ring while focused / unfocused.
const PROBE_FILL: Color = Color::from_rgb8(0x1C, 0x2A, 0x3A);
const PROBE_RING_ON: Color = Color::from_rgb8(0x7F, 0xD1, 0xFF);
const PROBE_RING_OFF: Color = Color::from_rgb8(0x44, 0x4A, 0x52);

/// The view of the focusable, non-editable key probe.
struct KeyProbe {
    readout: RwSignal<ProbeReadout>,
}

/// The probe's retained widget: observes keys while focused and declines them all.
struct KeyProbeWidget {
    readout: RwSignal<ProbeReadout>,
    /// The lowercase names of the keys seen down and not yet up.
    held: Vec<String>,
}

impl<State: 'static> View<State> for KeyProbe {
    type Element = KeyProbeWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> KeyProbeWidget {
        KeyProbeWidget {
            readout: self.readout,
            held: Vec::new(),
        }
    }

    fn rebuild(
        &self,
        _prev: &Self,
        _element: &mut KeyProbeWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

impl KeyProbeWidget {
    fn publish(&self, change: impl FnOnce(&mut ProbeReadout)) {
        let held = self.held.len();
        self.readout.update(|readout| {
            change(readout);
            readout.held = held;
        });
    }
}

impl Widget for KeyProbeWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(PROBE_SIZE.0, PROBE_SIZE.1))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let origin = ctx.origin();
        let size = ctx.size();
        let ring = if ctx.has_focus() {
            PROBE_RING_ON
        } else {
            PROBE_RING_OFF
        };
        scene.fill_rounded_rect(origin, size, 4.0, ring);
        scene.fill_rounded_rect(
            Point::new(origin.x + 2.0, origin.y + 2.0),
            Size::new((size.width - 4.0).max(0.0), (size.height - 4.0).max(0.0)),
            3.0,
            PROBE_FILL,
        );
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Pointer(p) if p.phase == PointerPhase::Down => {
                let size = ctx.size();
                let inside = p.position.x >= 0.0
                    && p.position.y >= 0.0
                    && p.position.x <= size.width
                    && p.position.y <= size.height;
                if !inside {
                    return EventResult::Ignored;
                }
                // Focus on tap; no IME state is published, so no soft keyboard.
                ctx.request_focus();
                let modifiers = ctx.modifiers();
                // A tap re-anchors the held count: a release that landed
                // elsewhere while focus was away never reached the probe.
                self.held.clear();
                self.publish(|readout| readout.pointer = Some(modifiers));
                emit(&format!(
                    "pointer-down modifiers={}",
                    modifiers_name(modifiers)
                ));
                ctx.request_redraw();
                EventResult::Handled
            }
            InputEvent::Key(k) if ctx.has_focus() => {
                let name = key_name(&k.key);
                if !k.repeat && !self.held.contains(&name.to_lowercase()) {
                    self.held.push(name.to_lowercase());
                }
                let seen = ProbeKey {
                    key: name.clone(),
                    modifiers: k.modifiers,
                    repeat: k.repeat,
                };
                self.publish(|readout| readout.press = Some(seen));
                emit(&format!(
                    "press key={name} modifiers={} repeat={}",
                    modifiers_name(k.modifiers),
                    k.repeat
                ));
                // Declined: the chords and bare letters below still answer.
                EventResult::Ignored
            }
            InputEvent::KeyUp(k) if ctx.has_focus() => {
                let name = key_name(&k.key);
                self.held.retain(|held| *held != name.to_lowercase());
                let seen = ProbeKey {
                    key: name.clone(),
                    modifiers: k.modifiers,
                    repeat: false,
                };
                self.publish(|readout| readout.release = Some(seen));
                emit(&format!(
                    "release key={name} modifiers={}",
                    modifiers_name(k.modifiers)
                ));
                EventResult::Ignored
            }
            _ => EventResult::Ignored,
        }
    }
}

/// `last press` / `last release` as one readout phrase.
fn describe_key(seen: &Option<ProbeKey>, with_repeat: bool) -> String {
    match seen {
        None => String::from("none"),
        Some(seen) if with_repeat => format!(
            "{} modifiers={} repeat={}",
            seen.key,
            modifiers_name(seen.modifiers),
            seen.repeat
        ),
        Some(seen) => format!("{} modifiers={}", seen.key, modifiers_name(seen.modifiers)),
    }
}

/// The bare-letter counters and the key probe with its readouts.
fn probe_panel(sc: ShortcutsState) -> impl View<PlaygroundState> + use<> {
    let [i, z] = sc.letter_counts.get();
    let readout = sc.probe.get();
    let pointer = match readout.pointer {
        Some(modifiers) => modifiers_name(modifiers),
        None => String::from("none yet"),
    };
    column()
        .child(text(format!("Bare letters: I {i} | Z {z}")).size(12.0))
        .child(SizedBox(None, Some(8.0)))
        .child(
            text("Key probe (tap to focus; it declines every key):")
                .size(11.0)
                .color(muted()),
        )
        .child(SizedBox(None, Some(4.0)))
        .child(KeyProbe { readout: sc.probe })
        .child(SizedBox(None, Some(4.0)))
        .child(
            text(format!(
                "Last press: {}",
                describe_key(&readout.press, true)
            ))
            .size(12.0),
        )
        .child(
            text(format!(
                "Last release: {}",
                describe_key(&readout.release, false)
            ))
            .size(12.0),
        )
        .child(text(format!("Keys held: {}", readout.held)).size(12.0))
        .child(text(format!("Pointer-down modifiers: {pointer}")).size(12.0))
}

/// The next focus-ring policy in the page's cycle.
fn next_policy(policy: FocusRingPolicy) -> FocusRingPolicy {
    match policy {
        FocusRingPolicy::KeyboardOnly => FocusRingPolicy::Always,
        FocusRingPolicy::Always => FocusRingPolicy::Never,
        FocusRingPolicy::Never => FocusRingPolicy::KeyboardOnly,
    }
}

/// The menu readouts and the two focus-behaviour buttons.
fn menu_panel(sc: ShortcutsState) -> impl View<PlaygroundState> + use<> {
    let counts = sc.menu_counts.get();
    let names = ["palette", "count", "copy", "help", "disabled", "nochord"];
    let counts_line = names
        .iter()
        .zip(counts)
        .map(|(name, n)| format!("{name} {n}"))
        .collect::<Vec<_>>()
        .join(" | ");
    let last = match menu_events().latest.get() {
        Some(event) => format!("{} #{}", event.id, event.sequence),
        None => String::from("none"),
    };
    let policy = sc.ring_policy.get();
    let traversal = sc.tab_traversal.get();
    column()
        .child(text(format!("Menu handler counts: {counts_line}")).size(12.0))
        .child(text(format!("Last menu event: {last}")).size(12.0))
        .child(SizedBox(None, Some(8.0)))
        .child(
            row()
                .child(
                    button(
                        format!("Focus ring: {policy:?}"),
                        move |state: &mut PlaygroundState| {
                            let next = next_policy(sc.ring_policy.get());
                            sc.ring_policy.set(next);
                            frust::set_focus_ring_policy(next);
                            consumed(state, format!("Button: focus ring {next:?}"));
                        },
                    )
                    .style(ButtonStyle::Secondary)
                    .small(),
                )
                .child(SizedBox(Some(8.0), None))
                .child(
                    button(
                        format!("Tab traversal: {}", if traversal { "on" } else { "off" }),
                        move |state: &mut PlaygroundState| {
                            let next = !sc.tab_traversal.get();
                            sc.tab_traversal.set(next);
                            frust::set_tab_traversal(next);
                            consumed(state, format!("Button: tab traversal {next}"));
                        },
                    )
                    .style(ButtonStyle::Secondary)
                    .small(),
                ),
        )
}

/// The page body under the palette portal's header.
fn body(sc: ShortcutsState) -> impl View<PlaygroundState> + use<> {
    let readout = format!("Last key consumer: {}", sc.last_consumer.get());
    let main = column()
        .child(
            text(
                "Mod+K or ? opens the palette (Escape closes it); Mod+B toggles the side \
                 pane; F2 renames tab one; 1 / 2 / 3 select a tab; Tab / Shift+Tab walk \
                 the controls below.",
            )
            .size(11.0)
            .color(muted()),
        )
        .child(SizedBox(None, Some(12.0)))
        .child(control_row(sc))
        .child(SizedBox(None, Some(12.0)))
        .child(tab_area(sc))
        .child(SizedBox(None, Some(12.0)))
        .child(text(readout).size(12.0))
        .child(SizedBox(None, Some(12.0)))
        .child(compare(sc))
        .child(SizedBox(None, Some(12.0)))
        .child(probe_panel(sc))
        .child(SizedBox(None, Some(12.0)))
        .child(menu_panel(sc));
    row()
        .child(SizedBox(Some(560.0), None).child(main))
        .child(SizedBox(Some(12.0), None))
        .child(if sc.pane_open.get() {
            Either::Left(pane())
        } else {
            Either::Right(SizedBox::<PlaygroundState>(None, Some(0.0)))
        })
}

/// See the page-fn contract in [`crate::pages`].
pub fn page(state: &PlaygroundState) -> impl View<PlaygroundState> {
    let sc = state.shortcuts;
    {
        let open = sc.palette_open.get();
        let portal = overlay_portal(header(sc))
            .overlay(open.then(|| palette(sc)))
            .placement(OverlayPlacement::on(OverlaySide::Bottom))
            .keys(if open {
                OverlayKeys::Modal
            } else {
                OverlayKeys::Pass
            })
            .on_escape(move |state: &mut PlaygroundState| {
                sc.palette_open.set(false);
                sc.query.set(String::new());
                consumed(state, "Escape: palette closed");
            });
        let mut view = shortcuts(Padding(
            EdgeInsets::all(16.0),
            column()
                .child(portal)
                .child(SizedBox(None, Some(12.0)))
                .child(body(sc)),
        ))
        .global(
            "Mod+K",
            "Open palette",
            move |state: &mut PlaygroundState| {
                sc.palette_open.set(true);
                consumed(state, "Mod+K: palette opened");
            },
        )
        .global(
            "?",
            "Open palette with ?",
            move |state: &mut PlaygroundState| {
                sc.palette_open.set(true);
                consumed(state, "?: palette opened");
            },
        )
        .on(
            "Mod+B",
            "Toggle side pane",
            move |state: &mut PlaygroundState| {
                sc.pane_open.update(|open| *open = !*open);
                consumed(state, "Mod+B: pane toggled");
            },
        )
        .on("1", "Select tab one", move |state: &mut PlaygroundState| {
            sc.tab.set(0);
            consumed(state, "1: tab one");
        })
        .on("2", "Select tab two", move |state: &mut PlaygroundState| {
            sc.tab.set(1);
            consumed(state, "2: tab two");
        })
        .on(
            "3",
            "Select tab three",
            move |state: &mut PlaygroundState| {
                sc.tab.set(2);
                consumed(state, "3: tab three");
            },
        )
        .on_hold(
            "\\",
            "Hold to compare",
            move |state: &mut PlaygroundState, held: bool| {
                sc.comparing.set(held);
                consumed(
                    state,
                    if held {
                        "\\: comparing"
                    } else {
                        "\\: released"
                    },
                );
            },
        )
        .on("I", "Count bare I", move |state: &mut PlaygroundState| {
            sc.letter_counts.update(|counts| counts[0] += 1);
            emit("bare key=I");
            consumed(state, "I: counted");
        })
        .on("Z", "Count bare Z", move |state: &mut PlaygroundState| {
            sc.letter_counts.update(|counts| counts[1] += 1);
            emit("bare key=Z");
            consumed(state, "Z: counted");
        })
        .on(
            "F2",
            "Toggle tab one rename",
            move |state: &mut PlaygroundState| {
                sc.renamed.update(|on| *on = !*on);
                consumed(state, "F2: tab one rename toggled");
            },
        );
        for (index, id) in MENU_IDS.into_iter().enumerate() {
            view = view.on_menu(id, move |state: &mut PlaygroundState| {
                sc.menu_counts.update(|counts| counts[index] += 1);
                if index == 0 {
                    sc.palette_open.set(true);
                }
                consumed(state, format!("Menu: {id}"));
            });
        }
        view
    }
}
