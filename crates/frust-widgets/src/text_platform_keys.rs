//! Which hardware key presses a focused text field leaves to the platform text
//! system behind the tree ([`PlatformTextInput`]), so the platform types, deletes
//! and runs its own edit chords instead of the field doing it a second time.
//!
//! This is the widget layer's single copy of that table; the field declines a
//! press the table names before it edits anything.

use frust_core::{Key, Modifiers, NamedKey, PlatformTextInput};

/// Whether a focused text field on `host` leaves the press `key` + `mods` to the
/// platform text system.
///
/// - [`PlatformTextInput::None`] (desktop, web, tests), and any host this
///   version does not know: never.
/// - Android and iOS: a character with neither Ctrl nor Meta held (Alt
///   included: the platform types the layout's character); Backspace and
///   Delete under any modifiers; the clipboard and select-all chords (Ctrl+C/X/V/A
///   on Android, Command+C/X/V/A with no other modifier on iOS).
/// - iOS only: the arrows, Home, End, PageUp and PageDown under any modifiers,
///   since UIKit moves the caret itself.
///
/// Enter, Tab, Escape, the function keys, Insert and the named Copy/Cut/Paste
/// keys are never the platform's here.
pub(crate) fn platform_keeps(host: PlatformTextInput, key: &Key, mods: Modifiers) -> bool {
    let ios = match host {
        PlatformTextInput::Android => false,
        PlatformTextInput::Ios => true,
        _ => return false,
    };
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

/// Whether the host has a platform text system behind the tree at all.
pub(crate) fn is_mobile_host(host: PlatformTextInput) -> bool {
    matches!(host, PlatformTextInput::Android | PlatformTextInput::Ios)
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
                assert!(!platform_keeps(NONE, &key, m), "{key:?} {m:?}");
            }
            for key in CARET_KEYS {
                assert!(!platform_keeps(NONE, &named(key), m));
            }
            assert!(!platform_keeps(NONE, &named(NamedKey::Delete), m));
        }
    }

    #[test]
    fn mobile_hosts_keep_characters_without_ctrl_or_meta() {
        for host in [ANDROID, IOS] {
            for m in [Modifiers::NONE, Modifiers::SHIFT, Modifiers::ALT] {
                assert!(platform_keeps(host, &ch("q"), m), "{host:?} {m:?}");
                assert!(platform_keeps(host, &ch("é"), m));
            }
            assert!(platform_keeps(
                host,
                &ch("q"),
                mods(true, false, true, false)
            ));
            assert!(!platform_keeps(host, &ch("q"), Modifiers::CTRL));
            assert!(!platform_keeps(host, &ch("q"), Modifiers::META));
            assert!(!platform_keeps(
                host,
                &ch("z"),
                mods(false, true, false, true)
            ));
        }
    }

    #[test]
    fn mobile_hosts_keep_backspace_and_delete_under_any_modifiers() {
        for host in [ANDROID, IOS] {
            for m in every_mods() {
                assert!(platform_keeps(host, &named(NamedKey::Backspace), m));
                assert!(platform_keeps(host, &named(NamedKey::Delete), m));
            }
        }
    }

    #[test]
    fn android_keeps_the_ctrl_edit_chords() {
        for letter in ["c", "x", "v", "a", "C", "X", "V", "A"] {
            assert!(platform_keeps(ANDROID, &ch(letter), Modifiers::CTRL));
            assert!(platform_keeps(
                ANDROID,
                &ch(letter),
                mods(true, true, false, false)
            ));
            assert!(!platform_keeps(ANDROID, &ch(letter), Modifiers::META));
        }
        assert!(!platform_keeps(ANDROID, &ch("z"), Modifiers::CTRL));
        assert!(!platform_keeps(ANDROID, &ch("b"), Modifiers::CTRL));
    }

    #[test]
    fn ios_keeps_the_bare_command_edit_chords() {
        for letter in ["c", "x", "v", "a", "C", "X", "V", "A"] {
            assert!(platform_keeps(IOS, &ch(letter), Modifiers::META));
            assert!(!platform_keeps(IOS, &ch(letter), Modifiers::CTRL));
            assert!(!platform_keeps(
                IOS,
                &ch(letter),
                mods(true, false, false, true)
            ));
            assert!(!platform_keeps(
                IOS,
                &ch(letter),
                mods(false, false, true, true)
            ));
            assert!(!platform_keeps(
                IOS,
                &ch(letter),
                mods(false, true, false, true)
            ));
        }
        assert!(!platform_keeps(IOS, &ch("z"), Modifiers::META));
    }

    #[test]
    fn only_ios_keeps_the_caret_keys() {
        for m in every_mods() {
            for key in CARET_KEYS {
                assert!(platform_keeps(IOS, &named(key), m), "{key:?} {m:?}");
                assert!(!platform_keeps(ANDROID, &named(key), m), "{key:?} {m:?}");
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
                    assert!(!platform_keeps(host, &named(key), m), "{host:?} {key:?}");
                }
            }
        }
    }

    #[test]
    fn mobile_hosts_are_android_and_ios() {
        assert!(!is_mobile_host(NONE));
        assert!(is_mobile_host(ANDROID));
        assert!(is_mobile_host(IOS));
    }
}
