//! Hardware-keyboard input for the mobile shells: raw platform key data in,
//! [`InputEvent::Key`] / [`InputEvent::KeyUp`] out.
//!
//! Android hands the shell a `keyCode`, its typed and base code points and a
//! meta state; iOS hands it a HID usage, `characters`,
//! `charactersIgnoringModifiers` and modifier flags. The tables here turn
//! either into a frust [`Key`] and [`Modifiers`], and [`HardwareKeys`] decides
//! whether the press reaches the tree. The rule it enforces: typed text reaches
//! a focused field through IME state sync, never as a key event, so a press the
//! platform text system owns ([`route_press`] gives [`KeyRoute::Platform`]) is
//! never delivered while an editable is focused. A focused editable whose IME
//! content type is [`ImeContentType::Terminal`] has no local caret, clipboard
//! chord or word delete for the platform to own, so the platform keeps only its
//! typed text, a bare Enter and Backspace and (iOS) the bare Command clipboard
//! and select-all chords; every named key and every Ctrl or Meta chord reaches
//! the tree. Whether Alt (Option) is a Meta key there is the field's choice,
//! `ImeState::alt_is_meta`: when true an Alt character press is a chord
//! delivered with its base character; when false (the default) it types the
//! layout's character (AltGr+Q gives `@`) and stays with the platform. Neither
//! shell holds mapping
//! logic; both call this module through their FFI glue, with [`KeyAction`] and
//! [`KeyVerdict`] as the shared numeric ABI.

use std::time::Duration;

use web_time::Instant;

use frust_core::{ImeContentType, InputEvent, Key, KeyEvent, Modifiers, NamedKey};

use crate::AppTree;
use crate::pressed_keys::PressedKeys;

/// What a platform key callback reports, as the integer the host glue passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum KeyAction {
    /// A key went down (or auto-repeated).
    Down = 0,
    /// A key came up.
    Up = 1,
    /// Only the modifier state changed.
    Modifiers = 2,
    /// The view lost key focus; every held key is released.
    Cancel = 3,
}

impl KeyAction {
    /// The action for a host code; `None` for an unknown one.
    pub fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(Self::Down),
            1 => Some(Self::Up),
            2 => Some(Self::Modifiers),
            3 => Some(Self::Cancel),
            _ => None,
        }
    }
}

/// What [`HardwareKeys::dispatch`] did with a key, as the integer the host glue
/// reads back to decide whether the platform still sees the event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum KeyVerdict {
    /// Nothing reached the tree; the platform handles the event as usual.
    NotDelivered = 0,
    /// The tree saw the key but no widget took it.
    Delivered = 1,
    /// A widget took the key; the platform must not act on it again.
    Handled = 2,
}

impl KeyVerdict {
    /// The ABI code of this verdict.
    pub fn code(self) -> u8 {
        self as u8
    }
}

/// The mobile platform a key came from; the routing tables differ per platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobilePlatform {
    Android,
    Ios,
}

/// Where a resolved press goes while the tree is focused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRoute {
    /// Dispatch it to the tree as a key event.
    Deliver,
    /// Leave it to the platform text system, which syncs the result back as IME state.
    Platform,
}

/// Decode an Android `KeyEvent.getMetaState()`.
pub fn modifiers_from_android_meta(meta: i32) -> Modifiers {
    Modifiers {
        shift: meta & 0x1 != 0,
        alt: meta & 0x2 != 0,
        ctrl: meta & 0x1000 != 0,
        meta: meta & 0x10000 != 0,
    }
}

/// Decode a UIKit `UIKeyModifierFlags` value.
pub fn modifiers_from_uikit_flags(flags: u32) -> Modifiers {
    Modifiers {
        shift: flags & (1 << 17) != 0,
        ctrl: flags & (1 << 18) != 0,
        alt: flags & (1 << 19) != 0,
        meta: flags & (1 << 20) != 0,
    }
}

/// The named key for an Android `KeyEvent` key code; `None` for a character
/// key and for every system, media, D-pad-centre and modifier key.
pub fn named_from_android_keycode(code: i32) -> Option<NamedKey> {
    Some(match code {
        66 | 160 => NamedKey::Enter,
        67 => NamedKey::Backspace,
        112 => NamedKey::Delete,
        19 => NamedKey::ArrowUp,
        20 => NamedKey::ArrowDown,
        21 => NamedKey::ArrowLeft,
        22 => NamedKey::ArrowRight,
        122 => NamedKey::Home,
        123 => NamedKey::End,
        92 => NamedKey::PageUp,
        93 => NamedKey::PageDown,
        111 => NamedKey::Escape,
        61 => NamedKey::Tab,
        124 => NamedKey::Insert,
        131..=142 => return NamedKey::function((code - 130) as u8),
        277 => NamedKey::Cut,
        278 => NamedKey::Copy,
        279 => NamedKey::Paste,
        _ => return None,
    })
}

/// The named key for a USB HID keyboard usage (`UIKey.keyCode`); `None` for a
/// character key and every usage the framework has no name for.
pub fn named_from_hid_usage(usage: u32) -> Option<NamedKey> {
    Some(match usage {
        0x28 | 0x58 => NamedKey::Enter,
        0x29 => NamedKey::Escape,
        0x2A => NamedKey::Backspace,
        0x2B => NamedKey::Tab,
        0x3A..=0x45 => return NamedKey::function((usage - 0x39) as u8),
        0x68..=0x73 => return NamedKey::function((usage - 0x68 + 13) as u8),
        0x49 => NamedKey::Insert,
        0x4A => NamedKey::Home,
        0x4B => NamedKey::PageUp,
        0x4C => NamedKey::Delete,
        0x4D => NamedKey::End,
        0x4E => NamedKey::PageDown,
        0x4F => NamedKey::ArrowRight,
        0x50 => NamedKey::ArrowLeft,
        0x51 => NamedKey::ArrowDown,
        0x52 => NamedKey::ArrowUp,
        0x7B => NamedKey::Cut,
        0x7C => NamedKey::Copy,
        0x7D => NamedKey::Paste,
        _ => return None,
    })
}

/// The longest character text a key may carry, in bytes.
const MAX_KEY_TEXT_BYTES: usize = 16;

/// What the tree has focused for hardware-key purposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditableFocus {
    /// No active editable.
    None,
    /// An active editable of any content type but Terminal.
    Text,
    /// An active editable whose content type is [`ImeContentType::Terminal`].
    /// `alt_is_meta` is the field's `ImeState::alt_is_meta` choice: whether an Alt
    /// (Option) character press is a Meta chord (true) or typed text (false).
    Terminal { alt_is_meta: bool },
}

/// Derive the [`EditableFocus`] of `app` from its IME state (active, content
/// type and, for a Terminal, `alt_is_meta`).
pub fn editable_focus(app: &(impl AppTree + ?Sized)) -> EditableFocus {
    match app.ime_state() {
        Some(ime) if ime.active => {
            if ime.content_type == ImeContentType::Terminal {
                EditableFocus::Terminal {
                    alt_is_meta: ime.alt_is_meta,
                }
            } else {
                EditableFocus::Text
            }
        }
        _ => EditableFocus::None,
    }
}

/// Resolve a press into a frust [`Key`]. A named key wins. Otherwise a chord
/// (Ctrl or Meta held, or Alt held with no editable focused or with a Terminal
/// one whose `alt_is_meta` is true) uses the `base` text, so `Ctrl+C` reads as
/// `c` and such an `Alt+B` as `b`; plain typing, and Alt on a text editable or
/// on a Terminal with `alt_is_meta` false (AltGr+Q gives `@`), uses `typed`.
/// `focus` says whether an editable, and a Terminal one
/// ([`ImeContentType::Terminal`]), is focused. Empty text, control characters,
/// UIKit's `UIKeyInput*` special strings and text over 16 bytes give `None`.
pub fn resolve_key(
    named: Option<NamedKey>,
    typed: &str,
    base: &str,
    mods: Modifiers,
    focus: EditableFocus,
) -> Option<Key> {
    if let Some(named) = named {
        return Some(Key::Named(named));
    }
    let alt_chord = mods.alt
        && match focus {
            EditableFocus::None => true,
            EditableFocus::Text => false,
            EditableFocus::Terminal { alt_is_meta } => alt_is_meta,
        };
    let chord = mods.ctrl || mods.meta || alt_chord;
    let text = if chord { base } else { typed };
    let rejected = text.is_empty()
        || text.len() > MAX_KEY_TEXT_BYTES
        || text.starts_with("UIKeyInput")
        || text.chars().any(char::is_control);
    (!rejected).then(|| Key::Character(text.to_string()))
}

/// Whether `text` is one of the clipboard and select-all letters.
fn is_edit_letter(text: &str) -> bool {
    matches!(text, "c" | "x" | "v" | "a" | "C" | "X" | "V" | "A")
}

/// Route a resolved press. With no editable focused everything is delivered.
/// With one focused, text and the editing keys the platform text system owns go
/// to the platform: a character without Ctrl/Meta (Alt alone types text), the
/// clipboard and select-all chords (Ctrl on Android; bare Command on iOS),
/// Enter, Backspace and Delete, and on iOS the caret keys under any modifiers.
///
/// A Terminal editable (content type [`ImeContentType::Terminal`]) keeps far
/// less with the platform, on both platforms: a character without Ctrl or Meta
/// (Shift allowed; Alt too unless the field set `alt_is_meta`), a bare Enter, a
/// bare Backspace and, on iOS only, a bare Command+C/X/V/A. Every other press
/// is delivered: every named key (arrows, Home, End, PageUp, PageDown, Delete,
/// Insert, Tab, Escape, function keys) under any modifiers, Enter and
/// Backspace with any modifier held (Alt included), any character with Ctrl or
/// Meta held (Alt alongside or not), Android's Ctrl+C/X/V/A included, and, only
/// with `alt_is_meta` true, a character with Alt held.
///
/// A press delivered but not handled by the app still falls back to the
/// platform's text handling: iOS forwards it to `super`; Android runs its text
/// fallback on the Delivered verdict for an Alt character without Ctrl or Meta,
/// Backspace and forward Delete.
pub fn route_press(
    key: &Key,
    mods: Modifiers,
    focus: EditableFocus,
    platform: MobilePlatform,
) -> KeyRoute {
    let platform_owned = match focus {
        EditableFocus::None => return KeyRoute::Deliver,
        EditableFocus::Terminal { alt_is_meta } => {
            terminal_platform_owned(key, mods, platform, alt_is_meta)
        }
        EditableFocus::Text => text_platform_owned(key, mods, platform),
    };
    if platform_owned {
        KeyRoute::Platform
    } else {
        KeyRoute::Deliver
    }
}

/// Whether bare Command alone is held: UIKit's own clipboard and select-all chord.
fn command_alone(mods: Modifiers) -> bool {
    mods.meta && !mods.ctrl && !mods.shift && !mods.alt
}

