//! Keyboard shortcuts: the [`Chord`] spec and the per-paint declaration table behind
//! [`PaintCtx::register_shortcut`](crate::widget::PaintCtx::register_shortcut).
//!
//! A widget declares a [`ShortcutDecl`] from its own `paint`, exactly like an overlay entry: the
//! root clears the table every paint, so a declarer that stops declaring (or unmounts) stops
//! matching after the next paint, with nothing to unregister. A declaration made while the root
//! paints a floated pod is stamped with that pod's [`OverlayKey`].
//!
//! A `Key` the focus path left unhandled is matched against the last paint's table in tier
//! order — declarations stamped with the topmost interactive overlay, then main-tree
//! [`ShortcutScope::Local`], then [`ShortcutScope::AppGlobal`] — newest declaration first within
//! a tier. While a modal pod is registered only that pod's tier is tried. Each candidate gets an [`InputEvent::Shortcut`](crate::event::InputEvent::Shortcut)
//! broadcast (wrapped in an overlay event for a stamped one); the declarer answers `Handled`, and
//! an unanswered delivery falls through to the next candidate.
//!
//! The per-thread slots behind it are single-threaded RAII brackets, each scoped to one root's pass
//! at a time and safe to re-enter: `shortcut_table` collects a paint pass's declarations and
//! `shortcut_pass_open` guards it; `current_overlay` stamps those made while a pod paints;
//! `shortcut_handled` and `key_forward`/`key_forward_open` bracket one key dispatch;
//! `ambient_hints` holds the running root's hints for [`shortcut_hints`].

use std::fmt;
use std::rc::Rc;

use reactive_graph::signal::ArcTrigger;
use reactive_graph::traits::{Notify, Track};

use crate::event::{Key, KeyEvent, Modifiers, NamedKey, PassBracket};
use crate::overlay::OverlayKey;
use crate::thread_state;

/// Whether `Mod` means Command (Apple targets) or Ctrl (everything else, `wasm32` included).
const MOD_IS_META: bool = cfg!(any(target_os = "macos", target_os = "ios"));

/// A shortcut's identity, owned by its declarer and quoted back by its delivery.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ShortcutId(u64);

impl ShortcutId {
    /// Allocate an id unique on this thread. Call once when the declarer is built.
    pub fn next() -> Self {
        ShortcutId(thread_state::with(|t| {
            let id = t.next_shortcut_id.get();
            t.next_shortcut_id.set(id.wrapping_add(1));
            id
        }))
    }

    /// The raw integer, for map keys; allocation order is not a contract.
    pub fn value(self) -> u64 {
        self.0
    }
}

/// Which tier a main-tree declaration joins; an overlay-stamped one is always tried first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShortcutScope {
    /// Tried before every app-global declaration.
    Local,
    /// The last tier: whatever no overlay or local declaration answered.
    AppGlobal,
}

/// A key plus the exact modifier set it must be pressed with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chord {
    /// A character key is stored lowercased and matched case-insensitively.
    pub key: Key,
    pub mods: Modifiers,
}

/// Why [`Chord::parse`] refused a spec.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChordParseError {
    /// The spec was empty or whitespace.
    Empty,
    /// A token that is neither a modifier nor a key name.
    UnknownToken(String),
    /// A key the input vocabulary cannot deliver. Reserved: every key name the parser knows,
    /// function keys `F1`..`F24` included, is deliverable, so nothing produces it today.
    UnsupportedKey(String),
    /// Only modifiers, or an empty token between two `+`.
    MissingKey,
    /// More than one non-modifier token.
    MultipleKeys,
}

impl fmt::Display for ChordParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChordParseError::Empty => f.write_str("empty chord"),
            ChordParseError::UnknownToken(token) => write!(f, "unknown chord token `{token}`"),
            ChordParseError::UnsupportedKey(token) => {
                write!(f, "key `{token}` is not in the input vocabulary")
            }
            ChordParseError::MissingKey => f.write_str("chord names no key"),
            ChordParseError::MultipleKeys => f.write_str("chord names more than one key"),
        }
    }
}

impl std::error::Error for ChordParseError {}

impl Chord {
    /// A chord from its parts; a character key is lowercased so it matches either case, and a
    /// Shift-insensitive symbol key (see [`Chord::matches`]) drops `mods.shift`.
    pub fn new(key: Key, mods: Modifiers) -> Self {
        let key = match key {
            Key::Character(text) => Key::Character(text.to_lowercase()),
            named => named,
        };
        let mut mods = mods;
        if shift_insensitive(&key) {
            mods.shift = false;
        }
        Chord { key, mods }
    }

