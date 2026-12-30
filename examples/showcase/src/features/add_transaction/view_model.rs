//! The transaction as it is written: the Add page's state, the rules an amount
//! is typed by, and what the views show of both.

use frust::{Get, RwSignal, Set, Update};
use frust_native_widgets::CivilDate;

use crate::data::format::{TODAY, date_label, thousands};
use crate::data::models::{Asset, AssetId};
use crate::data::repository::Repository;

/// What the page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// The form.
    Form,
    /// The list of assets, in the form's place.
    Assets,
    /// The date, in the form's place: only where the OS picker is too high
    /// for a row of the form.
    Date,
}

/// Which way the transaction went, in the order of the control's segments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    /// Bought.
    #[default]
    Bought,
    /// Sold.
    Sold,
}

impl Side {
    /// Both, in the order of the control's segments.
    pub const ALL: [Side; 2] = [Side::Bought, Side::Sold];

    /// The segment's text.
    pub const fn label(self) -> &'static str {
        match self {
            Side::Bought => "Bought",
            Side::Sold => "Sold",
        }
    }
}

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

/// A key of the keypad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// `0..=9`.
    Digit(u8),
    /// The decimal point.
    Point,
    /// Takes the last character away.
    Delete,
}

/// An asset of the list the page chooses from.
#[derive(Clone, Debug, PartialEq)]
pub struct AssetChoice {
    /// The asset.
    pub asset: Asset,
    /// Whether it is the one chosen now.
    pub chosen: bool,
}

/// The Add page's view model: signals, so a copy is the same state. The page
/// keeps it, because the form is torn down while another [`Screen`] shows.
#[derive(Clone, Copy)]
pub struct AddTransactionViewModel {
    repo: Repository,
    /// The amount as it is typed.
    pub amount: RwSignal<Amount>,
    /// Bought or sold.
    pub side: RwSignal<Side>,
    /// The asset, once one is chosen.
    pub asset: RwSignal<Option<AssetId>>,
    /// The day of the transaction.
    pub date: RwSignal<CivilDate>,
    /// What the page shows.
    pub screen: RwSignal<Screen>,
}

impl AddTransactionViewModel {
    /// An empty transaction of today, of `asset` if there is one.
    pub fn new(repo: Repository, asset: Option<AssetId>) -> Self {
        let (year, month, day) = TODAY;
        Self {
            repo,
            amount: RwSignal::new(Amount::default()),
            side: RwSignal::new(Side::default()),
            asset: RwSignal::new(asset),
            date: RwSignal::new(CivilDate::new(year, month, day).expect("TODAY is a date")),
            screen: RwSignal::new(Screen::Form),
        }
    }

    /// Types `key` into the amount.
    pub fn press(&self, key: Key) {
        self.amount.update(|amount| *amount = amount.press(key));
    }

    /// Takes what the OS control asks for: it reports, the app decides.
    pub fn choose_side(&self, segment: usize) {
        if let Some(side) = Side::ALL.get(segment) {
            self.side.set(*side);
        }
    }

    /// Takes the day the OS picker asks for.
    pub fn set_date(&self, date: CivilDate) {
        self.date.set(date);
    }

    /// Shows `screen` in the page.
    pub fn show(&self, screen: Screen) {
        self.screen.set(screen);
    }

    /// Chooses `id` and goes back to the form.
    pub fn choose_asset(&self, id: AssetId) {
        self.asset.set(Some(id));
        self.show(Screen::Form);
    }

    /// Whether there is something to add.
    pub fn is_ready(&self) -> bool {
        self.asset.get().is_some() && self.amount.get().dollars() > 0.0
    }

    /// The amount as the page writes it: `$2,400.5`.
    pub fn amount_label(&self) -> String {
        self.amount.get().label()
    }

    /// How much of the chosen asset the amount is: `8.29 shares at $289.42`.
    pub fn units_line(&self) -> String {
        match self.asset.get() {
            Some(id) => self.repo.asset(id).units_line(self.amount.get().dollars()),
            None => "No asset chosen".to_string(),
        }
    }

    /// The chosen asset's name, or what its row says while none is chosen.
    pub fn asset_name(&self) -> &'static str {
        self.asset
            .get()
            .map_or("Choose", |id| self.repo.asset(id).name)
    }

    /// The day in words: `Dec 29, 2026`.
    pub fn date_label(&self) -> String {
        let date = self.date.get();
        date_label(date.year(), date.month(), date.day())
    }

    /// Every asset, the chosen one marked.
    pub fn choices(&self) -> Vec<AssetChoice> {
        let chosen = self.asset.get();
        self.repo
            .assets()
            .into_iter()
            .map(|asset| AssetChoice {
                chosen: chosen == Some(asset.id),
                asset,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use frust::GetUntracked;

    use super::*;
    use crate::data::mock::MockRepository;

    #[test]
    fn a_transaction_is_ready_with_an_asset_and_an_amount() {
        let vm = AddTransactionViewModel::new(&MockRepository, None);
        assert_eq!(
            (vm.asset_name(), vm.units_line().as_str()),
            ("Choose", "No asset chosen")
        );
        for key in [Key::Digit(2), Key::Digit(4), Key::Digit(0), Key::Digit(0)] {
            vm.press(key);
        }
        assert_eq!(vm.amount_label(), "$2,400");
        assert!(!vm.is_ready());

        vm.show(Screen::Assets);
        vm.choose_asset(AssetId::Larkwyn);
        assert_eq!(vm.screen.get_untracked(), Screen::Form);
        assert!(vm.is_ready());
        assert_eq!(
            (vm.asset_name(), vm.units_line().as_str()),
            ("Larkwyn", "8.29 shares at $289.42")
        );
        let chosen: Vec<bool> = vm.choices().iter().map(|choice| choice.chosen).collect();
        assert_eq!(chosen, AssetId::ALL.map(|id| id == AssetId::Larkwyn));

        assert_eq!(vm.date_label(), "Dec 29, 2026");
        vm.set_date(CivilDate::new(2026, 11, 5).unwrap());
        assert_eq!(vm.date_label(), "Nov 5, 2026");
    }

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
}