/// Whether a focused Terminal editable leaves `key` to the platform; Alt makes a
/// character a chord only when `alt_is_meta`.
fn terminal_platform_owned(
    key: &Key,
    mods: Modifiers,
    platform: MobilePlatform,
    alt_is_meta: bool,
) -> bool {
    match key {
        Key::Character(_) if !mods.ctrl && !mods.meta && !(mods.alt && alt_is_meta) => true,
        Key::Character(text) => {
            platform == MobilePlatform::Ios && command_alone(mods) && is_edit_letter(text)
        }
        Key::Named(NamedKey::Enter | NamedKey::Backspace) => mods == Modifiers::NONE,
        Key::Named(_) => false,
    }
}

/// Whether a focused non-Terminal editable leaves `key` to the platform.
fn text_platform_owned(key: &Key, mods: Modifiers, platform: MobilePlatform) -> bool {
    match key {
        Key::Character(_) if !mods.ctrl && !mods.meta => true,
        Key::Character(text) => match platform {
            MobilePlatform::Android => mods.ctrl && is_edit_letter(text),
            MobilePlatform::Ios => command_alone(mods) && is_edit_letter(text),
        },
        Key::Named(NamedKey::Enter | NamedKey::Backspace | NamedKey::Delete) => true,
        Key::Named(
            NamedKey::ArrowLeft
            | NamedKey::ArrowRight
            | NamedKey::ArrowUp
            | NamedKey::ArrowDown
            | NamedKey::Home
            | NamedKey::End
            | NamedKey::PageUp
            | NamedKey::PageDown,
        ) => platform == MobilePlatform::Ios,
        Key::Named(_) => false,
    }
}

/// How long after its key-down a press's text echo may still arrive (see
/// [`HardwareKeys::take_text_echo`]); a key held longer extends it to the key-up.
///
/// UIKit inserts the Return, or calls `deleteBackward`, for a press it was
/// forwarded from inside that press's own `pressesBegan` pass or on the next
/// run-loop turn, a few milliseconds later; 250 ms covers a busy main thread
/// with room to spare and is still shorter than a person takes to move from a
/// hardware key to the on-screen Return or Backspace whose own key it must not
/// swallow.
pub const TEXT_ECHO_WINDOW: Duration = Duration::from_millis(250);

/// A press the platform text system may echo back as a second key (see
/// [`HardwareKeys::take_text_echo`]): its named key and platform key code, the
/// focus epoch it left, when it went down and, once it did, when it came up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TextEcho {
    key: NamedKey,
    code: u32,
    focus_epoch: u64,
    /// Pressed with Meta (Command) held: iOS may send it no release, so a
    /// Command lift stands in for one.
    meta: bool,
    pressed_at: Instant,
    released_at: Option<Instant>,
}

impl TextEcho {
    /// Whether text-input activity at `now` may still be this press's echo:
    /// within [`TEXT_ECHO_WINDOW`] of the key-down, or up to the key-up when
    /// that is later (so for as long as the key is held).
    fn live_at(&self, now: Instant) -> bool {
        match self.released_at {
            None => true,
            Some(up) => now <= (self.pressed_at + TEXT_ECHO_WINDOW).max(up),
        }
    }

    /// The key came up at `now`. Returns whether the echo stays: it does only
    /// while the key-down's window is still open, so a release after it
    /// forgets an echo nothing consumed.
    fn release(&mut self, now: Instant) -> bool {
        if now >= self.pressed_at + TEXT_ECHO_WINDOW {
            return false;
        }
        self.released_at = Some(now);
        true
    }
}

/// A mobile shell's hardware-key state: the presses it delivered, paired with
/// their platform key code so a release names the key that went down, the
/// modifier chord last pushed to the tree, and the delivered presses UIKit may
/// still echo through its text input, timed by an injectable monotonic clock.
#[derive(Debug)]
pub struct HardwareKeys {
    held: PressedKeys<u32>,
    modifiers: Modifiers,
    text_echoes: Vec<TextEcho>,
    clock: fn() -> Instant,
}

impl Default for HardwareKeys {
    fn default() -> Self {
        Self::with_clock(Instant::now)
    }
}

impl HardwareKeys {
    /// No key held, no modifier pushed; text echoes are timed by [`Instant::now`].
    pub fn new() -> Self {
        Self::default()
    }

    /// As [`Self::new`], with `clock` timing text echoes against
    /// [`TEXT_ECHO_WINDOW`]: a test passes a manual clock so it never sleeps.
    pub fn with_clock(clock: fn() -> Instant) -> Self {
        Self {
            held: PressedKeys::default(),
            modifiers: Modifiers::NONE,
            text_echoes: Vec::new(),
            clock,
        }
    }

    /// Feed one platform key callback to `app`. `code` is the platform key code
    /// (Android `keyCode`, iOS HID usage), `key` the [`resolve_key`] result.
    /// A press the platform owns ([`route_press`]) or with no key is not
    /// delivered; a release is delivered only for a delivered press, carrying the
    /// key recorded at the press. A bare Escape with an editable focused reports
    /// [`KeyVerdict::Handled`] even when the field declines it, so the platform
    /// never also reads that press as Back. [`KeyAction::Modifiers`] reports
    /// [`KeyVerdict::NotDelivered`]; [`KeyAction::Cancel`] [`KeyVerdict::Delivered`].
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch(
        &mut self,
        app: &mut dyn AppTree,
        action: KeyAction,
        code: u32,
        key: Option<Key>,
        mods: Modifiers,
        repeat: bool,
        platform: MobilePlatform,
    ) -> KeyVerdict {
        if action == KeyAction::Cancel {
            app.cancel_held_keys();
            self.held.clear();
            self.text_echoes.clear();
            self.modifiers = Modifiers::NONE;
            app.set_modifiers(Modifiers::NONE);
            log::debug!("frust-keys {action:?} {:?}", KeyVerdict::Delivered);
            return KeyVerdict::Delivered;
        }
        self.sync_modifiers(app, mods, platform);
        match action {
            KeyAction::Down => self.press(app, code, key, mods, repeat, platform, true),
            KeyAction::Up => self.release(app, code, mods),
            _ => {
                log::debug!("frust-keys {action:?} {:?}", KeyVerdict::NotDelivered);
                KeyVerdict::NotDelivered
            }
        }
    }

    /// A [`KeyAction::Down`] the host delivers on the platform's behalf rather
    /// than from a key event its text input also sees: iOS sends the chord a
    /// `UIKeyCommand` action ran this way. Routing and delivery are those of
    /// [`Self::dispatch`], but no text echo is recorded, since the press never
    /// reaches the text input and nothing can echo it. Its release is an
    /// ordinary [`KeyAction::Up`].
    pub fn dispatch_command_press(
        &mut self,
        app: &mut dyn AppTree,
        code: u32,
        key: Option<Key>,
        mods: Modifiers,
        platform: MobilePlatform,
    ) -> KeyVerdict {
        self.sync_modifiers(app, mods, platform);
        self.press(app, code, key, mods, false, platform, false)
    }

    /// Push a changed chord to the tree. On iOS a Command lift first releases
    /// every key pressed under Command, since UIKit may send them no release,
    /// and stands in for the release of every text echo pressed under it.
    fn sync_modifiers(&mut self, app: &mut dyn AppTree, mods: Modifiers, platform: MobilePlatform) {
        if mods == self.modifiers {
            return;
        }
        let meta_lifted = self.modifiers.meta && !mods.meta;
        self.modifiers = mods;
        app.set_modifiers(mods);
        if platform == MobilePlatform::Ios && meta_lifted {
            self.release_echoes(|echo| echo.meta);
            for key in self.held.release_pressed_with_meta() {
                app.event(&InputEvent::KeyUp(KeyEvent {
                    key,
                    modifiers: mods,
                    repeat: false,
                }));
            }
        }
    }

    /// Whether a `key` the platform text system is about to report (iOS: a Return UIKit inserted,
    /// sent as `frust_ime_action`; a `deleteBackward` with nothing to delete, sent as
    /// `frust_soft_backspace`) only echoes a hardware press the tree already saw as a key event,
    /// in which case the caller drops it: one press is never delivered twice. Consumes the echo;
    /// `false` when there is none, its window closed or focus changed since. `press` records the
    /// echoes (iOS only, and never for [`Self::dispatch_command_press`]).
    ///
    /// So Shift+, Alt+, Ctrl+ or Command+Enter on a Terminal field that declines keys reaches it
    /// once as that chord; a Return UIKit then inserts for it is dropped, so no bare Enter
    /// follows and the field text is unchanged. An echo is bounded: only activity within
    /// [`TEXT_ECHO_WINDOW`] of the key-down, or before the key-up when that is later, consumes
    /// it. If UIKit inserts nothing (it may not for a Ctrl or Command chord), the echo is
    /// forgotten when that window closes, at the key's release (a Command lift for a key held
    /// under Command) once the window has passed, at the next press of that key, a cancel or a
    /// focus change, so a later on-screen Return or Backspace is never swallowed. Text UIKit
    /// types for a declined chord (Option+b) is IME state, not a key, and still applies.
    pub fn take_text_echo(&mut self, app: &dyn AppTree, key: NamedKey) -> bool {
        let now = (self.clock)();
        self.text_echoes.retain(|echo| echo.live_at(now));
        let Some(index) = self.text_echoes.iter().position(|echo| echo.key == key) else {
            return false;
        };
        self.text_echoes.remove(index).focus_epoch == app.focus_epoch()
    }

    /// Release, at the clock's now, every held text echo `released` selects
    /// (see [`TextEcho::release`]).
    fn release_echoes(&mut self, released: impl Fn(&TextEcho) -> bool) {
        let now = (self.clock)();
        self.text_echoes.retain_mut(|echo| {
            if echo.released_at.is_some() || !released(echo) {
                return true;
            }
            echo.release(now)
        });
    }

    /// Deliver a soft-keyboard Backspace that had nothing to delete: a press then
    /// a release of [`NamedKey::Backspace`] (no modifiers, not a repeat) down the
    /// focus path. The platform text buffer did not change, so the host reports
    /// the key itself; this skips only the [`route_press`] platform-owned check
    /// that keeps a hardware Backspace with the platform while an editable is
    /// focused. The press is never recorded as held, so no Backspace outlives the
    /// release. With nothing focused, or when it echoes a delivered hardware
    /// Backspace ([`Self::take_text_echo`]), it delivers nothing and reports
    /// [`KeyVerdict::NotDelivered`]; otherwise [`KeyVerdict::Handled`] when the
    /// tree took the press and [`KeyVerdict::Delivered`] when it did not.
    pub fn soft_backspace(&mut self, app: &mut dyn AppTree) -> KeyVerdict {
        if self.take_text_echo(&*app, NamedKey::Backspace) {
            log::debug!("frust-keys SoftBackspace echo dropped");
            return KeyVerdict::NotDelivered;
        }
        if !app.is_focus_active() {
            log::debug!("frust-keys SoftBackspace {:?}", KeyVerdict::NotDelivered);
            return KeyVerdict::NotDelivered;
        }
        let key = KeyEvent {
            key: Key::Named(NamedKey::Backspace),
            modifiers: Modifiers::NONE,
            repeat: false,
        };
        let outcome = app.event(&InputEvent::Key(key.clone()));
        app.event(&InputEvent::KeyUp(key));
        let verdict = if outcome.handled {
            KeyVerdict::Handled
        } else {
            KeyVerdict::Delivered
        };
        log::debug!("frust-keys SoftBackspace {verdict:?}");
        verdict
    }