    /// Parse `"Mod+K"`, `"Shift+Tab"`, `"Ctrl+Shift+P"`, `"1"`, `"F2"`: `+`-separated, case-insensitive
    /// modifiers then one key. `Mod` is Command on macOS/iOS and Ctrl elsewhere, chosen at compile
    /// time, so a web build running on a Mac maps it to Ctrl. A symbol key (`+`, `?`, `!`) ignores
    /// Shift, so `"Shift+?"` parses as `"?"`; spell `Shift+1` as `!`.
    pub fn parse(spec: &str) -> Result<Chord, ChordParseError> {
        let spec = spec.trim();
        if spec.is_empty() {
            return Err(ChordParseError::Empty);
        }
        // A trailing `++` names the plus key itself.
        let (head, plus) = match spec.strip_suffix("++") {
            Some(head) => (head, true),
            None if spec == "+" => ("", true),
            None => (spec, false),
        };
        let mut mods = Modifiers::default();
        let mut key = plus.then(|| Key::Character("+".to_string()));
        let tokens = (!head.is_empty()).then(|| head.split('+'));
        for token in tokens.into_iter().flatten() {
            let token = token.trim();
            if token.is_empty() {
                return Err(ChordParseError::MissingKey);
            }
            if apply_modifier(&mut mods, token) {
                continue;
            }
            let parsed = parse_key(token)?;
            if key.replace(parsed).is_some() {
                return Err(ChordParseError::MultipleKeys);
            }
        }
        let key = key.ok_or(ChordParseError::MissingKey)?;
        Ok(Chord::new(key, mods))
    }

    /// Whether `event` presses this chord: the same key (characters case-insensitively) and
    /// exactly the same modifiers. A symbol key (a character that is neither alphanumeric nor
    /// whitespace) ignores `event.modifiers.shift`, because shells report Shift for the keys
    /// that need it; ctrl, alt and meta still compare. An auto-repeat matches like a fresh press.
    pub fn matches(&self, event: &KeyEvent) -> bool {
        let mut held = event.modifiers;
        if shift_insensitive(&self.key) {
            held.shift = false;
        }
        if held != self.mods {
            return false;
        }
        match (&self.key, &event.key) {
            (Key::Named(want), Key::Named(got)) => want == got,
            (Key::Character(want), Key::Character(got)) => *want == got.to_lowercase(),
            _ => false,
        }
    }

    /// The chord as a hint surface shows it, by `Mod`'s compile-time rule: `"⌘K"`, `"⇧⌘P"` on
    /// macOS/iOS (symbols in ⌃⌥⇧⌘ order, unseparated), `"Ctrl+K"`, `"Ctrl+Shift+P"` elsewhere.
    pub fn display(&self) -> String {
        self.display_for(MOD_IS_META)
    }

    fn display_for(&self, apple: bool) -> String {
        let m = self.mods;
        let key = key_label(&self.key, apple);
        let held = if apple {
            [(m.ctrl, "⌃"), (m.alt, "⌥"), (m.shift, "⇧"), (m.meta, "⌘")]
        } else {
            [
                (m.ctrl, "Ctrl"),
                (m.alt, "Alt"),
                (m.shift, "Shift"),
                (m.meta, "Super"),
            ]
        };
        let mut parts: Vec<&str> = held.iter().filter(|(on, _)| *on).map(|(_, n)| *n).collect();
        parts.push(&key);
        parts.join(if apple { "" } else { "+" })
    }
}

/// Whether `key` is a symbol character whose Shift state a chord ignores.
fn shift_insensitive(key: &Key) -> bool {
    match key {
        Key::Character(text) => {
            !text.is_empty()
                && text
                    .chars()
                    .all(|c| !c.is_alphanumeric() && !c.is_whitespace())
        }
        Key::Named(_) => false,
    }
}

/// How [`Chord::display`] names `key`: characters uppercased, Apple's key symbols when `apple`.
fn key_label(key: &Key, apple: bool) -> String {
    let named = match key {
        Key::Character(text) if text == " " => "Space",
        Key::Character(text) => return text.to_uppercase(),
        Key::Named(named) => match (named, apple) {
            (NamedKey::Enter, true) => "↩",
            (NamedKey::Enter, false) => "Enter",
            (NamedKey::Backspace, true) => "⌫",
            (NamedKey::Backspace, false) => "Backspace",
            (NamedKey::Delete, true) => "⌦",
            (NamedKey::Delete, false) => "Delete",
            (NamedKey::Escape, true) => "⎋",
            (NamedKey::Escape, false) => "Esc",
            (NamedKey::Tab, true) => "⇥",
            (NamedKey::Tab, false) => "Tab",
            (NamedKey::ArrowLeft, _) => "←",
            (NamedKey::ArrowRight, _) => "→",
            (NamedKey::ArrowUp, _) => "↑",
            (NamedKey::ArrowDown, _) => "↓",
            (NamedKey::Home, _) => "Home",
            (NamedKey::End, _) => "End",
            (NamedKey::PageUp, true) => "⇞",
            (NamedKey::PageUp, false) => "PgUp",
            (NamedKey::PageDown, true) => "⇟",
            (NamedKey::PageDown, false) => "PgDn",
            (NamedKey::Insert, _) => "Insert",
            (NamedKey::Copy, _) => "Copy",
            (NamedKey::Cut, _) => "Cut",
            (NamedKey::Paste, _) => "Paste",
            (
                NamedKey::F1
                | NamedKey::F2
                | NamedKey::F3
                | NamedKey::F4
                | NamedKey::F5
                | NamedKey::F6
                | NamedKey::F7
                | NamedKey::F8
                | NamedKey::F9
                | NamedKey::F10
                | NamedKey::F11
                | NamedKey::F12
                | NamedKey::F13
                | NamedKey::F14
                | NamedKey::F15
                | NamedKey::F16
                | NamedKey::F17
                | NamedKey::F18
                | NamedKey::F19
                | NamedKey::F20
                | NamedKey::F21
                | NamedKey::F22
                | NamedKey::F23
                | NamedKey::F24,
                _,
            ) => return format!("F{}", named.function_number().unwrap_or(0)),
        },
    };
    named.to_string()
}

