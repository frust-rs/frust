//! Which hardware key presses a focused text field leaves to the platform text
//! system behind the tree ([`PlatformTextInput`]), so the platform types, deletes
//! and runs its own edit chords instead of the field doing it a second time.
//!
//! This is the widget layer's single copy of that table; the field leaves a
//! press the table names to the platform
//! ([`EventCtx::leave_key_to_platform`](frust_core::EventCtx::leave_key_to_platform))
//! before it edits anything.

use frust_core::{Key, Modifiers, NamedKey, PlatformTextInput};

/// Whether a focused text field on `host` leaves the press `key` + `mods` to the
/// platform text system; `composing` is whether the field holds a live composition.
///
/// - [`PlatformTextInput::None`] (desktop, web, tests), and any host this
///   version does not know: never.
/// - Android and iOS during a composition: every key, since the input method owns them.
/// - Android and iOS otherwise: a character with neither Ctrl nor Meta held (Alt
///   included: the platform types the layout's character); Backspace and
///   Delete under any modifiers; the clipboard and select-all chords (Ctrl+C/X/V/A
///   on Android, Command+C/X/V/A with no other modifier on iOS).
/// - iOS only: the arrows, Home, End, PageUp and PageDown under any modifiers,
///   since UIKit moves the caret itself.
///
/// Enter, Tab, Escape, the function keys, Insert and the named Copy/Cut/Paste
/// keys are never the platform's here.
pub(crate) fn platform_keeps(
    host: PlatformTextInput,
    key: &Key,
    mods: Modifiers,
    composing: bool,
) -> bool {
    let ios = match host {
        PlatformTextInput::Android => false,
        PlatformTextInput::Ios => true,
        _ => return false,
    };
    if composing {
        return true;
    }
    match key {
        Key::Character(_) if !mods.ctrl && !mods.meta => true,
        Key::Character(text) if ios => command_alone(mods) && is_edit_letter(text),
        Key::Character(text) => mods.ctrl && is_edit_letter(text),
        Key::Named(NamedKey::Backspace | NamedKey::Delete) => true,
        Key::Named(
            NamedKey::ArrowLeft
            | NamedKey::ArrowRight
            | NamedKey::ArrowUp
            | NamedKey::ArrowDown
            | NamedKey::Home
            | NamedKey::End
            | NamedKey::PageUp
            | NamedKey::PageDown,
        ) => ios,
        Key::Named(_) => false,
    }
}

/// Whether Command is held with no other modifier: UIKit's own edit chord.
fn command_alone(mods: Modifiers) -> bool {
    mods.meta && !mods.ctrl && !mods.shift && !mods.alt
}

