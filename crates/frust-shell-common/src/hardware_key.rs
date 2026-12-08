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
//! never delivered while an editable is focused. Neither shell holds mapping
//! logic; both call this module through their FFI glue, with [`KeyAction`] and
//! [`KeyVerdict`] as the shared numeric ABI.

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

/// Resolve a press into a frust [`Key`]. A named key wins. Otherwise a chord
/// (Ctrl or Meta held, or Alt held with no editable focused, where Option has no
/// text to type) uses the `base` text, so `Ctrl+C` reads as `c`; plain typing
/// uses `typed`. Empty text, control characters, UIKit's `UIKeyInput*` special
/// strings and text over 16 bytes give `None`.
pub fn resolve_key(
    named: Option<NamedKey>,
    typed: &str,
    base: &str,
    mods: Modifiers,
    editable_focused: bool,
) -> Option<Key> {
    if let Some(named) = named {
        return Some(Key::Named(named));
    }
    let chord = mods.ctrl || mods.meta || (mods.alt && !editable_focused);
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
pub fn route_press(
    key: &Key,
    mods: Modifiers,
    editable_focused: bool,
    platform: MobilePlatform,
) -> KeyRoute {
    if !editable_focused {
        return KeyRoute::Deliver;
    }
    let platform_owned = match key {
        Key::Character(_) if !mods.ctrl && !mods.meta => true,
        Key::Character(text) => match platform {
            MobilePlatform::Android => mods.ctrl && is_edit_letter(text),
            MobilePlatform::Ios => {
                mods.meta && !mods.ctrl && !mods.shift && !mods.alt && is_edit_letter(text)
            }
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
    };
    if platform_owned {
        KeyRoute::Platform
    } else {
        KeyRoute::Deliver
    }
}

/// A mobile shell's hardware-key state: the presses it delivered, paired with
/// their platform key code so a release names the key that went down, and the
/// modifier chord last pushed to the tree.
#[derive(Debug, Default)]
pub struct HardwareKeys {
    held: PressedKeys<u32>,
    modifiers: Modifiers,
}

impl HardwareKeys {
    /// No key held, no modifier pushed.
    pub fn new() -> Self {
        Self::default()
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
            self.modifiers = Modifiers::NONE;
            app.set_modifiers(Modifiers::NONE);
            log::debug!("frust-keys {action:?} {:?}", KeyVerdict::Delivered);
            return KeyVerdict::Delivered;
        }
        self.sync_modifiers(app, mods, platform);
        match action {
            KeyAction::Down => self.press(app, code, key, mods, repeat, platform),
            KeyAction::Up => self.release(app, code, mods),
            _ => {
                log::debug!("frust-keys {action:?} {:?}", KeyVerdict::NotDelivered);
                KeyVerdict::NotDelivered
            }
        }
    }

    /// Push a changed chord to the tree. On iOS a Command lift first releases
    /// every key pressed under Command, since UIKit may send them no release.
    fn sync_modifiers(&mut self, app: &mut dyn AppTree, mods: Modifiers, platform: MobilePlatform) {
        if mods == self.modifiers {
            return;
        }
        let meta_lifted = self.modifiers.meta && !mods.meta;
        self.modifiers = mods;
        app.set_modifiers(mods);
        if platform == MobilePlatform::Ios && meta_lifted {
            for key in self.held.release_pressed_with_meta() {
                app.event(&InputEvent::KeyUp(KeyEvent {
                    key,
                    modifiers: mods,
                    repeat: false,
                }));
            }
        }
    }

    /// Deliver a soft-keyboard Backspace that had nothing to delete: a press then
    /// a release of [`NamedKey::Backspace`] (no modifiers, not a repeat) down the
    /// focus path. The platform text buffer did not change, so the host reports
    /// the key itself; this skips only the [`route_press`] platform-owned check
    /// that keeps a hardware Backspace with the platform while an editable is
    /// focused. The press is never recorded as held, so no Backspace outlives the
    /// release. With nothing focused it delivers nothing and reports
    /// [`KeyVerdict::NotDelivered`]; otherwise [`KeyVerdict::Handled`] when the
    /// tree took the press and [`KeyVerdict::Delivered`] when it did not.
    pub fn soft_backspace(&mut self, app: &mut dyn AppTree) -> KeyVerdict {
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

    fn press(
        &mut self,
        app: &mut dyn AppTree,
        code: u32,
        key: Option<Key>,
        mods: Modifiers,
        repeat: bool,
        platform: MobilePlatform,
    ) -> KeyVerdict {
        let Some(key) = key else {
            log::debug!("frust-keys Down {:?} unmapped", KeyVerdict::NotDelivered);
            return KeyVerdict::NotDelivered;
        };
        let editable_focused = app.ime_state().is_some_and(|ime| ime.active);
        let route = route_press(&key, mods, editable_focused, platform);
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
        let verdict = if outcome.handled || (bare_escape && editable_focused) {
            KeyVerdict::Handled
        } else {
            KeyVerdict::Delivered
        };
        log::debug!("frust-keys Down {verdict:?} {route:?} code={code}");
        verdict
    }
}

#[cfg(test)]
mod tests {
    use std::any::Any;

    use frust_core::accesskit;
    use frust_core::anim::FrameTime;
    use frust_core::event::{EditingState, EventOutcome, ImeState};
    use frust_core::view::ChangeFlags;
    use frust_core::{PaintOutcome, PaintScene, SemanticsUpdate};
    use kurbo::Size;

    use super::*;

    /// Records every event and modifier push; `editable` drives `ime_state`.
    #[derive(Default)]
    struct FakeAppTree {
        editable: bool,
        handled: bool,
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
            unimplemented!()
        }
        fn layout(&mut self, _logical: Size, _text_ctx: &mut dyn Any) {
            unimplemented!()
        }
        fn paint(&mut self, _scene: &mut dyn PaintScene, _frame_time: FrameTime) -> PaintOutcome {
            unimplemented!()
        }
        fn event(&mut self, event: &InputEvent) -> EventOutcome {
            self.events.push(event.clone());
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
                ..ImeState::default()
            })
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
        for editable in [false, true] {
            assert_eq!(
                resolve_key(None, " ", " ", Modifiers::NONE, editable),
                Some(ch(" "))
            );
        }
        assert_eq!(
            resolve_key(None, " ", " ", Modifiers::SHIFT, false),
            Some(ch(" "))
        );
    }

    #[test]
    fn chord_uses_the_base_character() {
        // Android Ctrl+C types U+0003; the base is the plain letter.
        assert_eq!(resolve_key(None, "\u{3}", "c", CTRL, true), Some(ch("c")));
        assert_eq!(resolve_key(None, "ç", "c", META, true), Some(ch("c")));
        // Option with no editable is a chord; with an editable it types text.
        assert_eq!(resolve_key(None, "å", "a", ALT, false), Some(ch("a")));
        assert_eq!(resolve_key(None, "å", "a", ALT, true), Some(ch("å")));
        // Shift alone types the shifted text.
        assert_eq!(
            resolve_key(None, "A", "a", Modifiers::SHIFT, true),
            Some(ch("A"))
        );
        // A named key wins over any text.
        assert_eq!(
            resolve_key(Some(NamedKey::Tab), "\t", "\t", CTRL, true),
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
                resolve_key(None, text, text, Modifiers::NONE, false),
                None,
                "{text:?}"
            );
        }
        assert_eq!(
            resolve_key(None, "abcdefghijklmnopq", "", Modifiers::NONE, false),
            None
        );
        assert_eq!(
            resolve_key(None, "abcdefghijklmnop", "", Modifiers::NONE, false),
            Some(ch("abcdefghijklmnop"))
        );
        assert_eq!(
            resolve_key(
                Some(NamedKey::ArrowUp),
                "UIKeyInputUpArrow",
                "UIKeyInputUpArrow",
                Modifiers::NONE,
                false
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
                        route_press(&key, m, false, platform),
                        KeyRoute::Deliver,
                        "{key:?} {m:?} {platform:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn route_table_editable_android() {
        let android = |key: Key, m: Modifiers| route_press(&key, m, true, MobilePlatform::Android);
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
        let ios = |key: Key, m: Modifiers| route_press(&key, m, true, MobilePlatform::Ios);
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