/// Set the modifier `token` names and return `true`, or `false` when it names none.
fn apply_modifier(mods: &mut Modifiers, token: &str) -> bool {
    match token.to_ascii_lowercase().as_str() {
        "mod" if MOD_IS_META => mods.meta = true,
        "mod" => mods.ctrl = true,
        "ctrl" | "control" => mods.ctrl = true,
        "shift" => mods.shift = true,
        "alt" | "option" | "opt" => mods.alt = true,
        "meta" | "cmd" | "command" | "super" | "win" => mods.meta = true,
        _ => return false,
    }
    true
}

/// The key one non-modifier token names.
fn parse_key(token: &str) -> Result<Key, ChordParseError> {
    if token.chars().count() == 1 {
        return Ok(Key::Character(token.to_lowercase()));
    }
    let lower = token.to_ascii_lowercase();
    let named = match lower.as_str() {
        "enter" | "return" => NamedKey::Enter,
        "backspace" => NamedKey::Backspace,
        "delete" | "del" => NamedKey::Delete,
        "left" | "arrowleft" => NamedKey::ArrowLeft,
        "right" | "arrowright" => NamedKey::ArrowRight,
        "up" | "arrowup" => NamedKey::ArrowUp,
        "down" | "arrowdown" => NamedKey::ArrowDown,
        "home" => NamedKey::Home,
        "end" => NamedKey::End,
        "pageup" | "pgup" => NamedKey::PageUp,
        "pagedown" | "pgdn" => NamedKey::PageDown,
        "escape" | "esc" => NamedKey::Escape,
        "tab" => NamedKey::Tab,
        "insert" | "ins" => NamedKey::Insert,
        "copy" => NamedKey::Copy,
        "cut" => NamedKey::Cut,
        "paste" => NamedKey::Paste,
        "space" => return Ok(Key::Character(" ".to_string())),
        _ => match function_key(&lower) {
            Some(named) => named,
            None => return Err(ChordParseError::UnknownToken(token.to_string())),
        },
    };
    Ok(Key::Named(named))
}

/// `f1`..`f24` (already lowercased) as a function key.
fn function_key(lower: &str) -> Option<NamedKey> {
    let digits = lower.strip_prefix('f')?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    NamedKey::function(digits.parse::<u8>().ok()?)
}

/// One shortcut a widget declares for the paint pass in progress.
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutDecl {
    pub id: ShortcutId,
    pub chord: Chord,
    /// What a hint surface shows for it.
    pub label: String,
    pub scope: ShortcutScope,
    /// The group a hint list files it under, when the declaring widget named one.
    pub group: Option<String>,
}

/// One declaration as a palette or help overlay lists it
/// ([`RenderRoot::shortcut_hints`](crate::app::RenderRoot::shortcut_hints)).
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutHint {
    pub chord: Chord,
    pub label: String,
    pub scope: ShortcutScope,
    /// The group its declaration named; `None` for ungrouped and menu-derived hints.
    pub group: Option<String>,
}

/// One item of the app menu table ([`RenderRoot::set_menu_commands`](crate::app::RenderRoot::set_menu_commands)).
#[derive(Clone, Debug, PartialEq)]
pub struct MenuCommand {
    pub id: Rc<str>,
    pub label: String,
    pub chord: Option<Chord>,
    pub enabled: bool,
    /// The host menu consumes this chord's key and reports an activation instead.
    pub native: bool,
}

/// How a menu item was activated: clicked, or by its keyboard accelerator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuTrigger {
    Pointer,
    Accelerator,
}

/// What one paint-pass entry declares: a shortcut, or the handler of a menu item.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Declared {
    Shortcut(ShortcutDecl),
    MenuHandler { id: ShortcutId, item: Rc<str> },
}

/// A declaration as the root keeps it: stamped with the floated pod that declared it, if any.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ShortcutEntry {
    pub(crate) declared: Declared,
    pub(crate) overlay: Option<OverlayKey>,
}

impl ShortcutEntry {
    fn decl(&self) -> Option<&ShortcutDecl> {
        match &self.declared {
            Declared::Shortcut(decl) => Some(decl),
            Declared::MenuHandler { .. } => None,
        }
    }
}

/// The [`PassBracket`] around one declaration pass: enter clears, `take` drains.
pub(crate) struct ShortcutPaintPass(PassBracket<Vec<ShortcutEntry>>);

impl ShortcutPaintPass {
    pub(crate) fn enter() -> Self {
        ShortcutPaintPass(PassBracket::enter(
            |t| &t.shortcut_table,
            |t| &t.shortcut_pass_open,
        ))
    }

    pub(crate) fn take(&self) -> Vec<ShortcutEntry> {
        self.0.take()
    }
}

/// Record `declared` in this thread's open pass, stamped with the pod being painted.
pub(crate) fn register(declared: Declared) {
    thread_state::with(|t| {
        let overlay = t.current_overlay.get();
        let mut entries = t.shortcut_table.take();
        entries.push(ShortcutEntry { declared, overlay });
        t.shortcut_table.set(entries);
    });
}

/// Stamps declarations with `key` while held; restores the enclosing stamp on drop.
pub(crate) struct OverlayStamp(Option<OverlayKey>);

