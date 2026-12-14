//! Hardware-keyboard input for the mobile shells: raw platform key data in,
//! [`InputEvent::Key`] / [`InputEvent::KeyUp`] out.
//!
//! Android hands the shell a `keyCode`, its typed and base code points and a
//! meta state; iOS hands it a HID usage, `characters`,
//! `charactersIgnoringModifiers` and modifier flags. The tables here turn
//! either into a frust [`Key`] and [`Modifiers`], and [`HardwareKeys`] delivers
//! every press that resolves to a key to the tree first, whatever is focused.
//! The focused widget decides what it takes: a press it declines (the verdict
//! is [`KeyVerdict::Delivered`]) or leaves to the platform
//! ([`KeyVerdict::LeftToPlatform`]) goes on to the platform text system, which
//! types or edits and syncs the result back as IME state. A character under
//! Ctrl, Meta or Alt is a chord carrying its base character, so a widget that
//! declines Alt+B lets the platform type the layout's composed character.
//! Neither shell holds mapping logic; both call this module through their FFI
//! glue, with [`KeyAction`] and [`KeyVerdict`] as the shared numeric ABI.

use std::time::Duration;

use web_time::Instant;

use frust_core::{InputEvent, Key, KeyEvent, Modifiers, NamedKey};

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
    /// The tree saw the key and the focused widget left it to the platform text
    /// system ([`AppTree::key_left_to_platform`]), as for a key typed during a
    /// composition. Like [`Self::Delivered`], the platform still acts on it.
    LeftToPlatform = 3,
}

impl KeyVerdict {
    /// The ABI code of this verdict.
    pub fn code(self) -> u8 {
        self as u8
    }
}

/// The mobile platform a key came from. Only iOS releases the keys held under
/// Command on a Command lift and records text echoes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobilePlatform {
    Android,
    Ios,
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

