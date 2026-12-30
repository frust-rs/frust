//! The drawn keypad of the Add screen.

use frust::{
    Align, Alignment, Component, CrossAxisAlignment, GestureDetector, SizedBox, View, column,
    component, container, row, semantics, text,
};

use super::view_model::{AddTransactionViewModel, Key};
use crate::theme;

const KEY_HEIGHT: f64 = 66.0;
/// A key on a screen that has no room for the design's.
const SHORT_KEY_HEIGHT: f64 = 50.0;
impl Key {
    const ROWS: [[Key; 3]; 4] = [
        [Key::Digit(1), Key::Digit(2), Key::Digit(3)],
        [Key::Digit(4), Key::Digit(5), Key::Digit(6)],
        [Key::Digit(7), Key::Digit(8), Key::Digit(9)],
        [Key::Point, Key::Digit(0), Key::Delete],
    ];

    /// What stands on the key.
    fn face(self) -> String {
        match self {
            Key::Digit(digit) => digit.to_string(),
            Key::Point => ".".to_string(),
            Key::Delete => "⌫".to_string(),
        }
    }

    /// What a screen reader calls it.
    fn name(self) -> String {
        match self {
            Key::Digit(digit) => digit.to_string(),
            Key::Point => "Point".to_string(),
            Key::Delete => "Delete".to_string(),
        }
    }
}

/// Four rows of three keys, as wide as their place. A tap edits the amount.
pub struct Keypad {
    /// The transaction whose amount the keys edit.
    pub vm: AddTransactionViewModel,
    /// The height the screen has for the keypad.
    pub room: f64,
}

impl Keypad {
    fn key_height(room: f64) -> f64 {
        if room < Self::ROWS * KEY_HEIGHT {
            SHORT_KEY_HEIGHT
        } else {
            KEY_HEIGHT
        }
    }

    /// Whether the keypad is higher than `room` even with its short keys.
    pub fn outgrows(room: f64) -> bool {
        Self::ROWS * Self::key_height(room) > room
    }

    const ROWS: f64 = Key::ROWS.len() as f64;
}

impl Component for Keypad {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let vm = self.vm;
        let height = Self::key_height(self.room);
        Key::ROWS.into_iter().fold(
            column().cross_axis(CrossAxisAlignment::Stretch),
            |rows, keys| {
                rows.child(keys.into_iter().fold(row(), |row, key| {
                    row.flex(1, component(KeyButton { key, height, vm }))
                }))
            },
        )
    }
}

struct KeyButton {
    key: Key,
    height: f64,
    vm: AddTransactionViewModel,
}

impl Component for KeyButton {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let (key, vm) = (self.key, self.vm);
        semantics(
            GestureDetector(
                SizedBox(None, Some(self.height)).child(
                    container(Align(
                        Alignment::CENTER,
                        text(key.face()).style(theme::KEY.style(theme::TEXT)),
                    ))
                    .radius(theme::KEY_RADIUS),
                ),
            )
            .on_tap(move |_: &mut ()| vm.press(key)),
        )
        .button()
        .label(key.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_is_on_the_pad_once() {
        let keys: Vec<Key> = Key::ROWS.into_iter().flatten().collect();
        for digit in 0..=9 {
            let times = keys.iter().filter(|key| **key == Key::Digit(digit)).count();
            assert_eq!(times, 1, "{digit}");
        }
        assert_eq!(keys.len(), 12);
        assert!(keys.contains(&Key::Point) && keys.contains(&Key::Delete));
    }
}