impl OverlayStamp {
    pub(crate) fn enter(key: OverlayKey) -> Self {
        OverlayStamp(thread_state::with(|t| t.current_overlay.replace(Some(key))))
    }
}

impl Drop for OverlayStamp {
    fn drop(&mut self) {
        thread_state::with(|t| t.current_overlay.set(self.0));
    }
}

/// Note that a widget answered a shortcut delivery `Handled` (behind `ChildPod`'s dispatch).
pub(crate) fn note_handled() {
    thread_state::with(|t| t.shortcut_handled.set(true));
}

/// Brackets one delivery's handled flag: enter lowers it, drop restores the enclosing value.
pub(crate) struct DeliveryProbe(bool);

impl DeliveryProbe {
    pub(crate) fn enter() -> Self {
        DeliveryProbe(thread_state::with(|t| t.shortcut_handled.replace(false)))
    }

    /// Whether a widget answered this delivery.
    pub(crate) fn handled(&self) -> bool {
        thread_state::with(|t| t.shortcut_handled.get())
    }
}

impl Drop for DeliveryProbe {
    fn drop(&mut self) {
        thread_state::with(|t| t.shortcut_handled.set(self.0));
    }
}

/// Record a forward request (behind `EventCtx::forward_declined_keys_to`); last writer wins.
pub(crate) fn request_key_forward(key: OverlayKey) {
    thread_state::with(|t| t.key_forward.set(Some(key)));
}

/// The [`PassBracket`] around one event pass's forward request: enter clears, `take` drains.
pub(crate) struct KeyForwardPass(PassBracket<Option<OverlayKey>>);

impl KeyForwardPass {
    pub(crate) fn enter() -> Self {
        KeyForwardPass(PassBracket::enter(
            |t| &t.key_forward,
            |t| &t.key_forward_open,
        ))
    }

    pub(crate) fn take(&self) -> Option<OverlayKey> {
        self.0.take()
    }
}

/// The hints of the root whose rebuild, event pass or menu activation is running on this thread:
/// its last paint's declarations, then its menu chords, lagging one paint like
/// [`BuildCtx::shortcut_hints`](crate::view::BuildCtx::shortcut_hints). Empty outside any root
/// pass. Reading it subscribes the ambient reactive observer, so a tracked build re-runs once
/// a paint publishes a different set.
pub fn shortcut_hints() -> Rc<[ShortcutHint]> {
    let (hints, changed) = thread_state::with(|t| {
        let hints = t.ambient_hints.borrow().clone();
        (hints, hints_changed(t))
    });
    changed.track();
    hints.unwrap_or_else(|| Rc::from(Vec::new()))
}

fn hints_changed(t: &thread_state::CoreLocals) -> ArcTrigger {
    t.hints_changed.get_or_init(ArcTrigger::new).clone()
}

/// Tell every observer that read [`shortcut_hints`] that a root published a different set; a
/// thread that never read it has no trigger yet, so nothing to tell.
pub(crate) fn notify_hints_changed() {
    if let Some(trigger) = thread_state::with(|t| t.hints_changed.get().cloned()) {
        trigger.notify();
    }
}

/// Holds a root's hints as the [`shortcut_hints`] snapshot; restores the enclosing one on drop.
pub(crate) struct AmbientHints(Option<Rc<[ShortcutHint]>>);

impl AmbientHints {
    pub(crate) fn enter(hints: &Rc<[ShortcutHint]>) -> Self {
        let held = Some(Rc::clone(hints));
        AmbientHints(thread_state::with(|t| t.ambient_hints.replace(held)))
    }
}

impl Drop for AmbientHints {
    fn drop(&mut self) {
        let outer = self.0.take();
        drop(thread_state::try_with(|t| t.ambient_hints.replace(outer)));
    }
}

/// The last paint's declarations, in paint order: the snapshot `RenderRoot` matches keys against.
#[derive(Clone, Debug, Default)]
pub(crate) struct ShortcutTable {
    entries: Vec<ShortcutEntry>,
}

impl ShortcutTable {
    pub(crate) fn new(entries: Vec<ShortcutEntry>) -> Self {
        Self { entries }
    }

    #[cfg(test)]
    pub(crate) fn entries(&self) -> &[ShortcutEntry] {
        &self.entries
    }

    /// Every shortcut declaration `filter` keeps, reachable or not, as hints in paint order.
    pub(crate) fn hints(&self, mut filter: impl FnMut(&ShortcutHint) -> bool) -> Vec<ShortcutHint> {
        let hints = self.entries.iter().filter_map(ShortcutEntry::decl);
        let hints = hints.map(|decl| ShortcutHint {
            chord: decl.chord.clone(),
            label: decl.label.clone(),
            scope: decl.scope,
            group: decl.group.clone(),
        });
        hints.filter(|hint| filter(hint)).collect()
    }

    /// Every declaration, then each enabled `menu` command with a chord (as `AppGlobal`), as a
    /// shared snapshot, which the owning root hands to its contexts.
    pub(crate) fn publish(&self, menu: &[MenuCommand]) -> Rc<[ShortcutHint]> {
        let mut hints = self.hints(|_| true);
        let commands = menu.iter().filter(|command| command.enabled);
        hints.extend(commands.filter_map(|command| {
            Some(ShortcutHint {
                chord: command.chord.clone()?,
                label: command.label.clone(),
                scope: ShortcutScope::AppGlobal,
                group: None,
            })
        }));
        hints.into()
    }