/// Resolve a press into a frust [`Key`]. A named key wins. Otherwise a chord
/// (Ctrl, Meta or Alt held) uses the `base` text, so `Ctrl+C` reads as `c` and
/// `Alt+B` as `b`; plain typing, Shift included, uses `typed`. Empty text,
/// control characters, UIKit's `UIKeyInput*` special strings and text over 16
/// bytes give `None`.
pub fn resolve_key(
    named: Option<NamedKey>,
    typed: &str,
    base: &str,
    mods: Modifiers,
) -> Option<Key> {
    if let Some(named) = named {
        return Some(Key::Named(named));
    }
    let chord = mods.ctrl || mods.meta || mods.alt;
    let text = if chord { base } else { typed };
    let rejected = text.is_empty()
        || text.len() > MAX_KEY_TEXT_BYTES
        || text.starts_with("UIKeyInput")
        || text.chars().any(char::is_control);
    (!rejected).then(|| Key::Character(text.to_string()))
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
    /// The codes of held keys whose press the tree left to the platform, noted
    /// at the press so the release's log line never reads it back afterwards.
    left_presses: Vec<u32>,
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
            left_presses: Vec::new(),
            modifiers: Modifiers::NONE,
            text_echoes: Vec::new(),
            clock,
        }
    }

    /// Feed one platform key callback to `app`. `code` is the platform key code
    /// (Android `keyCode`, iOS HID usage), `key` the [`resolve_key`] result.
    /// A press with no key is not delivered; every other press is, whatever is
    /// focused, and its verdict is the tree's answer. A release is delivered only
    /// for a delivered press, carrying the key recorded at the press. A bare Escape with an
    /// editable focused reports [`KeyVerdict::Handled`] even when the field declines it, so the
    /// platform never also reads that press as Back. A press the tree left to the platform
    /// ([`AppTree::key_left_to_platform`]) is [`KeyVerdict::LeftToPlatform`], that Escape
    /// included; its log lines name no key code, the release's decided by what the press
    /// recorded. A release reports [`KeyVerdict::Delivered`]. [`KeyAction::Modifiers`] reports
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
            self.left_presses.clear();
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
    /// `UIKeyCommand` action ran this way. Delivery is that of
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
    /// So an Enter, bare or chorded, that a focused field declines reaches it once as that key; a
    /// Return UIKit then inserts for it is dropped, so no second Enter follows and the field text
    /// is unchanged. An echo is bounded: only activity within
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
    /// the key itself. The press is never recorded as held, so no Backspace
    /// outlives the release. With nothing focused, or when it echoes a delivered hardware
    /// Backspace ([`Self::take_text_echo`]), it delivers nothing and reports
    /// [`KeyVerdict::NotDelivered`]; otherwise [`KeyVerdict::LeftToPlatform`] when
    /// the focused widget left the press to the platform, [`KeyVerdict::Handled`]
    /// when the tree took it and [`KeyVerdict::Delivered`] when it did not.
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
        let left = app.key_left_to_platform();
        app.event(&InputEvent::KeyUp(key));
        let verdict = if left {
            KeyVerdict::LeftToPlatform
        } else if outcome.handled {
            KeyVerdict::Handled
        } else {
            KeyVerdict::Delivered
        };
        log::debug!("frust-keys SoftBackspace {verdict:?}");
        verdict
    }

    fn release(&mut self, app: &mut dyn AppTree, code: u32, mods: Modifiers) -> KeyVerdict {
        self.release_echoes(|echo| echo.code == code);
        let names_code = self.release_names_code(code);
        let Some(key) = self.held.release(&code) else {
            log::debug!("frust-keys Up {:?}", KeyVerdict::NotDelivered);
            return KeyVerdict::NotDelivered;
        };
        app.event(&InputEvent::KeyUp(KeyEvent {
            key,
            modifiers: mods,
            repeat: false,
        }));
        if names_code {
            log::debug!("frust-keys Up {:?} code={code}", KeyVerdict::Delivered);
        } else {
            log::debug!(
                "frust-keys Up {:?} left to the platform",
                KeyVerdict::Delivered
            );
        }
        KeyVerdict::Delivered
    }

    /// Note whether the press of `code` just dispatched was `left` to the
    /// platform. A repeat that was not left keeps what its first press noted.
    fn note_left_press(&mut self, code: u32, left: bool, repeat: bool) {
        let noted = self.left_presses.contains(&code);
        if left && !noted {
            if self.left_presses.len() >= PressedKeys::<u32>::CAPACITY {
                self.left_presses.remove(0);
            }
            self.left_presses.push(code);
        } else if !left && !repeat && noted {
            self.left_presses.retain(|&held| held != code);
        }
    }

    /// Whether the release of `code` may log its key code: only when its press
    /// was not left to the platform, as noted at the press. Forgets the note.
    fn release_names_code(&mut self, code: u32) -> bool {
        let noted = self.left_presses.contains(&code);
        self.left_presses.retain(|&held| held != code);
        !noted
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
        let editing = app.ime_state().is_some_and(|ime| ime.active);
        let bare_escape = key == Key::Named(NamedKey::Escape) && mods == Modifiers::NONE;
        self.held.press(code, key.clone(), mods);
        let outcome = app.event(&InputEvent::Key(KeyEvent {
            key,
            modifiers: mods,
            repeat,
        }));
        // A press left to the platform is the platform's, a composition's Escape included.
        let left = app.key_left_to_platform();
        self.note_left_press(code, left, repeat);
        let verdict = if left {
            KeyVerdict::LeftToPlatform
        } else if outcome.handled || (bare_escape && editing) {
            KeyVerdict::Handled
        } else {
            KeyVerdict::Delivered
        };
        // An iOS press UIKit may echo: Enter or Backspace delivered to a focused editable and not
        // handled goes on to `super`, whose text input may report it again as that key. A key
        // command's press never reaches the text input, so it records none.
        if let Some(key) = echo_key.filter(|_| {
            record_echo
                && platform == MobilePlatform::Ios
                && editing
                && matches!(verdict, KeyVerdict::Delivered | KeyVerdict::LeftToPlatform)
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
        // The code of a key typed into a field, an obscured one included, is never logged.
        if left {
            log::debug!("frust-keys Down {verdict:?} left to the platform");
        } else {
            log::debug!("frust-keys Down {verdict:?} code={code}");
        }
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
    use frust_core::{ImeContentType, PaintOutcome, PaintScene, SemanticsUpdate};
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
        /// What `key_left_to_platform` reports after every event.
        left_to_platform: bool,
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
        fn key_left_to_platform(&self) -> bool {
            self.left_to_platform
        }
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
        assert_eq!(resolve_key(None, " ", " ", Modifiers::NONE), Some(ch(" ")));
        assert_eq!(resolve_key(None, " ", " ", Modifiers::SHIFT), Some(ch(" ")));
    }

    #[test]
    fn chord_uses_the_base_character() {
        // Android Ctrl+C types U+0003; the base is the plain letter.
        assert_eq!(resolve_key(None, "\u{3}", "c", CTRL), Some(ch("c")));
        assert_eq!(resolve_key(None, "ç", "c", META), Some(ch("c")));
        // Option is a chord key too: Option+A reads `a`, not the composed `å`.
        assert_eq!(resolve_key(None, "å", "a", ALT), Some(ch("a")));
        assert_eq!(
            resolve_key(None, "\u{3}", "c", mods(false, true, true, false)),
            Some(ch("c"))
        );
        // Shift alone types the shifted text, and plain typing the typed text.
        assert_eq!(resolve_key(None, "A", "a", Modifiers::SHIFT), Some(ch("A")));
        assert_eq!(resolve_key(None, "a", "a", Modifiers::NONE), Some(ch("a")));
        // A named key wins over any text.
        assert_eq!(
            resolve_key(Some(NamedKey::Tab), "\t", "\t", CTRL),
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
                resolve_key(None, text, text, Modifiers::NONE),
                None,
                "{text:?}"
            );
        }
        assert_eq!(
            resolve_key(None, "abcdefghijklmnopq", "", Modifiers::NONE),
            None
        );
        assert_eq!(
            resolve_key(None, "abcdefghijklmnop", "", Modifiers::NONE),
            Some(ch("abcdefghijklmnop"))
        );
        assert_eq!(
            resolve_key(
                Some(NamedKey::ArrowUp),
                "UIKeyInputUpArrow",
                "UIKeyInputUpArrow",
                Modifiers::NONE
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

    /// The fakes a press may meet: nothing focused, a text field, and Terminal
    /// fields with either Alt choice, which the router never reads.
    fn every_focus() -> [FakeAppTree; 4] {
        [
            FakeAppTree::default(),
            FakeAppTree::editing(),
            FakeAppTree::terminal_alt_meta(false),
            FakeAppTree::terminal_alt_meta(true),
        ]
    }

    #[test]
    fn every_resolved_press_is_delivered_and_judged_by_the_tree() {
        for platform in [MobilePlatform::Android, MobilePlatform::Ios] {
            for handled in [false, true] {
                for mut app in every_focus() {
                    app.handled = handled;
                    let editable = app.editable;
                    let mut keys = HardwareKeys::new();
                    for key in every_key() {
                        for m in every_chord() {
                            let bare_escape =
                                key == named(NamedKey::Escape) && m == Modifiers::NONE;
                            let expected = if handled || (bare_escape && editable) {
                                KeyVerdict::Handled
                            } else {
                                KeyVerdict::Delivered
                            };
                            let why = format!(
                                "{key:?} {m:?} {platform:?} handled={handled} editable={editable}"
                            );
                            assert_eq!(
                                down(&mut keys, &mut app, 29, key.clone(), m, platform),
                                expected,
                                "{why}"
                            );
                            assert_eq!(
                                app.events.last(),
                                Some(&InputEvent::Key(KeyEvent {
                                    key: key.clone(),
                                    modifiers: m,
                                    repeat: false,
                                })),
                                "{why}"
                            );
                            assert_eq!(
                                up(&mut keys, &mut app, 29, m, platform),
                                KeyVerdict::Delivered,
                                "{why}"
                            );
                            assert_eq!(app.events.last(), Some(&key_up(key.clone(), m)), "{why}");
                        }
                    }
                    assert!(keys.held.is_empty(), "{platform:?}");
                }
            }
        }
    }

    #[test]
    fn typing_editing_and_caret_keys_reach_a_focused_field() {
        let shift_alt = mods(true, false, true, false);
        for platform in [MobilePlatform::Android, MobilePlatform::Ios] {
            for mut app in [FakeAppTree::editing(), FakeAppTree::terminal()] {
                let mut keys = HardwareKeys::new();
                for (code, key, m) in [
                    (29, ch("a"), Modifiers::NONE),
                    (30, ch("A"), Modifiers::SHIFT),
                    (31, ch(" "), Modifiers::NONE),
                    (32, named(NamedKey::Backspace), Modifiers::NONE),
                    (33, named(NamedKey::Delete), Modifiers::NONE),
                    (34, named(NamedKey::Enter), Modifiers::NONE),
                    (35, named(NamedKey::ArrowLeft), Modifiers::NONE),
                    (36, named(NamedKey::ArrowUp), Modifiers::SHIFT),
                    (37, named(NamedKey::Home), Modifiers::NONE),
                    (38, ch("c"), CTRL),
                    (39, ch("v"), META),
                    (40, ch("b"), ALT),
                    (41, ch("B"), shift_alt),
                    (42, named(NamedKey::Tab), Modifiers::NONE),
                ] {
                    assert_eq!(
                        down(&mut keys, &mut app, code, key.clone(), m, platform),
                        KeyVerdict::Delivered,
                        "{key:?} {m:?} {platform:?}"
                    );
                    assert_eq!(
                        app.events.last(),
                        Some(&InputEvent::Key(KeyEvent {
                            key,
                            modifiers: m,
                            repeat: false,
                        }))
                    );
                }
                // iOS releases Meta+V on the Command lift; only the presses are counted.
                let presses = app
                    .events
                    .iter()
                    .filter(|event| matches!(event, InputEvent::Key(_)))
                    .count();
                assert_eq!(presses, 14, "{platform:?}");
            }
        }
    }

    #[test]
    fn alt_b_resolves_to_b_with_alt_for_every_focus_state() {
        // Option+B types U+222B, Shift+Option+B U+0131; AltGr+Q types '@' on a German layout.
        let shift_alt = mods(true, false, true, false);
        let cases = [
            ("\u{222b}", "b", ALT),
            ("\u{131}", "B", shift_alt),
            ("@", "q", ALT),
        ];
        for (typed, base, m) in cases {
            assert_eq!(resolve_key(None, typed, base, m), Some(ch(base)));
        }
        for platform in [MobilePlatform::Android, MobilePlatform::Ios] {
            for mut app in every_focus() {
                let mut keys = HardwareKeys::new();
                for (code, (typed, base, m)) in (50..).zip(cases) {
                    let key = resolve_key(None, typed, base, m).unwrap();
                    // Nothing handles it: the verdict the platform's text fallback keys on.
                    assert_eq!(
                        down(&mut keys, &mut app, code, key, m, platform),
                        KeyVerdict::Delivered,
                        "{base} {platform:?} editable={}",
                        app.editable
                    );
                    assert_eq!(
                        app.events.last(),
                        Some(&InputEvent::Key(KeyEvent {
                            key: ch(base),
                            modifiers: m,
                            repeat: false,
                        }))
                    );
                }
            }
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
    fn soft_backspace_delivers_a_press_and_release_to_any_focused_field() {
        let backspace = named(NamedKey::Backspace);
        for mut app in [FakeAppTree::editing(), FakeAppTree::terminal()] {
            let mut keys = HardwareKeys::new();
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
    fn a_declined_bare_enter_or_backspace_leaves_an_echo_on_every_field() {
        let ios = MobilePlatform::Ios;
        for mut app in [FakeAppTree::editing(), FakeAppTree::terminal()] {
            let mut keys = echo_keys();
            for (usage, key) in [
                (ENTER_USAGE, NamedKey::Enter),
                (BACKSPACE_USAGE, NamedKey::Backspace),
            ] {
                assert_eq!(
                    down(&mut keys, &mut app, usage, named(key), Modifiers::NONE, ios),
                    KeyVerdict::Delivered,
                    "{key:?}: the field sees the press first"
                );
                up(&mut keys, &mut app, usage, Modifiers::NONE, ios);
                assert!(keys.take_text_echo(&app, key), "{key:?}");
                assert!(!keys.take_text_echo(&app, key), "{key:?}: one echo");
            }
            assert_eq!(app.events.len(), 4, "each press and release once");
        }
    }

    #[test]
    fn no_return_echo_without_a_declined_delivered_press() {
        let enter = named(NamedKey::Enter);
        let mut app = FakeAppTree::terminal();
        let mut keys = echo_keys();
        let ios = MobilePlatform::Ios;
        // A handled press never reaches UIKit, so nothing can echo.
        app.handled = true;
        assert_eq!(
            down(
                &mut keys,
                &mut app,
                ENTER_USAGE,
                enter.clone(),
                Modifiers::NONE,
                ios
            ),
            KeyVerdict::Handled
        );
        assert!(!keys.take_text_echo(&app, NamedKey::Enter));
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
        // A Ctrl+Enter UIKit never echoed; a later Enter the field handles leaves none of its
        // own, so a Return after it is not taken for the stale echo.
        down(&mut keys, &mut app, ENTER_USAGE, enter.clone(), CTRL, ios);
        up(&mut keys, &mut app, ENTER_USAGE, Modifiers::NONE, ios);
        app.handled = true;
        down(
            &mut keys,
            &mut app,
            ENTER_USAGE,
            enter.clone(),
            Modifiers::NONE,
            ios,
        );
        app.handled = false;
        up(&mut keys, &mut app, ENTER_USAGE, Modifiers::NONE, ios);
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

    #[test]
    fn press_and_release_pair_across_a_focus_or_content_type_change() {
        let left = named(NamedKey::ArrowLeft);
        let ios = MobilePlatform::Ios;
        let android = MobilePlatform::Android;

        // Delivered to a Terminal, released after the field became plain text.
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
        assert_eq!(app.events.last(), Some(&key_up(left, Modifiers::NONE)));

        // Delivered to a text field, released after focus left it.
        assert_eq!(
            down(&mut keys, &mut app, 31, ch("a"), Modifiers::NONE, android),
            KeyVerdict::Delivered
        );
        app.editable = false;
        assert_eq!(
            up(&mut keys, &mut app, 31, Modifiers::NONE, android),
            KeyVerdict::Delivered
        );
        assert_eq!(app.events.last(), Some(&key_up(ch("a"), Modifiers::NONE)));

        // An Alt chord delivered with the Alt choice on, released after the field dropped it.
        let mut app = FakeAppTree::terminal_alt_meta(true);
        assert_eq!(
            down(&mut keys, &mut app, 51, ch("q"), ALT, android),
            KeyVerdict::Delivered
        );
        app.alt_is_meta = false;
        assert_eq!(
            up(&mut keys, &mut app, 51, ALT, android),
            KeyVerdict::Delivered
        );
        assert_eq!(app.events.last(), Some(&key_up(ch("q"), ALT)));
        assert!(keys.held.is_empty());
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
        assert_eq!(KeyVerdict::LeftToPlatform.code(), 3);
    }

    #[test]
    fn a_bare_escape_left_to_the_platform_answers_left_to_platform() {
        let escape = named(NamedKey::Escape);
        for platform in [MobilePlatform::Android, MobilePlatform::Ios] {
            let mut app = FakeAppTree {
                left_to_platform: true,
                ..FakeAppTree::editing()
            };
            let mut keys = HardwareKeys::new();
            let verdict = down(
                &mut keys,
                &mut app,
                111,
                escape.clone(),
                Modifiers::NONE,
                platform,
            );
            assert_eq!(
                verdict,
                KeyVerdict::LeftToPlatform,
                "the keyboard app gets it"
            );
            let verdict = up(&mut keys, &mut app, 111, Modifiers::NONE, platform);
            assert_eq!(verdict, KeyVerdict::Delivered);

            app.left_to_platform = false;
            let verdict = down(
                &mut keys,
                &mut app,
                111,
                escape.clone(),
                Modifiers::NONE,
                platform,
            );
            assert_eq!(
                verdict,
                KeyVerdict::Handled,
                "a declined one is still kept from Back"
            );
        }
    }

    #[test]
    fn a_press_left_to_the_platform_answers_left_even_if_reported_handled() {
        let mut app = FakeAppTree {
            left_to_platform: true,
            handled: true,
            ..FakeAppTree::editing()
        };
        let mut keys = HardwareKeys::new();
        let verdict = down(
            &mut keys,
            &mut app,
            0x04,
            ch("a"),
            Modifiers::NONE,
            MobilePlatform::Android,
        );
        assert_eq!(verdict, KeyVerdict::LeftToPlatform);
    }

    #[test]
    fn a_declined_press_still_answers_delivered() {
        for platform in [MobilePlatform::Android, MobilePlatform::Ios] {
            for mut app in [FakeAppTree::editing(), FakeAppTree::default()] {
                let mut keys = HardwareKeys::new();
                for (code, key) in [(66, named(NamedKey::Enter)), (0x04, ch("a"))] {
                    let verdict = down(&mut keys, &mut app, code, key, Modifiers::NONE, platform);
                    assert_eq!(verdict, KeyVerdict::Delivered, "{platform:?}");
                    up(&mut keys, &mut app, code, Modifiers::NONE, platform);
                }
            }
        }
    }

    #[test]
    fn a_soft_backspace_the_field_leaves_answers_left_to_platform() {
        let mut app = FakeAppTree {
            left_to_platform: true,
            ..FakeAppTree::editing()
        };
        let mut keys = HardwareKeys::new();
        assert_eq!(keys.soft_backspace(&mut app), KeyVerdict::LeftToPlatform);
        assert_eq!(app.events.len(), 2, "the press and its release");
    }

    #[test]
    fn a_key_command_press_the_field_leaves_answers_left_to_platform() {
        let mut app = FakeAppTree {
            left_to_platform: true,
            ..FakeAppTree::editing()
        };
        let mut keys = echo_keys();
        let verdict =
            keys.dispatch_command_press(&mut app, 0x06, Some(ch("c")), META, MobilePlatform::Ios);
        assert_eq!(verdict, KeyVerdict::LeftToPlatform);
    }

    #[test]
    fn the_up_log_reads_the_record_the_press_left() {
        let android = MobilePlatform::Android;
        let mut app = FakeAppTree {
            left_to_platform: true,
            ..FakeAppTree::editing()
        };
        let mut keys = HardwareKeys::new();
        down(
            &mut keys,
            &mut app,
            66,
            named(NamedKey::Enter),
            Modifiers::NONE,
            android,
        );
        // The release's own dispatch no longer reports the key as left.
        app.left_to_platform = false;
        assert!(
            !keys.release_names_code(66),
            "the press was left, so its release names no code"
        );
        assert!(keys.release_names_code(66), "the record is spent");

        down(
            &mut keys,
            &mut app,
            66,
            named(NamedKey::Enter),
            Modifiers::NONE,
            android,
        );
        // A release whose own dispatch reports left still names the code of a press that was not.
        app.left_to_platform = true;
        assert!(keys.release_names_code(66));
    }

    #[test]
    fn a_left_press_record_ends_at_its_release_a_fresh_press_or_a_cancel() {
        let android = MobilePlatform::Android;
        let enter = named(NamedKey::Enter);
        let mut app = FakeAppTree {
            left_to_platform: true,
            ..FakeAppTree::editing()
        };
        let mut keys = HardwareKeys::new();
        down(
            &mut keys,
            &mut app,
            66,
            enter.clone(),
            Modifiers::NONE,
            android,
        );
        assert_eq!(keys.left_presses, [66]);
        up(&mut keys, &mut app, 66, Modifiers::NONE, android);
        assert!(keys.left_presses.is_empty(), "the release spends it");

        down(
            &mut keys,
            &mut app,
            66,
            enter.clone(),
            Modifiers::NONE,
            android,
        );
        app.left_to_platform = false;
        let repeat = keys.dispatch(
            &mut app,
            KeyAction::Down,
            66,
            Some(enter.clone()),
            Modifiers::NONE,
            true,
            android,
        );
        assert_eq!(repeat, KeyVerdict::Delivered);
        assert_eq!(
            keys.left_presses,
            [66],
            "a repeat keeps the first press's record"
        );
        down(
            &mut keys,
            &mut app,
            66,
            enter.clone(),
            Modifiers::NONE,
            android,
        );
        assert!(
            keys.left_presses.is_empty(),
            "a fresh press that is not left ends it"
        );

        app.left_to_platform = true;
        down(&mut keys, &mut app, 66, enter, Modifiers::NONE, android);
        keys.dispatch(
            &mut app,
            KeyAction::Cancel,
            0,
            None,
            Modifiers::NONE,
            false,
            android,
        );
        assert!(keys.left_presses.is_empty(), "a cancel ends it");
    }

    #[test]
    fn an_enter_left_to_the_platform_on_ios_still_records_its_echo() {
        let ios = MobilePlatform::Ios;
        let mut app = FakeAppTree {
            left_to_platform: true,
            ..FakeAppTree::editing()
        };
        let mut keys = echo_keys();
        let enter = named(NamedKey::Enter);
        let verdict = down(
            &mut keys,
            &mut app,
            ENTER_USAGE,
            enter,
            Modifiers::NONE,
            ios,
        );
        assert_eq!(verdict, KeyVerdict::LeftToPlatform);
        assert!(
            keys.take_text_echo(&app, NamedKey::Enter),
            "UIKit's Return is that press"
        );
    }
}
