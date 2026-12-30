//! The drawn keypad of the Add screen, and the rules it edits an amount by.

use frust::{
    Align, Alignment, Component, CrossAxisAlignment, GestureDetector, RwSignal, SizedBox, Update,
    View, column, component, container, row, semantics, text,
};

use crate::data::format::thousands;
use crate::theme;

const KEY_HEIGHT: f64 = 66.0;
/// A key on a screen that has no room for the design's.
const SHORT_KEY_HEIGHT: f64 = 50.0;
/// The most digits before the point: a longer amount does not fit the screen in
/// [`theme::AMOUNT`].
const WHOLE_DIGITS: usize = 6;
/// The most digits after the point.
const CENT_DIGITS: usize = 2;

/// An amount of dollars as it is typed: always at least one digit, a point at
/// most once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Amount(String);

impl Default for Amount {
    fn default() -> Self {
        Self("0".to_string())
    }
}

impl Amount {
    /// The amount after `key`. A key that would break a rule changes nothing.
    ///
    /// * The first digit takes the place of a lone zero.
    /// * There is one point, and at most two digits after it.
    /// * There are at most six digits before it.
    /// * Delete takes the last character away and leaves a zero in the end.
    pub fn press(&self, key: Key) -> Self {
        let mut typed = self.0.clone();
        match key {
            Key::Digit(digit) => {
                let room = match typed.split_once('.') {
                    Some((_, cents)) => cents.len() < CENT_DIGITS,
                    None => typed == "0" || typed.len() < WHOLE_DIGITS,
                };
                if room {
                    if typed == "0" {
                        typed.clear();
                    }
                    typed.push(char::from(b'0' + digit));
                }
            }
            Key::Point => {
                if !typed.contains('.') {
                    typed.push('.');
                }
            }
            Key::Delete => {
                typed.pop();
                if typed.is_empty() {
                    typed.push('0');
                }
            }
        }
        Self(typed)
    }

    /// The amount in dollars.
    pub fn dollars(&self) -> f64 {
        self.0.parse().unwrap_or(0.0)
    }

    /// The amount as the screen writes it, as far as it is typed: `$2,400.5`.
    pub fn label(&self) -> String {
        let (whole, cents) = match self.0.split_once('.') {
            Some((whole, cents)) => (whole, format!(".{cents}")),
            None => (self.0.as_str(), String::new()),
        };
        format!("${}{cents}", thousands(whole.parse().unwrap_or(0)))
    }
}

/// A key of the [`Keypad`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// `0..=9`.
    Digit(u8),
    /// The decimal point.
    Point,
    /// Takes the last character away.
    Delete,
}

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

/// Four rows of three keys, as wide as their place. A tap edits `amount`.
pub struct Keypad {
    /// The amount the keys edit.
    pub amount: RwSignal<Amount>,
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
        let amount = self.amount;
        let height = Self::key_height(self.room);
        Key::ROWS.into_iter().fold(
            column().cross_axis(CrossAxisAlignment::Stretch),
            |rows, keys| {
                rows.child(keys.into_iter().fold(row(), |row, key| {
                    row.flex(
                        1,
                        component(KeyButton {
                            key,
                            height,
                            amount,
                        }),
                    )
                }))
            },
        )
    }
}

struct KeyButton {
    key: Key,
    height: f64,
    amount: RwSignal<Amount>,
}

impl Component for KeyButton {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let (key, amount) = (self.key, self.amount);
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
            .on_tap(move |_: &mut ()| amount.update(|amount| *amount = amount.press(key))),
        )
        .button()
        .label(key.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The amount after typing `keys`, `<` for Delete.
    fn typed(keys: &str) -> Amount {
        keys.chars().fold(Amount::default(), |amount, key| {
            amount.press(match key {
                '.' => Key::Point,
                '<' => Key::Delete,
                digit => Key::Digit(digit as u8 - b'0'),
            })
        })
    }

    fn label(keys: &str) -> String {
        typed(keys).label()
    }

    #[test]
    fn digits_follow_each_other_without_leading_zeros() {
        assert_eq!(label(""), "$0");
        assert_eq!(label("00"), "$0");
        assert_eq!(label("05"), "$5");
        assert_eq!(label("2400"), "$2,400");
        assert_eq!(typed("2400").dollars(), 2_400.0);
    }

    #[test]
    fn there_is_one_point_and_two_digits_after_it() {
        assert_eq!(label("."), "$0.");
        assert_eq!(typed(".").dollars(), 0.0);
        assert_eq!(label(".05"), "$0.05");
        assert_eq!(label("1.."), "$1.");
        assert_eq!(label("1.5.7"), "$1.57");
        assert_eq!(label("1.579"), "$1.57");
        assert_eq!(typed("1.57").dollars(), 1.57);
    }

    #[test]
    fn the_longest_amount_has_six_digits_and_its_cents() {
        assert_eq!(label("1234567"), "$123,456");
        assert_eq!(label("1234567.899"), "$123,456.89");
    }

    #[test]
    fn delete_goes_back_one_key_and_ends_at_zero() {
        assert_eq!(label("12.5<"), "$12.");
        assert_eq!(label("12.5<<"), "$12");
        assert_eq!(label("1<"), "$0");
        assert_eq!(label("1<<<7"), "$7");
        assert_eq!(label("0.<5"), "$5");
    }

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