    /// The handlers declared for menu `item`, as `(id, overlay stamp)` in delivery order: the
    /// `top_overlay` pod's, then (unless `masked`) the main tree's, newest first in each.
    pub(crate) fn menu_handlers(
        &self,
        item: &str,
        top_overlay: Option<OverlayKey>,
        masked: bool,
    ) -> Vec<(ShortcutId, Option<OverlayKey>)> {
        let handlers = self.entries.iter().rev().filter_map(|e| match &e.declared {
            Declared::MenuHandler { id, item: own } if **own == *item => Some((*id, e.overlay)),
            _ => None,
        });
        let reachable =
            handlers.filter(|(_, overlay)| overlay.is_none() || *overlay == top_overlay);
        let (mut out, main): (Vec<_>, Vec<_>) = reachable.partition(|(_, o)| o.is_some());
        if !masked {
            out.extend(main);
        }
        out
    }

    /// The declarations `event` presses, as `(id, overlay stamp)` in delivery order: the
    /// `top_overlay` pod's, then (unless `masked`, a modal pod's mask) main-tree `Local`, then
    /// `AppGlobal`, newest first in each. Any other floated pod's declarations are left out.
    pub(crate) fn candidates(
        &self,
        event: &KeyEvent,
        top_overlay: Option<OverlayKey>,
        masked: bool,
    ) -> Vec<(ShortcutId, Option<OverlayKey>)> {
        let tiers: [&dyn Fn(&ShortcutEntry) -> bool; 3] = [
            &|e| e.overlay.is_some() && e.overlay == top_overlay,
            &|e| e.overlay.is_none() && e.decl().is_some_and(|d| d.scope == ShortcutScope::Local),
            &|e| {
                e.overlay.is_none()
                    && e.decl()
                        .is_some_and(|d| d.scope == ShortcutScope::AppGlobal)
            },
        ];
        let mut out = Vec::new();
        for in_tier in &tiers[..if masked { 1 } else { 3 }] {
            let tier: Vec<_> = self
                .entries
                .iter()
                .rev()
                .filter(|e| in_tier(e))
                .filter_map(|e| Some((e.decl()?, e.overlay)))
                .filter(|(decl, _)| decl.chord.matches(event))
                .map(|(decl, overlay)| (decl.id, overlay))
                .collect();
            #[cfg(debug_assertions)]
            if tier.len() > 1 {
                log::warn!(
                    "frust-core: {} shortcuts in one tier match {:?}; the last declared wins",
                    tier.len(),
                    event.key
                );
            }
            out.extend(tier);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget::PaintCtx;
    use kurbo::{Point, Size};

    fn mods(shift: bool, ctrl: bool, alt: bool, meta: bool) -> Modifiers {
        Modifiers {
            shift,
            ctrl,
            alt,
            meta,
        }
    }

    fn press(key: Key, modifiers: Modifiers) -> KeyEvent {
        KeyEvent {
            key,
            modifiers,
            repeat: false,
        }
    }

    fn character(text: &str) -> Key {
        Key::Character(text.to_string())
    }

    fn decl(chord: &str, scope: ShortcutScope) -> ShortcutDecl {
        ShortcutDecl {
            id: ShortcutId::next(),
            chord: Chord::parse(chord).expect("valid chord"),
            label: chord.to_string(),
            scope,
            group: None,
        }
    }

    #[test]
    fn a_declared_group_reaches_its_hint_and_menu_hints_have_none() {
        let mut grouped = decl("Mod+K", ShortcutScope::Local);
        grouped.group = Some("Panes".to_string());
        let table = ShortcutTable::new(vec![
            ShortcutEntry {
                declared: Declared::Shortcut(grouped),
                overlay: None,
            },
            ShortcutEntry {
                declared: Declared::Shortcut(decl("Mod+B", ShortcutScope::Local)),
                overlay: None,
            },
        ]);
        let menu = [MenuCommand {
            id: "file.open".into(),
            label: "Open".to_string(),
            chord: Some(Chord::parse("Mod+O").unwrap()),
            enabled: true,
            native: false,
        }];
        let hints = table.publish(&menu);
        assert_eq!(hints[0].group.as_deref(), Some("Panes"));
        assert_eq!(hints[1].group, None);
        assert_eq!(hints[2].group, None, "a menu hint is ungrouped");
        let mut regrouped = hints[0].clone();
        assert_eq!(regrouped, hints[0]);
        regrouped.group = Some("Tabs".to_string());
        assert_ne!(regrouped, hints[0], "a group-only change is a change");
    }

    #[test]
    fn mod_maps_to_meta_on_apple_targets_and_ctrl_elsewhere() {
        let chord = Chord::parse("Mod+K").unwrap();
        let apple = cfg!(any(target_os = "macos", target_os = "ios"));
        assert_eq!(chord.mods, mods(false, !apple, false, apple));
        assert_eq!(chord.key, character("k"));
    }

    #[test]
    fn parses_named_keys_modifier_stacks_and_bare_characters() {
        assert_eq!(
            Chord::parse("Shift+Tab").unwrap(),
            Chord::new(Key::Named(NamedKey::Tab), mods(true, false, false, false))
        );
        assert_eq!(
            Chord::parse("Ctrl+Shift+P").unwrap(),
            Chord::new(character("p"), mods(true, true, false, false))
        );
        assert_eq!(
            Chord::parse("1").unwrap(),
            Chord::new(character("1"), Modifiers::default())
        );
        assert_eq!(
            Chord::parse(" cmd + alt + Esc ").unwrap(),
            Chord::new(Key::Named(NamedKey::Escape), mods(false, false, true, true))
        );
        assert_eq!(
            Chord::parse("Ctrl++").unwrap(),
            Chord::new(character("+"), mods(false, true, false, false))
        );
        assert_eq!(Chord::parse("Space").unwrap().key, character(" "));
    }

    #[test]
    fn function_keys_parse_case_blind_and_display_without_apple_symbols() {
        let f2 = Chord::new(Key::Named(NamedKey::F2), Modifiers::default());
        assert_eq!(Chord::parse("F2"), Ok(f2));
        assert_eq!(Chord::parse("f24").unwrap().key, Key::Named(NamedKey::F24));
        assert_eq!(
            Chord::parse("shift+f5").unwrap(),
            Chord::new(Key::Named(NamedKey::F5), mods(true, false, false, false))
        );
        let ctrl = Chord::parse("Ctrl+F12").unwrap();
        assert_eq!(ctrl.key, Key::Named(NamedKey::F12));
        assert!(ctrl.mods.ctrl);
        let key = Key::Named(NamedKey::F2);
        let cmd_f2 = Chord::new(key.clone(), mods(false, false, false, true));
        assert_eq!(cmd_f2.display_for(true), "⌘F2");
        let ctrl_f2 = Chord::new(key, mods(false, true, false, false));
        assert_eq!(ctrl_f2.display_for(false), "Ctrl+F2");
    }

    #[test]
    fn unknown_tokens_and_malformed_specs_are_typed_errors() {
        assert_eq!(
            Chord::parse("Hyper+K"),
            Err(ChordParseError::UnknownToken("Hyper".to_string()))
        );
        assert_eq!(
            Chord::parse("Ctrl+Banana"),
            Err(ChordParseError::UnknownToken("Banana".to_string()))
        );
        assert_eq!(
            Chord::parse("F0"),
            Err(ChordParseError::UnknownToken("F0".to_string()))
        );
        assert_eq!(
            Chord::parse("F25"),
            Err(ChordParseError::UnknownToken("F25".to_string()))
        );
        assert_eq!(Chord::parse("F+1"), Err(ChordParseError::MultipleKeys));
        assert_eq!(Chord::parse(""), Err(ChordParseError::Empty));
        assert_eq!(Chord::parse("Shift"), Err(ChordParseError::MissingKey));
        assert_eq!(Chord::parse("Ctrl+"), Err(ChordParseError::MissingKey));
        assert_eq!(Chord::parse("K+J"), Err(ChordParseError::MultipleKeys));
        let message = Chord::parse("Hyper+K").unwrap_err().to_string();
        assert!(message.contains("Hyper"), "{message}");
    }

    #[test]
    fn matching_is_exact_on_modifiers_case_blind_on_characters_and_ignores_repeat() {
        let chord = Chord::parse("Ctrl+K").unwrap();
        let ctrl = mods(false, true, false, false);
        assert!(chord.matches(&press(character("k"), ctrl)));
        assert!(chord.matches(&press(character("K"), ctrl)));
        let mut held = press(character("k"), ctrl);
        held.repeat = true;
        assert!(chord.matches(&held), "an auto-repeat matches too");
        assert!(!chord.matches(&press(character("k"), Modifiers::default())));
        assert!(!chord.matches(&press(character("k"), mods(true, true, false, false))));
        assert!(!chord.matches(&press(character("j"), ctrl)));
        assert!(!chord.matches(&press(Key::Named(NamedKey::Tab), ctrl)));
    }

    #[test]
    fn chord_parse_reads_page_keys() {
        let page = |name: &str| Chord::parse(name).unwrap();
        assert_eq!(page("PageDown").key, Key::Named(NamedKey::PageDown));
        assert_eq!(page("pgup").key, Key::Named(NamedKey::PageUp));
        let chord = page("Mod+PageUp");
        assert_eq!(chord.key, Key::Named(NamedKey::PageUp));
        assert_eq!(page("PageDown").display_for(false), "PgDn");
        assert_eq!(page("Ctrl+PageUp").display_for(false), "Ctrl+PgUp");
        assert_eq!(page("pgdn"), page("PageDown"));
        assert_eq!(Chord::parse(&chord.display_for(false)), Ok(chord));
    }

    #[test]
    fn display_follows_the_platform_rule() {
        let chord = |spec: &str| Chord::parse(spec).unwrap();
        assert_eq!(chord("Ctrl+K").display_for(false), "Ctrl+K");
        assert_eq!(chord("Ctrl+K").display_for(true), "⌃K");
        assert_eq!(chord("Meta+Shift+P").display_for(true), "⇧⌘P");
        assert_eq!(chord("Meta+Shift+P").display_for(false), "Shift+Super+P");
        assert_eq!(chord("Alt+Ctrl+Space").display_for(false), "Ctrl+Alt+Space");
        assert_eq!(chord("Shift+Tab").display_for(false), "Shift+Tab");
        assert_eq!(chord("Shift+Tab").display_for(true), "⇧⇥");
        assert_eq!(chord("Esc").display_for(false), "Esc");
        assert_eq!(chord("Cmd+Enter").display_for(true), "⌘↩");
        assert_eq!(chord("Cmd+Enter").display_for(false), "Super+Enter");
        assert_eq!(chord("1").display(), "1");
        let apple = cfg!(any(target_os = "macos", target_os = "ios"));
        let expected = if apple { "⌘K" } else { "Ctrl+K" };
        assert_eq!(chord("Mod+K").display(), expected);
    }

    #[test]
    fn publish_snapshots_the_table_as_one_shared_rc() {
        let table = ShortcutTable::new(vec![
            ShortcutEntry {
                declared: Declared::Shortcut(decl("Mod+K", ShortcutScope::AppGlobal)),
                overlay: None,
            },
            ShortcutEntry {
                declared: Declared::Shortcut(decl("Esc", ShortcutScope::Local)),
                overlay: Some(OverlayKey::next()),
            },
        ]);
        let first = table.publish(&[]);
        let labels: Vec<_> = first.iter().map(|h| h.label.as_str()).collect();
        assert_eq!(labels, ["Mod+K", "Esc"]);
        assert!(ShortcutTable::default().publish(&[]).is_empty());
        assert_eq!(first.len(), 2, "a held snapshot is unaffected");
    }

    #[test]
    fn symbol_chords_ignore_shift_and_the_rest_stay_exact() {
        let (ctrl, shift) = (
            mods(false, true, false, false),
            mods(true, false, false, false),
        );
        let both = mods(true, true, false, false);
        let plus = Chord::parse("Ctrl++").unwrap();
        assert!(plus.matches(&press(character("+"), both)));
        assert!(plus.matches(&press(character("+"), ctrl)));
        assert!(
            !plus.matches(&press(character("+"), shift)),
            "ctrl still counts"
        );
        let query = Chord::parse("?").unwrap();
        assert!(query.matches(&press(character("?"), shift)));
        assert!(query.matches(&press(character("?"), Modifiers::default())));
        assert_eq!(Chord::parse("Shift+?").unwrap(), query);
        assert_eq!(query.display_for(false), "?");
        let space = Chord::parse("Shift+Space").unwrap();
        assert!(!space.matches(&press(character(" "), Modifiers::default())));
        assert!(space.matches(&press(character(" "), shift)));
        let digit = Chord::parse("1").unwrap();
        assert!(!digit.matches(&press(character("1"), shift)));
        let palette = Chord::parse("Ctrl+Shift+P").unwrap();
        assert!(!palette.matches(&press(character("p"), ctrl)));
        assert!(palette.matches(&press(character("P"), both)));
    }

    #[test]
    fn hints_list_every_declaration_in_paint_order_through_the_filter() {
        let (global, local, floated) = (
            decl("Mod+K", ShortcutScope::AppGlobal),
            decl("Mod+B", ShortcutScope::Local),
            decl("Esc", ShortcutScope::Local),
        );
        let table = ShortcutTable::new(vec![
            ShortcutEntry {
                declared: Declared::Shortcut(global.clone()),
                overlay: None,
            },
            ShortcutEntry {
                declared: Declared::Shortcut(local.clone()),
                overlay: None,
            },
            ShortcutEntry {
                declared: Declared::Shortcut(floated.clone()),
                overlay: Some(OverlayKey::next()),
            },
        ]);
        let all = table.hints(|_| true);
        let labels: Vec<_> = all.iter().map(|h| h.label.as_str()).collect();
        assert_eq!(labels, ["Mod+K", "Mod+B", "Esc"]);
        assert_eq!(
            all[0],
            ShortcutHint {
                chord: global.chord,
                label: global.label,
                scope: ShortcutScope::AppGlobal,
                group: None,
            }
        );
        let local_only = table.hints(|h| h.scope == ShortcutScope::Local);
        assert_eq!(local_only.len(), 2);
        assert!(ShortcutTable::default().hints(|_| true).is_empty());
    }

    #[test]
    fn candidates_follow_tier_order_newest_first() {
        let (top, other) = (OverlayKey::next(), OverlayKey::next());
        let global = decl("Ctrl+K", ShortcutScope::AppGlobal);
        let local_old = decl("Ctrl+K", ShortcutScope::Local);
        let local_new = decl("Ctrl+K", ShortcutScope::Local);
        let in_top = decl("Ctrl+K", ShortcutScope::AppGlobal);
        let in_other = decl("Ctrl+K", ShortcutScope::Local);
        let unrelated = decl("Ctrl+J", ShortcutScope::Local);
        let stamped = |d: &ShortcutDecl, overlay| ShortcutEntry {
            declared: Declared::Shortcut(d.clone()),
            overlay,
        };
        let table = ShortcutTable::new(vec![
            stamped(&global, None),
            stamped(&local_old, None),
            stamped(&in_top, Some(top)),
            stamped(&local_new, None),
            stamped(&in_other, Some(other)),
            stamped(&unrelated, None),
        ]);
        let event = press(character("k"), mods(false, true, false, false));
        assert_eq!(
            table.candidates(&event, Some(top), false),
            vec![
                (in_top.id, Some(top)),
                (local_new.id, None),
                (local_old.id, None),
                (global.id, None),
            ],
            "overlay tier, then Local (last declared first), then AppGlobal"
        );
        assert_eq!(
            table.candidates(&event, None, false).len(),
            3,
            "with no interactive pod on top, no stamped declaration is reachable"
        );
        assert_eq!(
            table.candidates(&event, Some(top), true),
            vec![(in_top.id, Some(top))],
            "a modal pod masks both main-tree tiers"
        );
    }

    #[test]
    fn menu_handlers_run_the_top_pod_then_the_main_tree_newest_first() {
        let (top, other) = (OverlayKey::next(), OverlayKey::next());
        let ids: Vec<ShortcutId> = (0..5).map(|_| ShortcutId::next()).collect();
        let handler = |id: ShortcutId, item: &str, overlay| ShortcutEntry {
            declared: Declared::MenuHandler {
                id,
                item: item.into(),
            },
            overlay,
        };
        let table = ShortcutTable::new(vec![
            handler(ids[0], "save", None),
            handler(ids[1], "save", Some(top)),
            handler(ids[2], "save", None),
            handler(ids[3], "save", Some(other)),
            handler(ids[4], "open", None),
            ShortcutEntry {
                declared: Declared::Shortcut(decl("Ctrl+S", ShortcutScope::AppGlobal)),
                overlay: None,
            },
        ]);
        assert_eq!(
            table.menu_handlers("save", Some(top), false),
            vec![(ids[1], Some(top)), (ids[2], None), (ids[0], None)]
        );
        assert_eq!(
            table.menu_handlers("save", Some(top), true),
            vec![(ids[1], Some(top))]
        );
        assert_eq!(
            table.menu_handlers("open", None, false),
            vec![(ids[4], None)]
        );
        assert_eq!(table.hints(|_| true).len(), 1, "a handler is no hint");
        let event = press(character("s"), mods(false, true, false, false));
        assert_eq!(table.candidates(&event, None, false).len(), 1);

        let menu = |id: &str, chord: Option<&str>, enabled| MenuCommand {
            id: id.into(),
            label: id.to_string(),
            chord: chord.map(|spec| Chord::parse(spec).unwrap()),
            enabled,
            native: false,
        };
        let commands = [
            menu("save", Some("Ctrl+S"), true),
            menu("about", None, true),
            menu("gone", Some("Ctrl+G"), false),
        ];
        let hints = table.publish(&commands);
        let labels: Vec<_> = hints.iter().map(|h| h.label.as_str()).collect();
        assert_eq!(labels, ["Ctrl+S", "save"]);
        assert_eq!(hints[1].scope, ShortcutScope::AppGlobal);
    }

    #[test]
    fn the_table_is_pass_scoped_and_stamps_the_pod_being_painted() {
        let pass = ShortcutPaintPass::enter();
        let (plain, floated) = (
            decl("1", ShortcutScope::Local),
            decl("2", ShortcutScope::Local),
        );
        let key = OverlayKey::next();
        register(Declared::Shortcut(plain.clone()));
        {
            let _stamp = OverlayStamp::enter(key);
            register(Declared::Shortcut(floated.clone()));
        }
        let drained = pass.take();
        assert_eq!(
            drained.iter().map(|e| e.overlay).collect::<Vec<_>>(),
            vec![None, Some(key)]
        );
        assert!(pass.take().is_empty(), "the drain empties the table");
        drop(pass);
        register(Declared::Shortcut(plain));
        let next = ShortcutPaintPass::enter();
        assert!(next.take().is_empty(), "a stray declaration never leaks in");
    }

    #[test]
    fn declaring_counts_as_a_paint_publication() {
        let _pass = ShortcutPaintPass::enter();
        let mut ctx = PaintCtx::new(Point::ZERO, Size::new(10.0, 10.0));
        assert_eq!(ctx.paint_publications(), 0);
        ctx.register_shortcut(decl("Mod+S", ShortcutScope::AppGlobal));
        assert_eq!(
            ctx.paint_publications(),
            1,
            "a retained boundary must refuse to replay a declaring body"
        );
    }

    #[test]
    fn a_forward_request_is_pass_scoped_and_nests() {
        let (outer_key, inner_key) = (OverlayKey::next(), OverlayKey::next());
        let outer = KeyForwardPass::enter();
        request_key_forward(outer_key);
        {
            let inner = KeyForwardPass::enter();
            assert_eq!(inner.take(), None, "a nested pass starts empty");
            request_key_forward(inner_key);
            assert_eq!(inner.take(), Some(inner_key));
        }
        assert_eq!(
            outer.take(),
            Some(outer_key),
            "and hands the enclosing request back"
        );
        drop(outer);
        request_key_forward(inner_key);
        assert_eq!(
            KeyForwardPass::enter().take(),
            None,
            "a stray request never leaks in"
        );
    }

    #[test]
    fn a_delivery_probe_brackets_the_handled_flag() {
        let outer = DeliveryProbe::enter();
        note_handled();
        {
            let inner = DeliveryProbe::enter();
            assert!(!inner.handled(), "a nested delivery starts unanswered");
        }
        assert!(outer.handled(), "and hands the enclosing answer back");
        drop(outer);
        assert!(!DeliveryProbe::enter().handled());
    }
}
