//! The registered-shortcut set a mobile shell hands its native layer.
//!
//! A shell pulls [`AppTree::shortcut_hints`](crate::AppTree::shortcut_hints)
//! after each paint and feeds it to a [`ShortcutPublisher`], which keeps the
//! last published set, bumps a generation counter only when the published set
//! changed, and holds the serialised snapshot the native side reads when it
//! sees a new generation. The publisher resolves nothing: a `Chord` already
//! carries concrete modifier booleans (`Mod` was resolved at parse time), and
//! this module only maps them to bits.
//!
//! # Snapshot format
//!
//! One UTF-8 string, one entry per line (`\n`-terminated), in declaration
//! order, with five TAB-separated fields:
//!
//! ```text
//! kind \t key \t mods \t label \t group \n
//! ```
//!
//! - `kind`: `c` when `key` is the character the key types (stored lowercased:
//!   `k`, `[`, `,`, `1`, a space is `" "`), `n` when `key` is a named-key token:
//!   `Enter`, `Backspace`, `Delete`, `ArrowLeft`, `ArrowRight`, `ArrowUp`,
//!   `ArrowDown`, `Home`, `End`, `PageUp`, `PageDown`, `Escape`, `Tab`,
//!   `Insert`, `F1`..`F24`.
//! - `mods`: decimal bitmask, [`MOD_CTRL`] = 1, [`MOD_ALT`] = 2,
//!   [`MOD_SHIFT`] = 4, [`MOD_META`] = 8 (Meta is Command on Apple platforms).
//! - `label`, `group`: free text; `group` is empty when the hint has none.
//!
//! Every field is escaped so a field never contains a raw TAB, LF or CR:
//! `\` becomes `\\`, TAB `\t`, LF `\n`, CR `\r`. Quotes and non-ASCII text are
//! written as-is (UTF-8). U+0000 is dropped from every field (key, label and
//! group), so the snapshot never contains a NUL and always crosses as a C
//! string. A decoder splits on `\n`, then on `\t`, then unescapes each field.
//! An empty set is the empty string. Hints whose key has no native token (a
//! character key that is empty once NULs are dropped, and the clipboard keys
//! `Copy`, `Cut`, `Paste`) are skipped. Hold bindings are published like press
//! bindings.
//!
//! Every entry is published; a native side lists only what its platform can
//! show. Android's `KeyboardShortcutInfo` takes a key code or a single `char`,
//! so `F13`..`F24` and a character key that is not exactly one UTF-16 code
//! unit (a surrogate pair, a multi-character cluster) have no Android entry.

use frust_core::{Key, Modifiers, NamedKey, ShortcutHint};

/// Modifier bit: Control.
pub const MOD_CTRL: u32 = 1;
/// Modifier bit: Alt (Option on Apple platforms).
pub const MOD_ALT: u32 = 2;
/// Modifier bit: Shift.
pub const MOD_SHIFT: u32 = 4;
/// Modifier bit: Meta (Command on Apple platforms, Super elsewhere).
pub const MOD_META: u32 = 8;

/// The modifier bitmask of `mods` (see the module docs for the bits).
pub fn modifier_bits(mods: Modifiers) -> u32 {
    let mut bits = 0;
    if mods.ctrl {
        bits |= MOD_CTRL;
    }
    if mods.alt {
        bits |= MOD_ALT;
    }
    if mods.shift {
        bits |= MOD_SHIFT;
    }
    if mods.meta {
        bits |= MOD_META;
    }
    bits
}

/// The native token of a named key, `None` when it has no keyboard key.
fn named_token(key: NamedKey) -> Option<String> {
    let token = match key {
        NamedKey::Enter => "Enter",
        NamedKey::Backspace => "Backspace",
        NamedKey::Delete => "Delete",
        NamedKey::ArrowLeft => "ArrowLeft",
        NamedKey::ArrowRight => "ArrowRight",
        NamedKey::ArrowUp => "ArrowUp",
        NamedKey::ArrowDown => "ArrowDown",
        NamedKey::Home => "Home",
        NamedKey::End => "End",
        NamedKey::PageUp => "PageUp",
        NamedKey::PageDown => "PageDown",
        NamedKey::Escape => "Escape",
        NamedKey::Tab => "Tab",
        NamedKey::Insert => "Insert",
        NamedKey::Copy | NamedKey::Cut | NamedKey::Paste => return None,
        other => return other.function_number().map(|n| format!("F{n}")),
    };
    Some(token.to_string())
}

