//! How the app writes what the models hold: money, percent, dates, and the
//! words of a chart reading, a holding's figure and a quarter.
//!
//! Pure functions and methods. Nothing here reads the repository.

use super::models::{Asset, AssetKind, HoldingFigure, PricePath, Quarter, Range, Tone};

// --- Dates ----------------------------------------------------------------------

/// The day the app takes for today, as year, month and day: a fixed one, so
/// every figure reads the same on every run. The month is 1 for January, as
/// `frust_native_widgets::CivilDate::new` takes it.
pub const TODAY: (i32, u8, u8) = (2026, 12, 29);

const MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
/// The letter under each month's bar of the dividends chart, January first.
pub const MONTH_LETTERS: [&str; 12] = ["J", "F", "M", "A", "M", "J", "J", "A", "S", "O", "N", "D"];

/// The date `days` before [`TODAY`], in the same form.
pub fn days_before_today(mut days: u32) -> (i32, u8, u8) {
    let (mut year, mut month, mut day) = TODAY;
    while days >= u32::from(day) {
        days -= u32::from(day);
        if month == 1 {
            month = 12;
            year -= 1;
        } else {
            month -= 1;
        }
        day = days_in_month(year, month);
    }
    // Less than `day`, so it fits.
    (year, month, day - days as u8)
}

/// A date as the Add sheet writes it: `Dec 29, 2026`. The month is 1 for
/// January.
///
/// # Panics
///
/// When `month` is not `1..=12`.
pub fn date_label(year: i32, month: u8, day: u8) -> String {
    format!("{} {day}, {year}", month_name(month))
}

fn month_name(month: u8) -> &'static str {
    MONTH_NAMES[usize::from(month) - 1]
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The sample market closes at 16:00 after 390 minutes of trading.
const CLOSE_MINUTE: u32 = 16 * 60;
const TRADING_MINUTES: f64 = 390.0;

impl Range {
    /// When sample `index` of a [`PricePath`] was, for a scrubbed chart:
    /// `at 12:45 PM` in a day, `by Jun 29` up to a year, `by Jun 2024` beyond.
    pub fn moment(self, index: usize) -> String {
        let left =
            (PricePath::STEPS - index.min(PricePath::STEPS)) as f64 / PricePath::STEPS as f64;
        match self {
            Range::Day => {
                let minutes = CLOSE_MINUTE - (left * TRADING_MINUTES) as u32;
                let (hour, minute) = (minutes / 60, minutes % 60);
                let half = if hour < 12 { "AM" } else { "PM" };
                let hour = if hour > 12 { hour - 12 } else { hour };
                format!("at {hour}:{minute:02} {half}")
            }
            _ => {
                let (year, month, day) = days_before_today((left * self.days()).round() as u32);
                let name = month_name(month);
                if self == Range::All {
                    format!("by {name} {year}")
                } else {
                    format!("by {name} {day}")
                }
            }
        }
    }
}

// --- Readings -------------------------------------------------------------------

/// One point of a [`PricePath`] in words.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    /// The sample's index.
    pub index: usize,
    /// Its value; [`split_usd`] writes it with small cents.
    pub value: f64,
    /// The change since the range began: `+$114.55 (0.05%)`.
    pub change: String,
    /// The change's tone.
    pub tone: Tone,
    /// When it was: `today`, `at 12:45 PM`, `by Jun 29`.
    pub when: String,
}

impl PricePath {
    /// What the page writes for sample `scrubbed`, or for the end of the range
    /// when nothing is scrubbed.
    pub fn reading(&self, scrubbed: Option<usize>) -> Reading {
        let index = scrubbed.unwrap_or(Self::STEPS).min(Self::STEPS);
        let value = self.values()[index];
        let change = value - self.start();
        Reading {
            index,
            value,
            change: format!(
                "{} ({:.2}%)",
                signed_usd(change),
                (change / self.start() * 100.0).abs()
            ),
            tone: Tone::of(change),
            when: match scrubbed {
                Some(_) => self.range().moment(index),
                None => self.range().period().to_string(),
            },
        }
    }
}

// --- Sentences ------------------------------------------------------------------

impl Asset {
    /// How many shares or coins `amount` dollars buy, with the price, as the
    /// Add sheet writes it: `8.29 shares at $289.42`.
    pub fn units_line(&self, amount: f64) -> String {
        let units = amount / self.price;
        let price = usd(self.price);
        match self.kind {
            AssetKind::Stock => format!("{units:.2} shares at {price}"),
            AssetKind::Coin => format!("{units:.4} {} at {price}", self.ticker),
        }
    }
}

impl Quarter {
    /// The large line: `Beat by $0.05`, or `Not out yet`.
    pub fn headline(&self) -> String {
        match self.actual {
            Some(actual) if actual >= self.expected => {
                format!("Beat by {}", usd(actual - self.expected))
            }
            Some(actual) => format!("Missed by {}", usd(self.expected - actual)),
            None => "Not out yet".to_string(),
        }
    }