    fn release(&mut self, app: &mut dyn AppTree, code: u32, mods: Modifiers) -> KeyVerdict {
        self.release_echoes(|echo| echo.code == code);
        let Some(key) = self.held.release(&code) else {
            log::debug!("frust-keys Up {:?}", KeyVerdict::NotDelivered);
            return KeyVerdict::NotDelivered;
        };
        app.event(&InputEvent::KeyUp(KeyEvent {
            key,
            modifiers: mods,
            repeat: false,
        }));
        log::debug!("frust-keys Up {:?} code={code}", KeyVerdict::Delivered);
        KeyVerdict::Delivered
    }

    /// Deliver a press. `record_echo` is `false` for a press the platform text
    /// input never sees ([`Self::dispatch_command_press`]).
    #[allow(clippy::too_many_arguments)]
    fn press(
        &mut self,
        app: &mut dyn AppTree,
        code: u32,
        key: Option<Key>,
        mods: Modifiers,
        repeat: bool,
        platform: MobilePlatform,
        record_echo: bool,
    ) -> KeyVerdict {
        let Some(key) = key else {
            log::debug!("frust-keys Down {:?} unmapped", KeyVerdict::NotDelivered);
            return KeyVerdict::NotDelivered;
        };
        let echo_key = match key {
            Key::Named(named @ (NamedKey::Enter | NamedKey::Backspace)) => Some(named),
            _ => None,
        };
        // A new press of the key supersedes any echo left from an earlier one; an echo whose
        // window closed is gone either way.
        let now = (self.clock)();
        self.text_echoes
            .retain(|echo| echo.live_at(now) && Some(echo.key) != echo_key);
        let focus = editable_focus(&*app);
        let route = route_press(&key, mods, focus, platform);
        if route == KeyRoute::Platform {
            log::debug!("frust-keys Down {:?} {route:?}", KeyVerdict::NotDelivered);
            return KeyVerdict::NotDelivered;
        }
        let bare_escape = key == Key::Named(NamedKey::Escape) && mods == Modifiers::NONE;
        self.held.press(code, key.clone(), mods);
        let outcome = app.event(&InputEvent::Key(KeyEvent {
            key,
            modifiers: mods,
            repeat,
        }));
        let verdict = if outcome.handled || (bare_escape && focus != EditableFocus::None) {
            KeyVerdict::Handled
        } else {
            KeyVerdict::Delivered
        };
        // An iOS press UIKit may echo: Enter or Backspace delivered to a focused editable and not
        // handled goes on to `super`, whose text input may report it again as that key. Only a
        // modified press gets here, since a focused field leaves a bare one to the platform. A
        // key command's press never reaches the text input, so it records none.
        if let Some(key) = echo_key.filter(|_| {
            record_echo
                && platform == MobilePlatform::Ios
                && focus != EditableFocus::None
                && verdict == KeyVerdict::Delivered
        }) {
            self.text_echoes.push(TextEcho {
                key,
                code,
                focus_epoch: app.focus_epoch(),
                meta: mods.meta,
                pressed_at: now,
                released_at: None,
            });
        }
        log::debug!("frust-keys Down {verdict:?} {route:?} code={code}");
        verdict
    }
}

#[cfg(test)]
mod tests {
    use std::any::Any;

    use frust_core::accesskit;
    use frust_core::anim::FrameTime;
    use frust_core::event::{EditingState, EventOutcome, ImeState, PlatformTextInput};
    use frust_core::view::ChangeFlags;
    use frust_core::{PaintOutcome, PaintScene, SemanticsUpdate};
    use kurbo::Size;

    use super::*;

    /// Records every event and modifier push; `editable` drives `ime_state`,
    /// `terminal` makes the focused editable a Terminal one, and `alt_is_meta`
    /// is the Terminal's Alt choice.
    #[derive(Default)]
    struct FakeAppTree {
        editable: bool,
        terminal: bool,
        alt_is_meta: bool,
        handled: bool,
        /// A key press moves focus off the editable, as a Tab traversal does.
        key_moves_focus: bool,
        epoch: u64,
        events: Vec<InputEvent>,
        modifiers: Vec<Modifiers>,
        cancels: usize,
    }

    impl FakeAppTree {
        fn editing() -> Self {
            Self {
                editable: true,
                ..Self::default()
            }
        }

        fn terminal() -> Self {
            Self {
                editable: true,
                terminal: true,
                ..Self::default()
            }
        }

        fn terminal_alt_meta(alt_is_meta: bool) -> Self {
            Self {
                alt_is_meta,
                ..Self::terminal()
            }
        }
    }

    impl AppTree for FakeAppTree {
        fn rebuild(&mut self) {
            unimplemented!()
        }
        fn take_change_flags(&mut self) -> ChangeFlags {
            unimplemented!()
        }
        fn has_pending_change_flags(&self) -> bool {
            unimplemented!()
        }
        fn repaint_pending(&self) -> bool {
            unimplemented!()
        }
        fn is_pointer_captured(&self) -> bool {
            unimplemented!()
        }
        fn is_focus_active(&self) -> bool {
            self.editable
        }
        fn focus_ime_generation(&self) -> u64 {
            unimplemented!()
        }
        fn focus_epoch(&self) -> u64 {
            self.epoch
        }
        fn layout(&mut self, _logical: Size, _text_ctx: &mut dyn Any) {
            unimplemented!()
        }
        fn paint(&mut self, _scene: &mut dyn PaintScene, _frame_time: FrameTime) -> PaintOutcome {
            unimplemented!()
        }
        fn event(&mut self, event: &InputEvent) -> EventOutcome {
            self.events.push(event.clone());
            if self.key_moves_focus && matches!(event, InputEvent::Key(_)) {
                self.editable = false;
                self.epoch += 2;
            }
            EventOutcome {
                handled: self.handled,
                needs_redraw: false,
            }
        }
        fn ime_apply(&mut self, _state: EditingState) -> EventOutcome {
            unimplemented!()
        }
        fn ime_state(&self) -> Option<ImeState> {
            self.editable.then(|| ImeState {
                active: true,
                content_type: if self.terminal {
                    ImeContentType::Terminal
                } else {
                    ImeContentType::Normal
                },
                alt_is_meta: self.alt_is_meta,
                ..ImeState::default()
            })
        }
        fn set_platform_text_input(&mut self, _value: PlatformTextInput) {}
        fn set_modifiers(&mut self, modifiers: Modifiers) -> bool {
            self.modifiers.push(modifiers);
            true
        }
        fn cancel_held_keys(&mut self) -> EventOutcome {
            self.cancels += 1;
            EventOutcome::default()
        }
        fn take_clipboard_write(&mut self) -> Option<String> {
            None
        }
        fn take_paste_request(&mut self) -> bool {
            false
        }
        fn set_theme(&mut self, _theme: Box<dyn Any>) {
            unimplemented!()
        }
        fn semantics(&mut self) -> SemanticsUpdate {
            unimplemented!()
        }
        fn semantics_generation(&self) -> u64 {
            unimplemented!()
        }
        fn semantics_if_changed(&mut self, _last_seen: u64) -> Option<SemanticsUpdate> {
            unimplemented!()
        }
        fn perform_accessibility_action(
            &mut self,
            _node_id: u64,
            _action: accesskit::Action,
            _data: Option<accesskit::ActionData>,
        ) -> EventOutcome {
            unimplemented!()
        }
    }

    fn ch(text: &str) -> Key {
        Key::Character(text.to_string())
    }

    fn named(key: NamedKey) -> Key {
        Key::Named(key)
    }

    fn mods(shift: bool, ctrl: bool, alt: bool, meta: bool) -> Modifiers {
        Modifiers {
            shift,
            ctrl,
            alt,
            meta,
        }
    }