/// The letters of the clipboard and select-all chords, either case.
fn is_edit_letter(text: &str) -> bool {
    matches!(text, "c" | "x" | "v" | "a" | "C" | "X" | "V" | "A")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`platform_keeps`] with no live composition.
    fn keeps(host: PlatformTextInput, key: &Key, mods: Modifiers) -> bool {
        platform_keeps(host, key, mods, false)
    }

    const ANDROID: PlatformTextInput = PlatformTextInput::Android;
    const IOS: PlatformTextInput = PlatformTextInput::Ios;
    const NONE: PlatformTextInput = PlatformTextInput::None;
    const HOSTS: [PlatformTextInput; 3] = [NONE, ANDROID, IOS];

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

    /// Every combination of the four modifiers.
    fn every_mods() -> impl Iterator<Item = Modifiers> {
        (0u8..16).map(|b| mods(b & 1 != 0, b & 2 != 0, b & 4 != 0, b & 8 != 0))
    }

    const CARET_KEYS: [NamedKey; 8] = [
        NamedKey::ArrowLeft,
        NamedKey::ArrowRight,
        NamedKey::ArrowUp,
        NamedKey::ArrowDown,
        NamedKey::Home,
        NamedKey::End,
        NamedKey::PageUp,
        NamedKey::PageDown,
    ];

    #[test]
    fn no_host_keeps_nothing() {
        for m in every_mods() {
            for key in [ch("a"), ch("c"), ch("1"), named(NamedKey::Backspace)] {
                assert!(!keeps(NONE, &key, m), "{key:?} {m:?}");
            }
            for key in CARET_KEYS {
                assert!(!keeps(NONE, &named(key), m));
            }
            assert!(!keeps(NONE, &named(NamedKey::Delete), m));
        }
    }

    #[test]
    fn mobile_hosts_keep_characters_without_ctrl_or_meta() {
        for host in [ANDROID, IOS] {
            for m in [Modifiers::NONE, Modifiers::SHIFT, Modifiers::ALT] {
                assert!(keeps(host, &ch("q"), m), "{host:?} {m:?}");
                assert!(keeps(host, &ch("é"), m));
            }
            assert!(keeps(host, &ch("q"), mods(true, false, true, false)));
            assert!(!keeps(host, &ch("q"), Modifiers::CTRL));
            assert!(!keeps(host, &ch("q"), Modifiers::META));
            assert!(!keeps(host, &ch("z"), mods(false, true, false, true)));
        }
    }

    #[test]
    fn mobile_hosts_keep_backspace_and_delete_under_any_modifiers() {
        for host in [ANDROID, IOS] {
            for m in every_mods() {
                assert!(keeps(host, &named(NamedKey::Backspace), m));
                assert!(keeps(host, &named(NamedKey::Delete), m));
            }
        }
    }

    #[test]
    fn android_keeps_the_ctrl_edit_chords() {
        for letter in ["c", "x", "v", "a", "C", "X", "V", "A"] {
            assert!(keeps(ANDROID, &ch(letter), Modifiers::CTRL));
            assert!(keeps(ANDROID, &ch(letter), mods(true, true, false, false)));
            assert!(!keeps(ANDROID, &ch(letter), Modifiers::META));
        }
        assert!(!keeps(ANDROID, &ch("z"), Modifiers::CTRL));
        assert!(!keeps(ANDROID, &ch("b"), Modifiers::CTRL));
    }

    #[test]
    fn ios_keeps_the_bare_command_edit_chords() {
        for letter in ["c", "x", "v", "a", "C", "X", "V", "A"] {
            assert!(keeps(IOS, &ch(letter), Modifiers::META));
            assert!(!keeps(IOS, &ch(letter), Modifiers::CTRL));
            assert!(!keeps(IOS, &ch(letter), mods(true, false, false, true)));
            assert!(!keeps(IOS, &ch(letter), mods(false, false, true, true)));
            assert!(!keeps(IOS, &ch(letter), mods(false, true, false, true)));
        }
        assert!(!keeps(IOS, &ch("z"), Modifiers::META));
    }

    #[test]
    fn only_ios_keeps_the_caret_keys() {
        for m in every_mods() {
            for key in CARET_KEYS {
                assert!(keeps(IOS, &named(key), m), "{key:?} {m:?}");
                assert!(!keeps(ANDROID, &named(key), m), "{key:?} {m:?}");
            }
        }
    }

    #[test]
    fn enter_tab_escape_and_the_rest_stay_with_the_field() {
        let others = [
            NamedKey::Enter,
            NamedKey::Tab,
            NamedKey::Escape,
            NamedKey::F1,
            NamedKey::F12,
            NamedKey::Insert,
            NamedKey::Copy,
            NamedKey::Cut,
            NamedKey::Paste,
        ];
        for host in HOSTS {
            for m in every_mods() {
                for key in others {
                    assert!(!keeps(host, &named(key), m), "{host:?} {key:?}");
                }
            }
        }
    }

    #[test]
    fn a_composition_leaves_every_key_on_mobile_hosts_only() {
        let keys = [
            named(NamedKey::Enter),
            named(NamedKey::Escape),
            named(NamedKey::Tab),
            named(NamedKey::ArrowLeft),
            ch("z"),
        ];
        for m in every_mods() {
            for key in &keys {
                assert!(platform_keeps(ANDROID, key, m, true), "{key:?} {m:?}");
                assert!(platform_keeps(IOS, key, m, true), "{key:?} {m:?}");
                assert!(!platform_keeps(NONE, key, m, true), "{key:?} {m:?}");
            }
        }
    }
}