/// Append `field` escaped (see the module docs); U+0000 is dropped.
fn push_escaped(out: &mut String, field: &str) {
    for ch in field.chars() {
        match ch {
            '\0' => {}
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
}

/// Serialise `hints` in the snapshot format (see the module docs).
pub fn encode_snapshot(hints: &[ShortcutHint]) -> String {
    let mut out = String::new();
    for hint in hints {
        let (kind, key) = match &hint.chord.key {
            Key::Named(named) => match named_token(*named) {
                Some(token) => ('n', token),
                None => continue,
            },
            Key::Character(text) if text.chars().all(|ch| ch == '\0') => continue,
            Key::Character(text) => ('c', text.clone()),
        };
        out.push(kind);
        out.push('\t');
        push_escaped(&mut out, &key);
        out.push('\t');
        out.push_str(&modifier_bits(hint.chord.mods).to_string());
        out.push('\t');
        push_escaped(&mut out, &hint.label);
        out.push('\t');
        push_escaped(&mut out, hint.group.as_deref().unwrap_or(""));
        out.push('\n');
    }
    out
}

/// Keeps the last published shortcut set and a generation that moves only
/// when the published set (chord, label, group, order) changed.
#[derive(Debug, Default)]
pub struct ShortcutPublisher {
    last: Vec<ShortcutHint>,
    snapshot: String,
    generation: u64,
}

impl ShortcutPublisher {
    /// An empty publisher at generation `0`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed the hints pulled after a paint. Returns `true` when the published
    /// set changed (and the generation moved).
    pub fn publish(&mut self, hints: Vec<ShortcutHint>) -> bool {
        if hints == self.last {
            return false;
        }
        let snapshot = encode_snapshot(&hints);
        self.last = hints;
        if snapshot == self.snapshot {
            return false;
        }
        self.snapshot = snapshot;
        self.generation += 1;
        true
    }

    /// The generation of the current snapshot; `0` until a non-empty set is published.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The current snapshot in the documented format.
    pub fn snapshot(&self) -> &str {
        &self.snapshot
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust_core::{Chord, ShortcutScope};

    fn hint(spec: &str, label: &str, group: Option<&str>) -> ShortcutHint {
        ShortcutHint {
            chord: Chord::parse(spec).expect("chord"),
            label: label.to_string(),
            scope: ShortcutScope::AppGlobal,
            group: group.map(str::to_string),
        }
    }

    fn raw(key: Key, mods: Modifiers) -> ShortcutHint {
        ShortcutHint {
            chord: Chord { key, mods },
            label: "x".into(),
            scope: ShortcutScope::AppGlobal,
            group: None,
        }
    }

    #[test]
    fn generation_moves_only_on_change() {
        let mut p = ShortcutPublisher::new();
        assert_eq!(p.generation(), 0);
        assert!(!p.publish(Vec::new()));
        let set = vec![hint("Ctrl+K", "Palette", Some("Nav"))];
        assert!(p.publish(set.clone()));
        assert_eq!(p.generation(), 1);
        assert!(!p.publish(set.clone()));
        assert_eq!(p.generation(), 1);
        assert!(p.publish(vec![hint("Ctrl+K", "Search", Some("Nav"))]));
        assert!(p.publish(vec![hint("Ctrl+K", "Search", None)]));
        assert_eq!(p.generation(), 3);
        let two = vec![hint("Ctrl+A", "A", None), hint("Ctrl+B", "B", None)];
        assert!(p.publish(two));
        let reordered = vec![hint("Ctrl+B", "B", None), hint("Ctrl+A", "A", None)];
        assert!(p.publish(reordered));
        assert_eq!(p.generation(), 5);
        assert!(p.publish(Vec::new()));
        assert_eq!(p.snapshot(), "");
    }

    #[test]
    fn each_modifier_maps_to_its_bit() {
        let m = |ctrl, alt, shift, meta| Modifiers {
            ctrl,
            alt,
            shift,
            meta,
        };
        assert_eq!(modifier_bits(Modifiers::default()), 0);
        assert_eq!(modifier_bits(m(true, false, false, false)), MOD_CTRL);
        assert_eq!(modifier_bits(m(false, true, false, false)), MOD_ALT);
        assert_eq!(modifier_bits(m(false, false, true, false)), MOD_SHIFT);
        assert_eq!(modifier_bits(m(false, false, false, true)), MOD_META);
        assert_eq!(modifier_bits(m(true, true, true, true)), 15);
        assert_eq!((MOD_CTRL, MOD_ALT, MOD_SHIFT, MOD_META), (1, 2, 4, 8));
    }

    #[test]
    fn encodes_characters_and_named_keys() {
        let hints = vec![
            raw(
                Key::Character("k".into()),
                Modifiers {
                    ctrl: true,
                    ..Default::default()
                },
            ),
            raw(
                Key::Named(NamedKey::ArrowLeft),
                Modifiers {
                    alt: true,
                    shift: true,
                    ..Default::default()
                },
            ),
            raw(Key::Named(NamedKey::F5), Modifiers::default()),
            raw(
                Key::Character("[".into()),
                Modifiers {
                    meta: true,
                    ..Default::default()
                },
            ),
        ];
        assert_eq!(
            encode_snapshot(&hints),
            "c\tk\t1\tx\t\nn\tArrowLeft\t6\tx\t\nn\tF5\t0\tx\t\nc\t[\t8\tx\t\n"
        );
    }

    #[test]
    fn escapes_separators_quotes_and_non_ascii() {
        let h = hint(
            "Ctrl+K",
            "a\tb\nc\\d \"q\" caf\u{e9} \u{1f600}",
            Some("G\tr"),
        );
        assert_eq!(
            encode_snapshot(&[h]),
            "c\tk\t1\ta\\tb\\nc\\\\d \"q\" caf\u{e9} \u{1f600}\tG\\tr\n"
        );
        let cr = hint("Ctrl+K", "l1\r", None);
        assert!(encode_snapshot(&[cr]).contains("l1\\r"));
    }

    #[test]
    fn hold_binding_hint_is_published_like_any_other() {
        // `ShortcutHint` carries no hold flag, so a hold binding's hint is an
        // ordinary entry.
        let mut p = ShortcutPublisher::new();
        assert!(p.publish(vec![hint("Shift+Space", "Hold to talk", Some("Voice"))]));
        assert_eq!(p.snapshot(), "c\t \t4\tHold to talk\tVoice\n");
    }

    #[test]
    fn nul_is_dropped_from_every_field() {
        let h = ShortcutHint {
            chord: Chord {
                key: Key::Character("k\0".into()),
                mods: Modifiers {
                    ctrl: true,
                    ..Default::default()
                },
            },
            label: "Pa\0lette".into(),
            scope: ShortcutScope::AppGlobal,
            group: Some("\0Nav\0".into()),
        };
        let snapshot = encode_snapshot(&[h]);
        assert_eq!(snapshot, "c\tk\t1\tPalette\tNav\n");
        assert!(!snapshot.contains('\0'));
        // A key that is nothing but NULs has no native token.
        let nul_key = raw(Key::Character("\0\0".into()), Modifiers::default());
        assert_eq!(encode_snapshot(&[nul_key]), "");
        let mut p = ShortcutPublisher::new();
        assert!(p.publish(vec![hint("Ctrl+K", "a\0b", Some("\0"))]));
        assert_eq!(p.snapshot(), "c\tk\t1\tab\t\n");
    }

    #[test]
    fn key_without_native_token_is_skipped() {
        let hints = vec![
            raw(Key::Named(NamedKey::Copy), Modifiers::default()),
            raw(Key::Named(NamedKey::Paste), Modifiers::default()),
            raw(Key::Character(String::new()), Modifiers::default()),
            raw(Key::Named(NamedKey::Tab), Modifiers::default()),
        ];
        assert_eq!(encode_snapshot(&hints), "n\tTab\t0\tx\t\n");
    }
}