    const CTRL: Modifiers = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    const META: Modifiers = Modifiers {
        meta: true,
        ..Modifiers::NONE
    };
    const ALT: Modifiers = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };

    fn down(
        keys: &mut HardwareKeys,
        app: &mut FakeAppTree,
        code: u32,
        key: Key,
        m: Modifiers,
        platform: MobilePlatform,
    ) -> KeyVerdict {
        keys.dispatch(app, KeyAction::Down, code, Some(key), m, false, platform)
    }

    fn up(
        keys: &mut HardwareKeys,
        app: &mut FakeAppTree,
        code: u32,
        m: Modifiers,
        platform: MobilePlatform,
    ) -> KeyVerdict {
        keys.dispatch(app, KeyAction::Up, code, None, m, false, platform)
    }

    fn key_up(key: Key, modifiers: Modifiers) -> InputEvent {
        InputEvent::KeyUp(KeyEvent {
            key,
            modifiers,
            repeat: false,
        })
    }

    #[test]
    fn android_keycodes_map_to_named_keys() {
        let table = [
            (66, NamedKey::Enter),
            (160, NamedKey::Enter),
            (67, NamedKey::Backspace),
            (112, NamedKey::Delete),
            (19, NamedKey::ArrowUp),
            (20, NamedKey::ArrowDown),
            (21, NamedKey::ArrowLeft),
            (22, NamedKey::ArrowRight),
            (122, NamedKey::Home),
            (123, NamedKey::End),
            (92, NamedKey::PageUp),
            (93, NamedKey::PageDown),
            (111, NamedKey::Escape),
            (61, NamedKey::Tab),
            (124, NamedKey::Insert),
            (131, NamedKey::F1),
            (136, NamedKey::F6),
            (142, NamedKey::F12),
            (277, NamedKey::Cut),
            (278, NamedKey::Copy),
            (279, NamedKey::Paste),
        ];
        for (code, key) in table {
            assert_eq!(
                named_from_android_keycode(code),
                Some(key),
                "keycode {code}"
            );
        }
        assert_eq!(named_from_android_keycode(130), None);
        assert_eq!(named_from_android_keycode(143), None);
    }

    #[test]
    fn system_and_modifier_keycodes_map_to_nothing() {
        // BACK, HOME, volume, power, media, DPAD_CENTER, shift/alt/ctrl/meta,
        // caps lock, a letter, SPACE.
        for code in [
            4, 3, 24, 25, 26, 85, 126, 127, 23, 59, 60, 57, 58, 113, 114, 117, 118, 115, 29, 62,
            -1, 0,
        ] {
            assert_eq!(named_from_android_keycode(code), None, "keycode {code}");
        }
    }

    #[test]
    fn hid_usages_map_to_named_keys() {
        let table = [
            (0x28, NamedKey::Enter),
            (0x58, NamedKey::Enter),
            (0x29, NamedKey::Escape),
            (0x2A, NamedKey::Backspace),
            (0x2B, NamedKey::Tab),
            (0x3A, NamedKey::F1),
            (0x45, NamedKey::F12),
            (0x68, NamedKey::F13),
            (0x73, NamedKey::F24),
            (0x49, NamedKey::Insert),
            (0x4A, NamedKey::Home),
            (0x4B, NamedKey::PageUp),
            (0x4C, NamedKey::Delete),
            (0x4D, NamedKey::End),
            (0x4E, NamedKey::PageDown),
            (0x4F, NamedKey::ArrowRight),
            (0x50, NamedKey::ArrowLeft),
            (0x51, NamedKey::ArrowDown),
            (0x52, NamedKey::ArrowUp),
            (0x7B, NamedKey::Cut),
            (0x7C, NamedKey::Copy),
            (0x7D, NamedKey::Paste),
        ];
        for (usage, key) in table {
            assert_eq!(named_from_hid_usage(usage), Some(key), "usage {usage:#x}");
        }
        // A letter, Space, left Shift/Control, an unassigned usage.
        for usage in [0x04, 0x2C, 0xE1, 0xE0, 0x74, 0x00] {
            assert_eq!(named_from_hid_usage(usage), None, "usage {usage:#x}");
        }
    }

    #[test]
    fn modifier_bits_decode_on_both_platforms() {
        assert_eq!(modifiers_from_android_meta(0), Modifiers::NONE);
        assert_eq!(modifiers_from_android_meta(0x1), Modifiers::SHIFT);
        assert_eq!(modifiers_from_android_meta(0x2), ALT);
        assert_eq!(modifiers_from_android_meta(0x1000), CTRL);
        assert_eq!(modifiers_from_android_meta(0x10000), META);
        // Side-specific bits (left shift 0x40, left ctrl 0x2000) alone set nothing.
        assert_eq!(modifiers_from_android_meta(0x40 | 0x2000), Modifiers::NONE);
        assert_eq!(
            modifiers_from_android_meta(0x11003),
            mods(true, true, true, true)
        );

        assert_eq!(modifiers_from_uikit_flags(0), Modifiers::NONE);
        assert_eq!(modifiers_from_uikit_flags(1 << 17), Modifiers::SHIFT);
        assert_eq!(modifiers_from_uikit_flags(1 << 18), CTRL);
        assert_eq!(modifiers_from_uikit_flags(1 << 19), ALT);
        assert_eq!(modifiers_from_uikit_flags(1 << 20), META);
        // Caps lock (1 << 16) and numeric pad (1 << 21) are not modifiers.
        assert_eq!(
            modifiers_from_uikit_flags((1 << 16) | (1 << 21)),
            Modifiers::NONE
        );
        assert_eq!(
            modifiers_from_uikit_flags(0xF << 17),
            mods(true, true, true, true)
        );
    }

    #[test]
    fn space_resolves_to_a_character() {
        assert_eq!(named_from_android_keycode(62), None);
        assert_eq!(named_from_hid_usage(0x2C), None);
        for focus in [EditableFocus::None, EditableFocus::Text] {
            assert_eq!(
                resolve_key(None, " ", " ", Modifiers::NONE, focus),
                Some(ch(" "))
            );
        }
        assert_eq!(
            resolve_key(None, " ", " ", Modifiers::SHIFT, EditableFocus::None),
            Some(ch(" "))
        );
    }

    #[test]
    fn chord_uses_the_base_character() {
        // Android Ctrl+C types U+0003; the base is the plain letter.
        assert_eq!(
            resolve_key(None, "\u{3}", "c", CTRL, EditableFocus::Text),
            Some(ch("c"))
        );
        assert_eq!(
            resolve_key(None, "ç", "c", META, EditableFocus::Text),
            Some(ch("c"))
        );
        // Option with no editable is a chord; with an editable it types text.
        assert_eq!(
            resolve_key(None, "å", "a", ALT, EditableFocus::None),
            Some(ch("a"))
        );
        assert_eq!(
            resolve_key(None, "å", "a", ALT, EditableFocus::Text),
            Some(ch("å"))
        );
        // Shift alone types the shifted text.
        assert_eq!(
            resolve_key(None, "A", "a", Modifiers::SHIFT, EditableFocus::Text),
            Some(ch("A"))
        );
        // A named key wins over any text.
        assert_eq!(
            resolve_key(Some(NamedKey::Tab), "\t", "\t", CTRL, EditableFocus::Text),
            Some(named(NamedKey::Tab))
        );
    }

    #[test]
    fn uikit_special_strings_are_rejected() {
        for text in [
            "UIKeyInputUpArrow",
            "UIKeyInputEscape",
            "UIKeyInputF1",
            "",
            "\u{8}",
            "\u{7f}",
            "\r",
            "\u{1b}",
            "a\u{0}",
        ] {
            assert_eq!(
                resolve_key(None, text, text, Modifiers::NONE, EditableFocus::None),
                None,
                "{text:?}"
            );
        }
        assert_eq!(
            resolve_key(
                None,
                "abcdefghijklmnopq",
                "",
                Modifiers::NONE,
                EditableFocus::None
            ),
            None
        );
        assert_eq!(
            resolve_key(
                None,
                "abcdefghijklmnop",
                "",
                Modifiers::NONE,
                EditableFocus::None
            ),
            Some(ch("abcdefghijklmnop"))
        );
        assert_eq!(
            resolve_key(
                Some(NamedKey::ArrowUp),
                "UIKeyInputUpArrow",
                "UIKeyInputUpArrow",
                Modifiers::NONE,
                EditableFocus::None
            ),
            Some(named(NamedKey::ArrowUp))
        );
    }

    fn every_key() -> Vec<Key> {
        let mut keys = vec![
            ch("a"),
            ch("c"),
            ch("x"),
            ch("v"),
            ch("A"),
            ch("b"),
            ch(" "),
            ch("1"),
        ];
        keys.extend(
            [
                NamedKey::Enter,
                NamedKey::Backspace,
                NamedKey::Delete,
                NamedKey::ArrowLeft,
                NamedKey::ArrowRight,
                NamedKey::ArrowUp,
                NamedKey::ArrowDown,
                NamedKey::Home,
                NamedKey::End,
                NamedKey::PageUp,
                NamedKey::PageDown,
                NamedKey::Escape,
                NamedKey::Tab,
                NamedKey::Insert,
                NamedKey::F1,
                NamedKey::F24,
                NamedKey::Copy,
            ]
            .map(named),
        );
        keys
    }

    fn every_chord() -> Vec<Modifiers> {
        (0..16u8)
            .map(|b| mods(b & 1 != 0, b & 2 != 0, b & 4 != 0, b & 8 != 0))
            .collect()
    }

    #[test]
    fn route_table_no_editable_delivers_everything() {
        for platform in [MobilePlatform::Android, MobilePlatform::Ios] {
            for key in every_key() {
                for m in every_chord() {
                    assert_eq!(
                        route_press(&key, m, EditableFocus::None, platform),
                        KeyRoute::Deliver,
                        "{key:?} {m:?} {platform:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn route_table_editable_android() {
        let android = |key: Key, m: Modifiers| {
            route_press(&key, m, EditableFocus::Text, MobilePlatform::Android)
        };
        for m in [
            Modifiers::NONE,
            Modifiers::SHIFT,
            ALT,
            mods(true, false, true, false),
        ] {
            assert_eq!(android(ch("a"), m), KeyRoute::Platform, "{m:?}");
            assert_eq!(android(ch(" "), m), KeyRoute::Platform, "{m:?}");
        }
        for letter in ["c", "x", "v", "a"] {
            assert_eq!(
                android(ch(letter), CTRL),
                KeyRoute::Platform,
                "Ctrl+{letter}"
            );
            assert_eq!(
                android(ch(letter), META),
                KeyRoute::Deliver,
                "Meta+{letter}"
            );
        }
        assert_eq!(android(ch("b"), CTRL), KeyRoute::Deliver);
        assert_eq!(android(ch("z"), CTRL), KeyRoute::Deliver);
        for m in every_chord() {
            for key in [NamedKey::Enter, NamedKey::Backspace, NamedKey::Delete] {
                assert_eq!(android(named(key), m), KeyRoute::Platform, "{key:?} {m:?}");
            }
            for key in [
                NamedKey::ArrowLeft,
                NamedKey::ArrowRight,
                NamedKey::ArrowUp,
                NamedKey::ArrowDown,
                NamedKey::Home,
                NamedKey::End,
                NamedKey::PageUp,
                NamedKey::PageDown,
                NamedKey::Escape,
                NamedKey::Tab,
                NamedKey::Insert,
                NamedKey::F5,
            ] {
                assert_eq!(android(named(key), m), KeyRoute::Deliver, "{key:?} {m:?}");
            }
        }
    }

    #[test]
    fn route_table_editable_ios() {
        let ios =
            |key: Key, m: Modifiers| route_press(&key, m, EditableFocus::Text, MobilePlatform::Ios);
        for m in [Modifiers::NONE, Modifiers::SHIFT, ALT] {
            assert_eq!(ios(ch("a"), m), KeyRoute::Platform, "{m:?}");
        }
        for letter in ["c", "x", "v", "a"] {
            assert_eq!(ios(ch(letter), META), KeyRoute::Platform, "Cmd+{letter}");
            assert_eq!(ios(ch(letter), CTRL), KeyRoute::Deliver, "Ctrl+{letter}");
            assert_eq!(
                ios(ch(letter), mods(true, false, false, true)),
                KeyRoute::Deliver,
                "Cmd+Shift+{letter}"
            );
            assert_eq!(
                ios(ch(letter), mods(false, false, true, true)),
                KeyRoute::Deliver,
                "Cmd+Opt+{letter}"
            );
            assert_eq!(
                ios(ch(letter), mods(false, true, false, true)),
                KeyRoute::Deliver,
                "Cmd+Ctrl+{letter}"
            );
        }
        assert_eq!(ios(ch("b"), META), KeyRoute::Deliver);
        for m in every_chord() {
            for key in [
                NamedKey::Enter,
                NamedKey::Backspace,
                NamedKey::Delete,
                NamedKey::ArrowLeft,
                NamedKey::ArrowRight,
                NamedKey::ArrowUp,
                NamedKey::ArrowDown,
                NamedKey::Home,
                NamedKey::End,
                NamedKey::PageUp,
                NamedKey::PageDown,
            ] {
                assert_eq!(ios(named(key), m), KeyRoute::Platform, "{key:?} {m:?}");
            }
            for key in [
                NamedKey::Escape,
                NamedKey::Tab,
                NamedKey::Insert,
                NamedKey::F1,
            ] {
                assert_eq!(ios(named(key), m), KeyRoute::Deliver, "{key:?} {m:?}");
            }
        }
    }

    #[test]
    fn plain_character_never_reaches_a_focused_editable() {
        for platform in [MobilePlatform::Android, MobilePlatform::Ios] {
            let mut app = FakeAppTree::editing();
            let mut keys = HardwareKeys::new();
            for (text, m) in [
                ("a", Modifiers::NONE),
                ("A", Modifiers::SHIFT),
                (" ", Modifiers::NONE),
                ("å", ALT),
            ] {
                assert_eq!(
                    down(&mut keys, &mut app, 29, ch(text), m, platform),
                    KeyVerdict::NotDelivered
                );
                assert_eq!(
                    up(&mut keys, &mut app, 29, m, platform),
                    KeyVerdict::NotDelivered
                );
            }
            assert!(app.events.is_empty(), "{platform:?}: {:?}", app.events);
            // The same press with nothing focused is delivered.
            app.editable = false;
            assert_eq!(
                down(&mut keys, &mut app, 29, ch("a"), Modifiers::NONE, platform),
                KeyVerdict::Delivered
            );
            assert_eq!(app.events.len(), 1);
        }
    }

    #[test]
    fn key_up_carries_the_pressed_key_after_shift_changes() {
        let mut app = FakeAppTree::default();
        let mut keys = HardwareKeys::new();
        let platform = MobilePlatform::Android;
        assert_eq!(
            down(&mut keys, &mut app, 29, ch("a"), Modifiers::NONE, platform),
            KeyVerdict::Delivered
        );
        assert_eq!(
            keys.dispatch(
                &mut app,
                KeyAction::Up,
                29,
                Some(ch("A")),
                Modifiers::SHIFT,
                false,
                platform
            ),
            KeyVerdict::Delivered
        );
        assert_eq!(
            app.events,
            vec![
                InputEvent::Key(KeyEvent {
                    key: ch("a"),
                    modifiers: Modifiers::NONE,
                    repeat: false,
                }),
                key_up(ch("a"), Modifiers::SHIFT),
            ]
        );
        assert_eq!(app.modifiers, vec![Modifiers::SHIFT]);
        // The release consumed the pairing.
        assert_eq!(
            up(&mut keys, &mut app, 29, Modifiers::SHIFT, platform),
            KeyVerdict::NotDelivered
        );
    }

    #[test]
    fn up_without_a_delivered_down_sends_nothing() {
        let mut app = FakeAppTree::default();
        let mut keys = HardwareKeys::new();
        assert_eq!(
            up(
                &mut keys,
                &mut app,
                29,
                Modifiers::NONE,
                MobilePlatform::Android
            ),
            KeyVerdict::NotDelivered
        );
        // An unmapped press records nothing either.
        assert_eq!(
            keys.dispatch(
                &mut app,
                KeyAction::Down,
                4,
                None,
                Modifiers::NONE,
                false,
                MobilePlatform::Android
            ),
            KeyVerdict::NotDelivered
        );
        assert_eq!(
            up(
                &mut keys,
                &mut app,
                4,
                Modifiers::NONE,
                MobilePlatform::Android
            ),
            KeyVerdict::NotDelivered
        );
        assert!(app.events.is_empty());
    }

    #[test]
    fn cancel_calls_the_focus_loss_hook_and_clears_modifiers() {
        let mut app = FakeAppTree::default();
        let mut keys = HardwareKeys::new();
        let platform = MobilePlatform::Ios;
        assert_eq!(
            down(&mut keys, &mut app, 0x05, ch("b"), CTRL, platform),
            KeyVerdict::Delivered
        );
        assert_eq!(
            keys.dispatch(&mut app, KeyAction::Cancel, 0, None, CTRL, false, platform),
            KeyVerdict::Delivered
        );
        assert_eq!(app.cancels, 1);
        assert_eq!(app.modifiers, vec![CTRL, Modifiers::NONE]);
        let events = app.events.len();
        assert_eq!(
            up(&mut keys, &mut app, 0x05, Modifiers::NONE, platform),
            KeyVerdict::NotDelivered
        );
        assert_eq!(
            app.events.len(),
            events,
            "the cancelled press has no release left"
        );
        // The next Ctrl press pushes the chord again.
        down(&mut keys, &mut app, 0x06, ch("c"), CTRL, platform);
        assert_eq!(app.modifiers.last(), Some(&CTRL));
    }

    #[test]
    fn bare_escape_with_an_editable_is_reported_handled() {
        let escape = named(NamedKey::Escape);
        for platform in [MobilePlatform::Android, MobilePlatform::Ios] {
            let mut app = FakeAppTree::editing();
            let mut keys = HardwareKeys::new();
            assert_eq!(
                down(
                    &mut keys,
                    &mut app,
                    111,
                    escape.clone(),
                    Modifiers::NONE,
                    platform
                ),
                KeyVerdict::Handled
            );
            assert_eq!(app.events.len(), 1, "the field still sees the Escape");
            assert_eq!(
                down(
                    &mut keys,
                    &mut app,
                    112,
                    escape.clone(),
                    Modifiers::SHIFT,
                    platform
                ),
                KeyVerdict::Delivered
            );
            app.editable = false;
            assert_eq!(
                down(
                    &mut keys,
                    &mut app,
                    113,
                    escape.clone(),
                    Modifiers::NONE,
                    platform
                ),
                KeyVerdict::Delivered
            );
            app.handled = true;
            assert_eq!(
                down(
                    &mut keys,
                    &mut app,
                    114,
                    escape.clone(),
                    Modifiers::NONE,
                    platform
                ),
                KeyVerdict::Handled
            );
        }
    }

    #[test]
    fn soft_backspace_delivers_press_and_release_beside_a_platform_owned_hardware_backspace() {
        let backspace = named(NamedKey::Backspace);
        for platform in [MobilePlatform::Android, MobilePlatform::Ios] {
            let mut app = FakeAppTree::editing();
            let mut keys = HardwareKeys::new();
            assert_eq!(
                down(
                    &mut keys,
                    &mut app,
                    67,
                    backspace.clone(),
                    Modifiers::NONE,
                    platform
                ),
                KeyVerdict::NotDelivered,
                "a hardware Backspace stays with the platform"
            );
            assert!(app.events.is_empty());
            assert_eq!(keys.soft_backspace(&mut app), KeyVerdict::Delivered);
            assert_eq!(
                app.events,
                vec![
                    InputEvent::Key(KeyEvent {
                        key: backspace.clone(),
                        modifiers: Modifiers::NONE,
                        repeat: false,
                    }),
                    key_up(backspace.clone(), Modifiers::NONE),
                ]
            );
            assert!(keys.held.is_empty(), "no Backspace is left held");
            app.handled = true;
            assert_eq!(keys.soft_backspace(&mut app), KeyVerdict::Handled);
            assert_eq!(app.events.len(), 4);
        }
    }

    #[test]
    fn soft_backspace_with_nothing_focused_is_not_delivered() {
        let mut app = FakeAppTree::default();
        let mut keys = HardwareKeys::new();
        assert_eq!(keys.soft_backspace(&mut app), KeyVerdict::NotDelivered);
        assert!(app.events.is_empty());
    }

    const ENTER_USAGE: u32 = 0x28;
    const BACKSPACE_USAGE: u32 = 0x2A;

    thread_local! {
        /// The manual clock's origin and offset: each test runs on its own thread.
        static CLOCK_ORIGIN: Instant = Instant::now();
        static CLOCK_OFFSET: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) };
    }

    /// The manual clock [`echo_keys`] times text echoes by; moves only by [`advance`].
    fn manual_now() -> Instant {
        CLOCK_ORIGIN.with(|origin| *origin) + CLOCK_OFFSET.with(std::cell::Cell::get)
    }

    /// Move the manual clock forward by `ms` milliseconds.
    fn advance(ms: u64) {
        CLOCK_OFFSET.with(|offset| offset.set(offset.get() + Duration::from_millis(ms)));
    }

    /// A router whose text echoes are timed by the manual clock, so a test never sleeps.
    fn echo_keys() -> HardwareKeys {
        HardwareKeys::with_clock(manual_now)
    }

    #[test]
    fn a_declined_modified_enter_on_ios_leaves_one_return_echo() {
        let ios = MobilePlatform::Ios;
        let enter = named(NamedKey::Enter);
        for chord in [Modifiers::SHIFT, ALT, CTRL, META] {
            let mut app = FakeAppTree::terminal();
            let mut keys = echo_keys();
            assert_eq!(
                down(&mut keys, &mut app, ENTER_USAGE, enter.clone(), chord, ios),
                KeyVerdict::Delivered,
                "{chord:?}: the chord reaches the declining Terminal"
            );
            up(&mut keys, &mut app, ENTER_USAGE, Modifiers::NONE, ios);
            assert!(
                keys.take_text_echo(&app, NamedKey::Enter),
                "{chord:?}: the Return UIKit inserts for it is that same press"
            );
            assert!(
                !keys.take_text_echo(&app, NamedKey::Enter),
                "{chord:?}: one echo per press"
            );
            assert_eq!(
                app.events,
                vec![
                    InputEvent::Key(KeyEvent {
                        key: enter.clone(),
                        modifiers: chord,
                        repeat: false,
                    }),
                    key_up(enter.clone(), Modifiers::NONE),
                ],
                "{chord:?}: the tree saw the chord once"
            );
        }
    }

    #[test]
    fn no_return_echo_without_a_declined_delivered_press() {
        let enter = named(NamedKey::Enter);
        // Bare Enter is platform-owned: the text input's Return is its only delivery.
        let mut app = FakeAppTree::terminal();
        let mut keys = echo_keys();
        let ios = MobilePlatform::Ios;
        assert_eq!(
            down(
                &mut keys,
                &mut app,
                ENTER_USAGE,
                enter.clone(),
                Modifiers::NONE,
                ios
            ),
            KeyVerdict::NotDelivered
        );
        assert!(!keys.take_text_echo(&app, NamedKey::Enter));
        // A handled chord never reaches UIKit, so nothing can echo.
        app.handled = true;
        down(
            &mut keys,
            &mut app,
            ENTER_USAGE,
            enter.clone(),
            Modifiers::SHIFT,
            ios,
        );
        assert!(!keys.take_text_echo(&app, NamedKey::Enter));
        // With no field focused there is no text input to echo through.
        let mut app = FakeAppTree::default();
        down(
            &mut keys,
            &mut app,
            ENTER_USAGE,
            enter.clone(),
            Modifiers::SHIFT,
            ios,
        );
        assert!(!keys.take_text_echo(&app, NamedKey::Enter));
        // Android records none.
        let mut app = FakeAppTree::terminal();
        let android = MobilePlatform::Android;
        assert_eq!(
            down(&mut keys, &mut app, 66, enter, Modifiers::SHIFT, android),
            KeyVerdict::Delivered
        );
        assert!(!keys.take_text_echo(&app, NamedKey::Enter));
    }

    #[test]
    fn a_return_echo_is_forgotten_by_a_new_press_a_cancel_or_a_focus_change() {
        let ios = MobilePlatform::Ios;
        let enter = named(NamedKey::Enter);
        let mut app = FakeAppTree::terminal();
        let mut keys = echo_keys();
        let shift_enter = |keys: &mut HardwareKeys, app: &mut FakeAppTree| {
            down(keys, app, ENTER_USAGE, enter.clone(), Modifiers::SHIFT, ios);
            up(keys, app, ENTER_USAGE, Modifiers::NONE, ios);
        };
        // A Ctrl+Enter UIKit never echoed; the next bare Enter's own Return must still deliver.
        down(&mut keys, &mut app, ENTER_USAGE, enter.clone(), CTRL, ios);
        up(&mut keys, &mut app, ENTER_USAGE, Modifiers::NONE, ios);
        down(
            &mut keys,
            &mut app,
            ENTER_USAGE,
            enter.clone(),
            Modifiers::NONE,
            ios,
        );
        assert!(!keys.take_text_echo(&app, NamedKey::Enter), "a new press");
        // Another key's press in between keeps it, as UIKit may insert after that press.
        shift_enter(&mut keys, &mut app);
        down(&mut keys, &mut app, 0x04, ch("a"), CTRL, ios);
        assert!(keys.take_text_echo(&app, NamedKey::Enter), "another key");
        shift_enter(&mut keys, &mut app);
        keys.dispatch(
            &mut app,
            KeyAction::Cancel,
            0,
            None,
            Modifiers::NONE,
            false,
            ios,
        );
        assert!(!keys.take_text_echo(&app, NamedKey::Enter), "a cancel");
        shift_enter(&mut keys, &mut app);
        app.epoch += 1;
        assert!(
            !keys.take_text_echo(&app, NamedKey::Enter),
            "a focus change"
        );
        assert!(
            !keys.take_text_echo(&app, NamedKey::Enter),
            "and it is gone"
        );
    }

    #[test]
    fn a_declined_modified_backspace_drops_its_soft_backspace_echo_on_ios() {
        let ios = MobilePlatform::Ios;
        let backspace = named(NamedKey::Backspace);
        let mut app = FakeAppTree::terminal();
        let mut keys = echo_keys();
        assert_eq!(
            down(
                &mut keys,
                &mut app,
                BACKSPACE_USAGE,
                backspace.clone(),
                ALT,
                ios
            ),
            KeyVerdict::Delivered
        );
        up(&mut keys, &mut app, BACKSPACE_USAGE, Modifiers::NONE, ios);
        assert_eq!(app.events.len(), 2);
        assert_eq!(
            keys.soft_backspace(&mut app),
            KeyVerdict::NotDelivered,
            "UIKit's deleteBackward for the forwarded press is not a second Backspace"
        );
        assert_eq!(app.events.len(), 2);
        assert_eq!(
            keys.soft_backspace(&mut app),
            KeyVerdict::Delivered,
            "the next one is a real soft Backspace"
        );
        assert_eq!(app.events.len(), 4);
        // An echoed Enter and Backspace are independent.
        let enter = named(NamedKey::Enter);
        down(
            &mut keys,
            &mut app,
            ENTER_USAGE,
            enter,
            Modifiers::SHIFT,
            ios,
        );
        down(&mut keys, &mut app, BACKSPACE_USAGE, backspace, CTRL, ios);
        assert!(keys.take_text_echo(&app, NamedKey::Enter));
        assert!(keys.take_text_echo(&app, NamedKey::Backspace));
    }

    #[test]
    fn an_echo_is_consumed_only_inside_its_window() {
        let ios = MobilePlatform::Ios;
        let enter = named(NamedKey::Enter);
        let mut app = FakeAppTree::terminal();
        let mut keys = echo_keys();
        // Released inside the window: text input within 250 ms of the key-down is the echo.
        down(&mut keys, &mut app, ENTER_USAGE, enter.clone(), CTRL, ios);
        advance(50);
        up(&mut keys, &mut app, ENTER_USAGE, Modifiers::NONE, ios);
        advance(150);
        assert!(
            keys.take_text_echo(&app, NamedKey::Enter),
            "200 ms after the press"
        );
        // UIKit inserted nothing for this one: a Return after the window is a real Return.
        down(&mut keys, &mut app, ENTER_USAGE, enter.clone(), CTRL, ios);
        advance(50);
        up(&mut keys, &mut app, ENTER_USAGE, Modifiers::NONE, ios);
        advance(210);
        assert!(
            !keys.take_text_echo(&app, NamedKey::Enter),
            "260 ms after the press, the window closed"
        );
        // Exactly at the window's end it still counts.
        down(&mut keys, &mut app, ENTER_USAGE, enter, CTRL, ios);
        up(&mut keys, &mut app, ENTER_USAGE, Modifiers::NONE, ios);
        advance(250);
        assert!(keys.take_text_echo(&app, NamedKey::Enter));
    }

    #[test]
    fn a_held_key_extends_its_echo_window_to_the_key_up() {
        let ios = MobilePlatform::Ios;
        let backspace = named(NamedKey::Backspace);
        let mut app = FakeAppTree::terminal();
        let mut keys = echo_keys();
        down(
            &mut keys,
            &mut app,
            BACKSPACE_USAGE,
            backspace.clone(),
            ALT,
            ios,
        );
        advance(400);
        assert_eq!(
            keys.soft_backspace(&mut app),
            KeyVerdict::NotDelivered,
            "still held 400 ms in: UIKit's deleteBackward for it is the echo"
        );
        up(&mut keys, &mut app, BACKSPACE_USAGE, Modifiers::NONE, ios);
        assert_eq!(app.events.len(), 2, "the chord's press and release only");
        // Released after the window with nothing consumed: the release forgets it at once.
        down(&mut keys, &mut app, BACKSPACE_USAGE, backspace, ALT, ios);
        advance(300);
        up(&mut keys, &mut app, BACKSPACE_USAGE, Modifiers::NONE, ios);
        assert_eq!(
            keys.soft_backspace(&mut app),
            KeyVerdict::Delivered,
            "a soft Backspace right after the late release is the user's own"
        );
    }

    #[test]
    fn a_release_inside_the_window_keeps_the_echo_until_the_window_closes() {
        let ios = MobilePlatform::Ios;
        let enter = named(NamedKey::Enter);
        let mut app = FakeAppTree::terminal();
        let mut keys = echo_keys();
        down(
            &mut keys,
            &mut app,
            ENTER_USAGE,
            enter,
            Modifiers::SHIFT,
            ios,
        );
        advance(20);
        up(&mut keys, &mut app, ENTER_USAGE, Modifiers::NONE, ios);
        advance(100);
        assert!(keys.take_text_echo(&app, NamedKey::Enter));
        // Another key's release leaves an echo alone.
        let backspace = named(NamedKey::Backspace);
        down(&mut keys, &mut app, BACKSPACE_USAGE, backspace, CTRL, ios);
        advance(300);
        up(&mut keys, &mut app, ENTER_USAGE, Modifiers::NONE, ios);
        assert!(
            keys.take_text_echo(&app, NamedKey::Backspace),
            "Backspace is still held"
        );
    }

    #[test]
    fn a_command_lift_stands_in_for_the_release_of_an_echo_held_under_command() {
        let ios = MobilePlatform::Ios;
        let enter = named(NamedKey::Enter);
        let lift = |keys: &mut HardwareKeys, app: &mut FakeAppTree| {
            keys.dispatch(
                app,
                KeyAction::Modifiers,
                0,
                None,
                Modifiers::NONE,
                false,
                ios,
            );
        };
        let mut app = FakeAppTree::terminal();
        let mut keys = echo_keys();
        // UIKit sends no key-up for Command+Enter; Command lifts after the window.
        down(&mut keys, &mut app, ENTER_USAGE, enter.clone(), META, ios);
        advance(300);
        lift(&mut keys, &mut app);
        assert!(
            !keys.take_text_echo(&app, NamedKey::Enter),
            "the lift after the window forgets it"
        );
        // Command lifts inside the window: the echo lives until the window closes.
        down(&mut keys, &mut app, ENTER_USAGE, enter, META, ios);
        advance(30);
        lift(&mut keys, &mut app);
        advance(100);
        assert!(keys.take_text_echo(&app, NamedKey::Enter));
    }

    #[test]
    fn a_key_command_press_records_no_echo() {
        let ios = MobilePlatform::Ios;
        let enter = named(NamedKey::Enter);
        let backspace = named(NamedKey::Backspace);
        let mut app = FakeAppTree::terminal();
        let mut keys = echo_keys();
        assert_eq!(
            keys.dispatch_command_press(&mut app, ENTER_USAGE, Some(enter.clone()), META, ios),
            KeyVerdict::Delivered,
            "the key command's chord reaches the declining Terminal"
        );
        up(&mut keys, &mut app, ENTER_USAGE, META, ios);
        assert!(
            !keys.take_text_echo(&app, NamedKey::Enter),
            "a later on-screen Return is delivered"
        );
        keys.dispatch_command_press(
            &mut app,
            BACKSPACE_USAGE,
            Some(backspace.clone()),
            CTRL,
            ios,
        );
        up(&mut keys, &mut app, BACKSPACE_USAGE, CTRL, ios);
        assert_eq!(keys.soft_backspace(&mut app), KeyVerdict::Delivered);
        assert_eq!(
            app.events,
            vec![
                InputEvent::Key(KeyEvent {
                    key: enter.clone(),
                    modifiers: META,
                    repeat: false,
                }),
                key_up(enter, META),
                InputEvent::Key(KeyEvent {
                    key: backspace.clone(),
                    modifiers: CTRL,
                    repeat: false,
                }),
                key_up(backspace.clone(), CTRL),
                InputEvent::Key(KeyEvent {
                    key: backspace.clone(),
                    modifiers: Modifiers::NONE,
                    repeat: false,
                }),
                key_up(backspace, Modifiers::NONE),
            ]
        );
        // It still supersedes an echo an earlier press of that key left.
        down(
            &mut keys,
            &mut app,
            ENTER_USAGE,
            named(NamedKey::Enter),
            Modifiers::SHIFT,
            ios,
        );
        keys.dispatch_command_press(
            &mut app,
            ENTER_USAGE,
            Some(named(NamedKey::Enter)),
            META,
            ios,
        );
        assert!(!keys.take_text_echo(&app, NamedKey::Enter));
    }

    /// The root answers a Tab the focused widget declined with focus traversal, inside the
    /// press's own pass; the router still delivers the release, which the root routes along
    /// the focus path as it stands after the move.
    #[test]
    fn a_tab_answered_by_traversal_is_handled_and_still_released() {
        let ios = MobilePlatform::Ios;
        let tab = named(NamedKey::Tab);
        let mut app = FakeAppTree {
            handled: true,
            key_moves_focus: true,
            ..FakeAppTree::terminal()
        };
        let mut keys = HardwareKeys::new();
        assert_eq!(
            down(&mut keys, &mut app, 0x2B, tab.clone(), Modifiers::NONE, ios),
            KeyVerdict::Handled
        );
        assert!(!app.editable, "the press moved focus off the field");
        assert_eq!(
            up(&mut keys, &mut app, 0x2B, Modifiers::NONE, ios),
            KeyVerdict::Delivered
        );
        assert_eq!(app.events.last(), Some(&key_up(tab, Modifiers::NONE)));
    }

    #[test]
    fn meta_release_releases_keys_pressed_under_meta_on_ios() {
        let mut app = FakeAppTree::default();
        let mut keys = HardwareKeys::new();
        let ios = MobilePlatform::Ios;
        down(&mut keys, &mut app, 0x1B, ch("x"), Modifiers::NONE, ios);
        down(&mut keys, &mut app, 0x05, ch("b"), META, ios);
        app.events.clear();
        assert_eq!(
            keys.dispatch(
                &mut app,
                KeyAction::Modifiers,
                0xE3,
                None,
                Modifiers::NONE,
                false,
                ios
            ),
            KeyVerdict::NotDelivered
        );
        assert_eq!(app.events, vec![key_up(ch("b"), Modifiers::NONE)]);
        assert_eq!(
            up(&mut keys, &mut app, 0x05, Modifiers::NONE, ios),
            KeyVerdict::NotDelivered
        );
        assert_eq!(
            up(&mut keys, &mut app, 0x1B, Modifiers::NONE, ios),
            KeyVerdict::Delivered
        );

        // Android sends its own releases, so a Meta lift releases nothing.
        let mut app = FakeAppTree::default();
        let mut keys = HardwareKeys::new();
        let android = MobilePlatform::Android;
        down(&mut keys, &mut app, 30, ch("b"), META, android);
        app.events.clear();
        keys.dispatch(
            &mut app,
            KeyAction::Modifiers,
            117,
            None,
            Modifiers::NONE,
            false,
            android,
        );
        assert!(app.events.is_empty());
        assert_eq!(
            up(&mut keys, &mut app, 30, Modifiers::NONE, android),
            KeyVerdict::Delivered
        );
    }

    /// The Terminal routing rule, restated from its specification: the
    /// platform keeps typed text (an Alt character only when the field did not
    /// choose Alt as Meta), a bare Enter and Backspace, and on iOS the bare
    /// Command clipboard and select-all chords; everything else is delivered.
    fn terminal_rule(
        key: &Key,
        m: Modifiers,
        platform: MobilePlatform,
        alt_is_meta: bool,
    ) -> KeyRoute {
        let chord = m.ctrl || m.meta || (m.alt && alt_is_meta);
        let platform_owned = match key {
            Key::Named(NamedKey::Enter | NamedKey::Backspace) => m == Modifiers::NONE,
            Key::Named(_) => false,
            Key::Character(_) if !chord => true,
            Key::Character(text) => {
                platform == MobilePlatform::Ios
                    && m == META
                    && matches!(text.to_lowercase().as_str(), "c" | "x" | "v" | "a")
            }
        };
        if platform_owned {
            KeyRoute::Platform
        } else {
            KeyRoute::Deliver
        }
    }

    #[test]
    fn route_table_terminal_sweeps_every_key_and_chord() {
        for platform in [MobilePlatform::Android, MobilePlatform::Ios] {
            for alt_is_meta in [false, true] {
                for key in every_key() {
                    for m in every_chord() {
                        assert_eq!(
                            route_press(&key, m, EditableFocus::Terminal { alt_is_meta }, platform),
                            terminal_rule(&key, m, platform, alt_is_meta),
                            "Terminal alt_is_meta={alt_is_meta} {key:?} {m:?} {platform:?}"
                        );
                    }
                }
            }
            for key in every_key() {
                for m in every_chord() {
                    // The Alt choice means nothing with no editable focused.
                    assert_eq!(
                        route_press(&key, m, EditableFocus::None, platform),
                        KeyRoute::Deliver,
                        "no editable {key:?} {m:?} {platform:?}"
                    );
                }
            }
        }
    }

    /// (platforms, key, chord, text editable, Terminal with `alt_is_meta`
    /// true, Terminal with `alt_is_meta` false).
    type Row<'a> = (
        &'a [MobilePlatform],
        Key,
        Modifiers,
        KeyRoute,
        KeyRoute,
        KeyRoute,
    );

    #[test]
    fn route_table_terminal_versus_text_editable() {
        use KeyRoute::{Deliver as D, Platform as P};
        use MobilePlatform::{Android, Ios};
        let shift_alt = mods(true, false, true, false);
        let cmd_shift = mods(true, false, false, true);
        let both = [Android, Ios];
        let rows: Vec<Row<'_>> = vec![
            // Typed text stays with the platform; Ctrl, Alt or Meta make a chord.
            (&both, ch("a"), Modifiers::NONE, P, P, P),
            (&both, ch("A"), Modifiers::SHIFT, P, P, P),
            (&both, ch(" "), Modifiers::NONE, P, P, P),
            (&both, ch("b"), ALT, P, D, P),
            (&both, ch("b"), shift_alt, P, D, P),
            (&both, ch("b"), CTRL, D, D, D),
            (&both, ch("1"), ALT, P, D, P),
            // Bare Enter and Backspace stay; with any modifier they are delivered.
            (&both, named(NamedKey::Enter), Modifiers::NONE, P, P, P),
            (&both, named(NamedKey::Backspace), Modifiers::NONE, P, P, P),
            (&both, named(NamedKey::Enter), Modifiers::SHIFT, P, D, D),
            (&both, named(NamedKey::Enter), CTRL, P, D, D),
            (&both, named(NamedKey::Enter), ALT, P, D, D),
            (&both, named(NamedKey::Enter), META, P, D, D),
            (&both, named(NamedKey::Backspace), Modifiers::SHIFT, P, D, D),
            (&both, named(NamedKey::Backspace), CTRL, P, D, D),
            (&both, named(NamedKey::Backspace), ALT, P, D, D),
            (&both, named(NamedKey::Backspace), META, P, D, D),
            // Every other named key is delivered under any modifiers.
            (&both, named(NamedKey::Delete), Modifiers::NONE, P, D, D),
            (&both, named(NamedKey::Delete), CTRL, P, D, D),
            (&both, named(NamedKey::Tab), Modifiers::NONE, D, D, D),
            (&both, named(NamedKey::Tab), Modifiers::SHIFT, D, D, D),
            (&both, named(NamedKey::Escape), Modifiers::NONE, D, D, D),
            (&both, named(NamedKey::Insert), Modifiers::NONE, D, D, D),
            (&both, named(NamedKey::F1), CTRL, D, D, D),
            (&both, named(NamedKey::F24), Modifiers::NONE, D, D, D),
            (
                &[Android],
                named(NamedKey::ArrowLeft),
                Modifiers::NONE,
                D,
                D,
                D,
            ),
            (&[Android], named(NamedKey::Home), Modifiers::SHIFT, D, D, D),
            // Android: the Ctrl edit chords are delivered to a Terminal.
            (&[Android], ch("c"), CTRL, P, D, D),
            (&[Android], ch("x"), CTRL, P, D, D),
            (&[Android], ch("v"), CTRL, P, D, D),
            (&[Android], ch("a"), CTRL, P, D, D),
            (&[Android], ch("c"), META, D, D, D),
            // iOS: caret keys are delivered; bare Cmd+C/X/V/A stay.
            (&[Ios], named(NamedKey::ArrowLeft), Modifiers::NONE, P, D, D),
            (&[Ios], named(NamedKey::ArrowUp), META, P, D, D),
            (&[Ios], named(NamedKey::Home), Modifiers::SHIFT, P, D, D),
            (&[Ios], named(NamedKey::End), ALT, P, D, D),
            (&[Ios], named(NamedKey::PageUp), Modifiers::NONE, P, D, D),
            (&[Ios], named(NamedKey::PageDown), CTRL, P, D, D),
            (&[Ios], ch("c"), META, P, P, P),
            (&[Ios], ch("x"), META, P, P, P),
            (&[Ios], ch("v"), META, P, P, P),
            (&[Ios], ch("a"), META, P, P, P),
            (&[Ios], ch("c"), cmd_shift, D, D, D),
            (&[Ios], ch("c"), CTRL, D, D, D),
            (&[Ios], ch("b"), META, D, D, D),
        ];
        for (platforms, key, m, text, terminal_meta, terminal_plain) in rows {
            for &platform in platforms {
                assert_eq!(
                    route_press(&key, m, EditableFocus::Text, platform),
                    text,
                    "text editable {key:?} {m:?} {platform:?}"
                );
                assert_eq!(
                    route_press(
                        &key,
                        m,
                        EditableFocus::Terminal { alt_is_meta: true },
                        platform
                    ),
                    terminal_meta,
                    "Terminal alt_is_meta=true {key:?} {m:?} {platform:?}"
                );
                assert_eq!(
                    route_press(
                        &key,
                        m,
                        EditableFocus::Terminal { alt_is_meta: false },
                        platform
                    ),
                    terminal_plain,
                    "Terminal alt_is_meta=false {key:?} {m:?} {platform:?}"
                );
            }
        }
    }

    const TERM_META: EditableFocus = EditableFocus::Terminal { alt_is_meta: true };
    const TERM_TEXT: EditableFocus = EditableFocus::Terminal { alt_is_meta: false };

    #[test]
    fn terminal_chord_reads_the_base_character() {
        // Option+B types U+222B on a text field; an Alt-is-Meta Terminal gets the chord.
        assert_eq!(
            resolve_key(None, "\u{222b}", "b", ALT, EditableFocus::Text),
            Some(ch("\u{222b}"))
        );
        assert_eq!(
            resolve_key(None, "\u{222b}", "b", ALT, TERM_META),
            Some(ch("b"))
        );
        // Without the choice the Terminal types the layout's character.
        assert_eq!(
            resolve_key(None, "\u{222b}", "b", ALT, TERM_TEXT),
            Some(ch("\u{222b}"))
        );
        let shift_alt = mods(true, false, true, false);
        assert_eq!(
            resolve_key(None, "\u{131}", "B", shift_alt, TERM_META),
            Some(ch("B"))
        );
        assert_eq!(
            resolve_key(None, "\u{131}", "B", shift_alt, TERM_TEXT),
            Some(ch("\u{131}"))
        );
        // Ctrl and Meta chords read the base character under either choice.
        for focus in [TERM_META, TERM_TEXT] {
            assert_eq!(resolve_key(None, "\u{3}", "c", CTRL, focus), Some(ch("c")));
            assert_eq!(
                resolve_key(None, "\u{3}", "c", mods(false, true, true, false), focus),
                Some(ch("c")),
                "Ctrl+Alt is a chord even without the Alt choice"
            );
            // Shift alone and plain typing still read the typed text.
            assert_eq!(
                resolve_key(None, "A", "a", Modifiers::SHIFT, focus),
                Some(ch("A"))
            );
            assert_eq!(
                resolve_key(None, "a", "a", Modifiers::NONE, focus),
                Some(ch("a"))
            );
        }
        // The Alt choice means nothing with no editable focused.
        assert_eq!(
            resolve_key(None, "\u{222b}", "b", ALT, EditableFocus::None),
            Some(ch("b"))
        );
    }

    #[test]
    fn altgr_character_on_a_terminal_follows_the_alt_choice() {
        // AltGr+Q on a German layout types '@'; the key event's base is 'q'.
        for platform in [MobilePlatform::Android, MobilePlatform::Ios] {
            // alt_is_meta false: typed text, left to the platform.
            let key = resolve_key(None, "@", "q", ALT, TERM_TEXT).unwrap();
            assert_eq!(key, ch("@"));
            assert_eq!(
                route_press(&key, ALT, TERM_TEXT, platform),
                KeyRoute::Platform,
                "{platform:?}"
            );
            let mut app = FakeAppTree::terminal_alt_meta(false);
            let mut keys = HardwareKeys::new();
            assert_eq!(
                down(&mut keys, &mut app, 50, key.clone(), ALT, platform),
                KeyVerdict::NotDelivered,
                "{platform:?}"
            );
            assert!(app.events.is_empty(), "{:?}", app.events);

            // alt_is_meta true: the Meta chord with the base character.
            let key = resolve_key(None, "@", "q", ALT, TERM_META).unwrap();
            assert_eq!(key, ch("q"));
            assert_eq!(
                route_press(&key, ALT, TERM_META, platform),
                KeyRoute::Deliver,
                "{platform:?}"
            );
            let mut app = FakeAppTree::terminal_alt_meta(true);
            let mut keys = HardwareKeys::new();
            // Nothing handles it: the verdict the native fallback keys on.
            assert_eq!(
                down(&mut keys, &mut app, 50, key.clone(), ALT, platform),
                KeyVerdict::Delivered,
                "{platform:?}"
            );
            assert_eq!(
                app.events.last(),
                Some(&InputEvent::Key(KeyEvent {
                    key: key.clone(),
                    modifiers: ALT,
                    repeat: false,
                }))
            );
        }
    }

    #[test]
    fn alt_choice_flip_between_press_and_release_pairs_correctly() {
        let platform = MobilePlatform::Android;
        // Delivered as a chord, released after the field dropped the Alt choice.
        let mut app = FakeAppTree::terminal_alt_meta(true);
        let mut keys = HardwareKeys::new();
        assert_eq!(
            down(&mut keys, &mut app, 51, ch("q"), ALT, platform),
            KeyVerdict::Delivered
        );
        app.alt_is_meta = false;
        assert_eq!(
            up(&mut keys, &mut app, 51, ALT, platform),
            KeyVerdict::Delivered
        );
        assert_eq!(app.events.last(), Some(&key_up(ch("q"), ALT)));
        assert!(keys.held.is_empty());

        // Left to the platform as typed text, released after the field took the choice.
        let mut app = FakeAppTree::terminal_alt_meta(false);
        let mut keys = HardwareKeys::new();
        assert_eq!(
            down(&mut keys, &mut app, 52, ch("@"), ALT, platform),
            KeyVerdict::NotDelivered
        );
        app.alt_is_meta = true;
        assert_eq!(
            up(&mut keys, &mut app, 52, ALT, platform),
            KeyVerdict::NotDelivered
        );
        assert!(app.events.is_empty(), "{:?}", app.events);
        assert!(keys.held.is_empty());
    }

    #[test]
    fn terminal_editable_receives_named_keys_and_chords() {
        let press = |key: Key, m: Modifiers| {
            InputEvent::Key(KeyEvent {
                key,
                modifiers: m,
                repeat: false,
            })
        };
        for platform in [MobilePlatform::Android, MobilePlatform::Ios] {
            let mut app = FakeAppTree::terminal_alt_meta(true);
            let mut keys = HardwareKeys::new();
            let alt_b = resolve_key(None, "\u{222b}", "b", ALT, TERM_META).unwrap();
            assert_eq!(
                down(&mut keys, &mut app, 30, alt_b, ALT, platform),
                KeyVerdict::Delivered
            );
            assert_eq!(app.events.last(), Some(&press(ch("b"), ALT)));
            for (code, key, m) in [
                (31, ch("c"), CTRL),
                (32, named(NamedKey::ArrowLeft), Modifiers::NONE),
                (33, named(NamedKey::Delete), Modifiers::NONE),
                (34, named(NamedKey::Enter), Modifiers::SHIFT),
                (35, named(NamedKey::Backspace), CTRL),
                (36, named(NamedKey::Tab), Modifiers::NONE),
            ] {
                assert_eq!(
                    down(&mut keys, &mut app, code, key.clone(), m, platform),
                    KeyVerdict::Delivered,
                    "{key:?} {m:?} {platform:?}"
                );
                assert_eq!(app.events.last(), Some(&press(key, m)));
            }
            let delivered = app.events.len();
            for (code, key, m) in [
                (40, ch("a"), Modifiers::NONE),
                (41, ch("A"), Modifiers::SHIFT),
                (42, named(NamedKey::Enter), Modifiers::NONE),
                (43, named(NamedKey::Backspace), Modifiers::NONE),
            ] {
                assert_eq!(
                    down(&mut keys, &mut app, code, key.clone(), m, platform),
                    KeyVerdict::NotDelivered,
                    "{key:?} {m:?} {platform:?}"
                );
            }
            let cmd_c = down(&mut keys, &mut app, 44, ch("c"), META, platform);
            match platform {
                MobilePlatform::Ios => assert_eq!(cmd_c, KeyVerdict::NotDelivered),
                MobilePlatform::Android => assert_eq!(cmd_c, KeyVerdict::Delivered),
            }
            let expected = delivered + usize::from(platform == MobilePlatform::Android);
            assert_eq!(app.events.len(), expected, "{platform:?}");
            // A bare Escape is still reported handled so it is never read as Back.
            assert_eq!(
                down(
                    &mut keys,
                    &mut app,
                    111,
                    named(NamedKey::Escape),
                    Modifiers::NONE,
                    platform
                ),
                KeyVerdict::Handled
            );
        }
    }

    #[test]
    fn terminal_press_and_release_pair_across_a_content_type_change() {
        let left = named(NamedKey::ArrowLeft);
        let ios = MobilePlatform::Ios;

        // Delivered under Terminal, released after the field became plain text.
        let mut app = FakeAppTree::terminal();
        let mut keys = HardwareKeys::new();
        assert_eq!(
            down(
                &mut keys,
                &mut app,
                0x50,
                left.clone(),
                Modifiers::NONE,
                ios
            ),
            KeyVerdict::Delivered
        );
        app.terminal = false;
        assert_eq!(
            up(&mut keys, &mut app, 0x50, Modifiers::NONE, ios),
            KeyVerdict::Delivered
        );
        assert_eq!(
            app.events.last(),
            Some(&key_up(left.clone(), Modifiers::NONE))
        );

        // Delivered under Terminal, released after focus left the field.
        let android = MobilePlatform::Android;
        app.terminal = true;
        assert_eq!(
            down(&mut keys, &mut app, 31, ch("c"), CTRL, android),
            KeyVerdict::Delivered
        );
        app.editable = false;
        app.terminal = false;
        assert_eq!(
            up(&mut keys, &mut app, 31, CTRL, android),
            KeyVerdict::Delivered
        );
        assert_eq!(app.events.last(), Some(&key_up(ch("c"), CTRL)));
        assert!(keys.held.is_empty());

        // Platform-owned on a text field, released after it became a Terminal.
        let mut app = FakeAppTree::editing();
        let mut keys = HardwareKeys::new();
        assert_eq!(
            down(
                &mut keys,
                &mut app,
                0x50,
                left.clone(),
                Modifiers::NONE,
                ios
            ),
            KeyVerdict::NotDelivered
        );
        app.terminal = true;
        assert_eq!(
            up(&mut keys, &mut app, 0x50, Modifiers::NONE, ios),
            KeyVerdict::NotDelivered
        );
        assert!(app.events.is_empty(), "{:?}", app.events);

        // Platform-owned on a Terminal (bare Enter), released after it became plain text.
        let mut app = FakeAppTree::terminal();
        let mut keys = HardwareKeys::new();
        assert_eq!(
            down(
                &mut keys,
                &mut app,
                66,
                named(NamedKey::Enter),
                Modifiers::NONE,
                android
            ),
            KeyVerdict::NotDelivered
        );
        app.terminal = false;
        assert_eq!(
            up(&mut keys, &mut app, 66, Modifiers::NONE, android),
            KeyVerdict::NotDelivered
        );
        assert!(app.events.is_empty(), "{:?}", app.events);
        assert!(keys.held.is_empty());
    }

    #[test]
    fn soft_backspace_on_a_terminal_is_unchanged() {
        for platform in [MobilePlatform::Android, MobilePlatform::Ios] {
            let mut app = FakeAppTree::terminal();
            let mut keys = HardwareKeys::new();
            let backspace = named(NamedKey::Backspace);
            assert_eq!(
                down(
                    &mut keys,
                    &mut app,
                    67,
                    backspace.clone(),
                    Modifiers::NONE,
                    platform
                ),
                KeyVerdict::NotDelivered,
                "a bare hardware Backspace on a Terminal stays with the platform"
            );
            assert_eq!(keys.soft_backspace(&mut app), KeyVerdict::Delivered);
            assert_eq!(
                app.events,
                vec![
                    InputEvent::Key(KeyEvent {
                        key: backspace.clone(),
                        modifiers: Modifiers::NONE,
                        repeat: false,
                    }),
                    key_up(backspace, Modifiers::NONE),
                ]
            );
            assert!(keys.held.is_empty());
        }
    }

    #[test]
    fn action_codes_are_pinned() {
        assert_eq!(KeyAction::from_code(0), Some(KeyAction::Down));
        assert_eq!(KeyAction::from_code(1), Some(KeyAction::Up));
        assert_eq!(KeyAction::from_code(2), Some(KeyAction::Modifiers));
        assert_eq!(KeyAction::from_code(3), Some(KeyAction::Cancel));
        assert_eq!(KeyAction::from_code(4), None);
        assert_eq!(KeyAction::from_code(u32::MAX), None);
        assert_eq!(KeyVerdict::NotDelivered.code(), 0);
        assert_eq!(KeyVerdict::Delivered.code(), 1);
        assert_eq!(KeyVerdict::Handled.code(), 2);
    }
}