    /// The line under it: `Q4 2026, reported Oct 27`.
    pub fn caption(&self) -> String {
        match self.reported {
            Some(date) => format!("{}, reported {date}", self.name),
            None => format!("{}, next report", self.name),
        }
    }
}

impl HoldingFigure {
    /// `asset`'s figure and its tone.
    pub fn of(self, asset: &Asset) -> (String, Tone) {
        self.written(asset.value, asset.cost, asset.day)
    }

    /// The figure of a holding worth `value` that cost `cost` and moved `day`
    /// percent today, and its tone.
    pub fn written(self, value: f64, cost: f64, day: f64) -> (String, Tone) {
        match self {
            HoldingFigure::Today => (signed_percent(day), Tone::of(day)),
            HoldingFigure::Value => (usd(value), Tone::Plain),
            HoldingFigure::TotalGain => (signed_usd(value - cost), Tone::of(value - cost)),
        }
    }
}

// --- Money and percent ----------------------------------------------------------

/// `−` for a negative figure, `+` for any other.
fn sign(amount: f64) -> char {
    if amount < 0.0 { '−' } else { '+' }
}

/// `$1,234.50`; a negative amount reads `−$1,234.50`.
pub fn usd(amount: f64) -> String {
    let (whole, cents) = split_usd(amount);
    whole + &cents
}

/// `+$1,234.50` or `−$1,234.50`.
pub fn signed_usd(amount: f64) -> String {
    format!("{}{}", sign(amount), usd(amount.abs()))
}

/// [`usd`] in two parts, `$1,234` and `.50`, for a figure with small cents.
pub fn split_usd(amount: f64) -> (String, String) {
    let cents = (amount.abs() * 100.0).round() as u64;
    let minus = if amount < 0.0 && cents > 0 { "−" } else { "" };
    (
        format!("{minus}${}", thousands(cents / 100)),
        format!(".{:02}", cents % 100),
    )
}

/// `+2.68%` or `−0.17%`.
pub fn signed_percent(percent: f64) -> String {
    format!("{}{:.2}%", sign(percent), percent.abs())
}

/// A part of a whole, `0.0..=1.0`, in whole percent: `25%`.
pub fn whole_percent(fraction: f64) -> String {
    format!("{:.0}%", fraction * 100.0)
}

/// `1234567` as `1,234,567`.
pub fn thousands(whole: u64) -> String {
    let digits = whole.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_moments_count_back_from_today() {
        assert_eq!(Range::Day.moment(0), "at 9:30 AM");
        assert_eq!(Range::Day.moment(89), "at 3:56 PM");
        assert_eq!(Range::Month.moment(0), "by Nov 29");
        assert_eq!(Range::Month.moment(45), "by Dec 14");
        assert_eq!(Range::Year.moment(0), "by Dec 29");
        assert_eq!(Range::Year.moment(45), "by Jun 29");
        assert_eq!(Range::All.moment(0), "by Dec 2021");
        assert_eq!(Range::All.moment(45), "by Jun 2024");
    }

    #[test]
    fn a_date_is_written_in_full_and_counts_back_over_months_and_years() {
        let label = |days| {
            let (year, month, day) = days_before_today(days);
            date_label(year, month, day)
        };
        assert_eq!(label(0), "Dec 29, 2026");
        assert_eq!(label(28), "Dec 1, 2026");
        assert_eq!(label(29), "Nov 30, 2026");
        assert_eq!(label(363), "Dec 31, 2025");
        // Over the leap day of 2024.
        assert_eq!(label(1_033), "Mar 1, 2024");
        assert_eq!(label(1_034), "Feb 29, 2024");
        for month in 1..=12 {
            assert_eq!(date_label(2026, month, 1).len(), "Jan 1, 2026".len());
        }
    }

    #[test]
    fn today_is_a_date_the_os_date_picker_takes() {
        let (year, month, day) = TODAY;
        let date = frust_native_widgets::CivilDate::new(year, month, day).expect("a real date");
        assert_eq!((date.year(), date.month(), date.day()), (2026, 12, 29));
    }

    #[test]
    fn money_and_percent_are_written_as_the_design_writes_them() {
        assert_eq!(usd(218_294.80), "$218,294.80");
        assert_eq!(usd(0.0), "$0.00");
        assert_eq!(usd(-1_562.8), "−$1,562.80");
        assert_eq!(usd(0.999), "$1.00");
        assert_eq!(usd(1_234_567.5), "$1,234,567.50");
        assert_eq!(signed_usd(12.0), "+$12.00");
        assert_eq!(signed_usd(-12.0), "−$12.00");
        assert_eq!(signed_percent(2.68), "+2.68%");
        assert_eq!(signed_percent(-0.17), "−0.17%");
        assert_eq!(
            split_usd(218_294.80),
            ("$218,294".to_string(), ".80".to_string())
        );
    }
}
