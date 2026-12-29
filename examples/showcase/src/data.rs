//! The sample portfolio: plain data, the seeded price paths and the pure
//! functions that turn both into the figures and words the screens show.
//!
//! Every company, coin and ticker here is invented, and nothing is fetched:
//! the same inputs always give the same path, on every platform.

use frust::Color;

// --- Assets ---------------------------------------------------------------------

/// One of the seven assets the app knows, in portfolio order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AssetId {
    /// The largest holding, a coin.
    Ferncoin,
    /// A stock.
    Larkwyn,
    /// A stock.
    Nimbrel,
    /// A stock.
    Quillon,
    /// A coin, and the one holding that is down in total.
    Tidemint,
    /// A stock.
    Wagonel,
    /// A stock.
    Morvane,
}

impl AssetId {
    /// Every asset, largest holding first.
    pub const ALL: [AssetId; 7] = [
        AssetId::Ferncoin,
        AssetId::Larkwyn,
        AssetId::Nimbrel,
        AssetId::Quillon,
        AssetId::Tidemint,
        AssetId::Wagonel,
        AssetId::Morvane,
    ];

    /// The asset's figures.
    pub const fn asset(self) -> &'static Asset {
        &ASSETS[self as usize]
    }
}

/// Whether an asset is counted in shares or in coins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetKind {
    /// Has shares and an earnings report.
    Stock,
    /// Has units named by its ticker and no earnings.
    Coin,
}

/// One asset and what the sample portfolio holds of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Asset {
    /// Which asset this is.
    pub id: AssetId,
    /// Stock or coin.
    pub kind: AssetKind,
    /// The invented name.
    pub name: &'static str,
    /// The invented ticker.
    pub ticker: &'static str,
    /// The letter on its disc.
    pub mark: &'static str,
    /// The disc's fill.
    pub disc: Color,
    /// The letter's colour on the disc.
    pub on_disc: Color,
    /// Price of one share or coin.
    pub price: f64,
    /// What the holding is worth.
    pub value: f64,
    /// What was paid for it.
    pub cost: f64,
    /// Today's change in percent.
    pub day: f64,
    /// How much is held, in words.
    pub owned: &'static str,
    /// The company's or the coin's market value, in words.
    pub market_value: &'static str,
    /// The seed of its price paths.
    pub seed: u64,
}

impl Asset {
    /// Value less cost.
    pub fn gain(&self) -> f64 {
        self.value - self.cost
    }

    /// [`Asset::gain`] in percent of the cost.
    pub fn gain_percent(&self) -> f64 {
        self.gain() / self.cost * 100.0
    }

    /// The price change in percent over `range`.
    pub fn change(&self, range: Range) -> f64 {
        let all = self.gain_percent();
        match range {
            Range::Day => self.day,
            Range::Week => self.day * 1.7 + 0.6,
            Range::Month => all * 0.09 - 1.1,
            Range::Year => all * 0.45,
            Range::All => all,
        }
    }

    /// The asset's price path over `range`.
    pub fn path(&self, range: Range) -> PricePath {
        PricePath::new(self.seed, self.price, self.change(range), range)
    }

    /// The small line of a Markets row: today's direction, `27` values.
    pub fn sparkline(&self) -> Vec<f64> {
        sparkline(self.seed, self.day * 1.6)
    }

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

const WHITE: Color = Color::from_rgb8(0xFF, 0xFF, 0xFF);
const BLACK: Color = Color::from_rgb8(0x00, 0x00, 0x00);

/// Indexed by `AssetId as usize`.
static ASSETS: [Asset; 7] = [
    Asset {
        id: AssetId::Ferncoin,
        kind: AssetKind::Coin,
        name: "Ferncoin",
        ticker: "FRNC",
        mark: "F",
        disc: Color::from_rgb8(0xF7, 0x93, 0x1A),
        on_disc: BLACK,
        price: 49_247.83,
        value: 55_482.60,
        cost: 43_036.28,
        day: 2.68,
        owned: "1.1266 FRNC",
        market_value: "$1.46T",
        seed: 11,
    },
    Asset {
        id: AssetId::Larkwyn,
        kind: AssetKind::Stock,
        name: "Larkwyn",
        ticker: "LRKW",
        mark: "L",
        disc: WHITE,
        on_disc: Color::from_rgb8(0x25, 0x63, 0xEB),
        price: 289.42,
        value: 39_650.54,
        cost: 20_128.04,
        day: -0.17,
        owned: "137 shares",
        market_value: "$3.56T",
        seed: 5,
    },
    Asset {
        id: AssetId::Nimbrel,
        kind: AssetKind::Stock,
        name: "Nimbrel",
        ticker: "NMBR",
        mark: "N",
        disc: Color::from_rgb8(0x76, 0xB9, 0x00),
        on_disc: BLACK,
        price: 140.81,
        value: 30_133.34,
        cost: 22_400.0,
        day: 4.36,
        owned: "214 shares",
        market_value: "$3.24T",
        seed: 23,
    },
    Asset {
        id: AssetId::Quillon,
        kind: AssetKind::Stock,
        name: "Quillon",
        ticker: "QLLN",
        mark: "Q",
        disc: WHITE,
        on_disc: BLACK,
        price: 342.43,
        value: 21_573.09,
        cost: 17_900.0,
        day: 0.26,
        owned: "63 shares",
        market_value: "$4.96T",
        seed: 31,
    },
    Asset {
        id: AssetId::Tidemint,
        kind: AssetKind::Coin,
        name: "Tidemint",
        ticker: "TDMT",
        mark: "T",
        disc: Color::from_rgb8(0xE4, 0xE7, 0xF5),
        on_disc: Color::from_rgb8(0x3C, 0x3C, 0x6B),
        price: 1_568.72,
        value: 15_687.20,
        cost: 17_250.0,
        day: 3.13,
        owned: "10 TDMT",
        market_value: "$238.40B",
        seed: 47,
    },
    Asset {
        id: AssetId::Wagonel,
        kind: AssetKind::Stock,
        name: "Wagonel",
        ticker: "WGNL",
        mark: "W",
        disc: Color::from_rgb8(0xFF, 0x8A, 0x1F),
        on_disc: BLACK,
        price: 273.24,
        value: 13_662.00,
        cost: 11_200.0,
        day: 0.15,
        owned: "50 shares",
        market_value: "$2.95T",
        seed: 53,
    },
    Asset {
        id: AssetId::Morvane,
        kind: AssetKind::Stock,
        name: "Morvane",
        ticker: "MRVN",
        mark: "M",
        disc: WHITE,
        on_disc: Color::from_rgb8(0x00, 0x67, 0xB8),
        price: 460.21,
        value: 11_505.25,
        cost: 9_800.0,
        day: 0.28,
        owned: "25 shares",
        market_value: "$3.41T",
        seed: 61,
    },
];

/// The holdings the Portfolio tab shows as one row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmallerHoldings {
    /// How many there are.
    pub count: u32,
    /// What they are worth together.
    pub value: f64,
    /// What was paid for them.
    pub cost: f64,
    /// Their change today in percent.
    pub day: f64,
}

/// The one "Smaller holdings" row.
pub const SMALLER_HOLDINGS: SmallerHoldings = SmallerHoldings {
    count: 12,
    value: 30_600.78,
    cost: 30_285.68,
    day: 0.3,
};

/// What the whole portfolio is worth.
pub const PORTFOLIO_VALUE: f64 = 218_294.80;
/// What was paid for the whole portfolio.
pub const PORTFOLIO_COST: f64 = 172_000.0;
/// The seed of the portfolio's own paths.
const PORTFOLIO_SEED: u64 = 8;

/// The portfolio's change in percent over `range`.
pub fn portfolio_change(range: Range) -> f64 {
    match range {
        Range::Day => {
            let gain = day_gain();
            gain / (PORTFOLIO_VALUE - gain) * 100.0
        }
        Range::Week => 3.12,
        Range::Month => -1.24,
        Range::Year => 6.79,
        Range::All => (PORTFOLIO_VALUE - PORTFOLIO_COST) / PORTFOLIO_COST * 100.0,
    }
}

/// The portfolio's value over `range`.
pub fn portfolio_path(range: Range) -> PricePath {
    PricePath::new(
        PORTFOLIO_SEED,
        PORTFOLIO_VALUE,
        portfolio_change(range),
        range,
    )
}

/// What the holdings gained today, in dollars.
fn day_gain() -> f64 {
    let gained = |value: f64, day: f64| value - value / (1.0 + day / 100.0);
    ASSETS
        .iter()
        .map(|asset| gained(asset.value, asset.day))
        .sum::<f64>()
        + gained(SMALLER_HOLDINGS.value, SMALLER_HOLDINGS.day)
}

/// What the figure column of the Portfolio list shows; a tap on its header
/// moves to the [`next`](HoldingFigure::next).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HoldingFigure {
    /// Today's change in percent.
    #[default]
    Today,
    /// The holding's value.
    Value,
    /// Value less cost.
    TotalGain,
}

impl HoldingFigure {
    /// The column header's text.
    pub const fn label(self) -> &'static str {
        match self {
            HoldingFigure::Today => "Today",
            HoldingFigure::Value => "Value",
            HoldingFigure::TotalGain => "Total gain",
        }
    }

    /// The figure after this one, back to the first after the last.
    pub const fn next(self) -> Self {
        match self {
            HoldingFigure::Today => HoldingFigure::Value,
            HoldingFigure::Value => HoldingFigure::TotalGain,
            HoldingFigure::TotalGain => HoldingFigure::Today,
        }
    }

    /// `asset`'s figure and its tone.
    pub fn of(self, asset: &Asset) -> (String, Tone) {
        self.write(asset.value, asset.cost, asset.day)
    }

    /// The "Smaller holdings" row's figure and its tone.
    pub fn of_smaller(self) -> (String, Tone) {
        let rest = SMALLER_HOLDINGS;
        self.write(rest.value, rest.cost, rest.day)
    }

    fn write(self, value: f64, cost: f64, day: f64) -> (String, Tone) {
        match self {
            HoldingFigure::Today => (signed_percent(day), Tone::of(day)),
            HoldingFigure::Value => (usd(value), Tone::Plain),
            HoldingFigure::TotalGain => (signed_usd(value - cost), Tone::of(value - cost)),
        }
    }
}

// --- Price paths ----------------------------------------------------------------

/// The time a chart covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Range {
    /// One trading day.
    #[default]
    Day,
    /// Seven days.
    Week,
    /// Thirty days.
    Month,
    /// 365 days.
    Year,
    /// Five years.
    All,
}

impl Range {
    /// Every range, in button order.
    pub const ALL: [Range; 5] = [
        Range::Day,
        Range::Week,
        Range::Month,
        Range::Year,
        Range::All,
    ];

    /// The range button's text.
    pub const fn label(self) -> &'static str {
        match self {
            Range::Day => "1D",
            Range::Week => "1W",
            Range::Month => "1M",
            Range::Year => "1Y",
            Range::All => "All",
        }
    }

    /// The words after a change over the whole range: `today`, `past week`.
    pub const fn period(self) -> &'static str {
        match self {
            Range::Day => "today",
            Range::Week => "past week",
            Range::Month => "past month",
            Range::Year => "past year",
            Range::All => "all time",
        }
    }

    const fn days(self) -> f64 {
        match self {
            Range::Day => 1.0,
            Range::Week => 7.0,
            Range::Month => 30.0,
            Range::Year => 365.0,
            Range::All => 1826.0,
        }
    }

    /// How rough the path is, as a fraction of the price.
    const fn roughness(self) -> f64 {
        match self {
            Range::Day => 0.006,
            Range::Week => 0.016,
            Range::Month => 0.03,
            Range::Year => 0.05,
            Range::All => 0.09,
        }
    }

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

/// The sample market closes at 16:00 after 390 minutes of trading.
const CLOSE_MINUTE: u32 = 16 * 60;
const TRADING_MINUTES: f64 = 390.0;

/// The sample's "today", as year, month and day. The month is 1 for January, as
/// `frust_native_widgets::CivilDate::new` takes it.
pub const TODAY: (i32, u8, u8) = (2026, 12, 29);

const MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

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

/// A price or a value over one [`Range`], evenly spaced and ending exactly on
/// today's figure.
#[derive(Clone, Debug, PartialEq)]
pub struct PricePath {
    range: Range,
    values: Vec<f64>,
}

impl PricePath {
    /// Steps along a path; it has one value more.
    pub const STEPS: usize = 90;

    fn new(seed: u64, now: f64, change: f64, range: Range) -> Self {
        let start = now / (1.0 + change / 100.0);
        Self {
            range,
            values: walk(
                seed,
                Self::STEPS,
                start,
                now,
                range.roughness(),
                range as u64,
            ),
        }
    }

    /// The values, first to last.
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// The value the range began with: the chart's dashed base line.
    pub fn start(&self) -> f64 {
        self.values[0]
    }

    /// What the page writes for sample `scrubbed`, or for the end of the range
    /// when nothing is scrubbed.
    pub fn reading(&self, scrubbed: Option<usize>) -> Reading {
        let index = scrubbed.unwrap_or(Self::STEPS).min(Self::STEPS);
        let value = self.values[index];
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
                Some(_) => self.range.moment(index),
                None => self.range.period().to_string(),
            },
        }
    }
}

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

/// How much of the whole move has happened (0 at the start, 1 now) at even
/// steps: flat stretches, pullbacks and sudden moves, not a straight climb.
const SHAPES: [[f64; 21]; 4] = [
    [
        0.0, 0.22, 0.10, -0.24, -0.12, -0.20, 0.34, 0.52, 0.44, 0.50, 0.40, 0.08, 0.26, 0.74, 0.92,
        0.80, 0.86, 1.14, 1.06, 0.84, 1.0,
    ],
    [
        0.0, -0.14, 0.12, 0.30, 0.24, 0.28, 0.02, -0.18, 0.06, 0.12, 0.60, 0.78, 0.70, 0.74, 0.46,
        0.38, 0.62, 0.66, 1.10, 0.90, 1.0,
    ],
    [
        0.0, 0.34, 0.46, 0.38, 0.42, 0.36, 0.64, 0.30, 0.14, 0.22, 0.18, 0.50, 0.88, 1.12, 1.02,
        1.08, 0.72, 0.60, 0.82, 0.88, 1.0,
    ],
    [
        0.0, -0.10, -0.32, -0.26, -0.30, 0.04, 0.20, 0.12, 0.48, 0.42, 0.46, 0.76, 0.56, 0.28,
        0.36, 0.68, 0.64, 0.70, 0.96, 1.12, 1.0,
    ],
];

/// A repeatable random sequence (the Lehmer generator), in `-0.5..0.5`.
struct Lehmer(u64);

impl Lehmer {
    const MODULUS: u64 = 2_147_483_647;

    fn new(seed: u64) -> Self {
        let mut random = Self(seed * 9301 + 49_297);
        for _ in 0..5 {
            random.next();
        }
        random
    }

    fn next(&mut self) -> f64 {
        self.0 = self.0 * 16_807 % Self::MODULUS;
        self.0 as f64 / Self::MODULUS as f64 - 0.5
    }
}

/// `steps + 1` values from `from` to `to`, along one of [`SHAPES`] with small
/// seeded moves on top. `variant` gives one seed a different path per range.
fn walk(seed: u64, steps: usize, from: f64, to: f64, roughness: f64, variant: u64) -> Vec<f64> {
    let mut random = Lehmer::new(seed + variant * 97);
    let shape = &SHAPES[((seed / 4 + seed + variant) % SHAPES.len() as u64) as usize];
    let mut noise = vec![0.0];
    let mut calm = 1.0;
    for step in 1..=steps {
        if random.next() > 0.32 {
            calm = 0.5 + (random.next() + 0.5) * 1.3;
        }
        noise.push(noise[step - 1] * 0.86 + random.next() * calm);
    }
    let last = noise[steps];
    noise
        .iter()
        .enumerate()
        .map(|(step, wobble)| {
            let along = step as f64 / steps as f64;
            let at = along * (shape.len() - 1) as f64;
            let left = (at as usize).min(shape.len() - 2);
            let t = at - left as f64;
            let level = shape[left] + (shape[left + 1] - shape[left]) * t * t * (3.0 - 2.0 * t);
            from + (to - from) * level
                + (wobble - last * along) * (roughness * to * 0.10 + (to - from).abs() * 0.075)
        })
        .collect()
}

/// A 27-value line that ends `rise` percent above where it began.
fn sparkline(seed: u64, rise: f64) -> Vec<f64> {
    walk(seed, 26, 100.0, 100.0 + rise, 0.012, 0)
}

// --- Insights -------------------------------------------------------------------

/// One arc of the allocation donut and its pill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slice {
    /// The pill's text.
    pub label: &'static str,
    /// The name under the share when it is selected.
    pub name: &'static str,
    /// What it is worth.
    pub value: f64,
    /// The arc's colour.
    pub color: Color,
}

impl Slice {
    /// Its part of the portfolio, `0.0..=1.0`.
    pub fn fraction(&self) -> f64 {
        self.value / PORTFOLIO_VALUE
    }

    /// Its part of the portfolio in whole percent: `25%`.
    pub fn share(&self) -> String {
        format!("{:.0}%", self.fraction() * 100.0)
    }
}

/// The allocation, largest first, everything else last. Sums to
/// [`PORTFOLIO_VALUE`].
pub const ALLOCATION: [Slice; 5] = [
    Slice {
        label: "FRNC",
        name: "Ferncoin",
        value: 55_482.60,
        color: Color::from_rgb8(0x2F, 0x6B, 0xFF),
    },
    Slice {
        label: "LRKW",
        name: "Larkwyn",
        value: 39_650.54,
        color: Color::from_rgb8(0xFF, 0x6A, 0x1A),
    },
    Slice {
        label: "NMBR",
        name: "Nimbrel",
        value: 30_133.34,
        color: Color::from_rgb8(0x1F, 0xA8, 0x4F),
    },
    Slice {
        label: "QLLN",
        name: "Quillon",
        value: 21_573.09,
        color: Color::from_rgb8(0xF2, 0xB9, 0x0F),
    },
    Slice {
        label: "Other",
        name: "15 others",
        value: 71_455.23,
        color: Color::from_rgb8(0x8E, 0x8E, 0x93),
    },
];

/// Dividends paid in each month of the year, January first, in dollars.
pub const DIVIDENDS: [f64; 12] = [
    28.0, 6.0, 66.0, 16.0, 262.0, 84.0, 30.0, 22.0, 66.0, 30.0, 22.0, 43.6,
];
/// The letter under each bar of [`DIVIDENDS`].
pub const MONTH_LETTERS: [&str; 12] = ["J", "F", "M", "A", "M", "J", "J", "A", "S", "O", "N", "D"];

/// Which disclosure row of the Insights tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InsightId {
    /// Opens the twelve [`DIVIDENDS`] bars, not a sentence.
    Dividends,
    /// Profit since the first purchase.
    TotalProfit,
    /// This year against the index.
    AgainstIndex,
    /// The largest fall from a high.
    BiggestDrop,
}

/// One disclosure row of the Insights tab.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Insight {
    /// Which row.
    pub id: InsightId,
    /// The row's label.
    pub title: &'static str,
    /// The row's figure.
    pub figure: &'static str,
    /// The figure's tone.
    pub tone: Tone,
    /// The sentence under it when open; empty for [`InsightId::Dividends`].
    pub detail: &'static str,
}

/// The four disclosure rows, top to bottom.
pub const INSIGHTS: [Insight; 4] = [
    Insight {
        id: InsightId::Dividends,
        title: "Dividends",
        figure: "$675.60",
        tone: Tone::Plain,
        detail: "",
    },
    Insight {
        id: InsightId::TotalProfit,
        title: "Total profit",
        figure: "+$46,294.80",
        tone: Tone::Gain,
        detail: "Ferncoin and Larkwyn made about two thirds of it.",
    },
    Insight {
        id: InsightId::AgainstIndex,
        title: "Against the index",
        figure: "2.76% behind",
        tone: Tone::Loss,
        detail: "You are up 6.79% this year. The large-cap index is up 9.55%.",
    },
    Insight {
        id: InsightId::BiggestDrop,
        title: "Biggest drop",
        figure: "−13.90%",
        tone: Tone::Loss,
        detail: "Your portfolio fell $19,499.33 before it recovered.",
    },
];

// --- Markets --------------------------------------------------------------------

/// The market status line.
pub const MARKET_STATUS: &str = "Opens in 1 hr 19 min";
/// What the search shows when no asset matches.
pub const NO_MATCH: &str = "Nothing matches. Try a company, a coin or a ticker like QLLN.";

/// One of the three index cards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Index {
    /// A generic name, short enough for one line of a card.
    pub name: &'static str,
    /// Today's change in percent.
    pub day: f64,
    /// The seed of its line.
    seed: u64,
}

impl Index {
    /// The card's line, `27` values.
    pub fn sparkline(&self) -> Vec<f64> {
        sparkline(self.seed, self.day * 2.5)
    }
}

/// The index cards, left to right.
pub const INDICES: [Index; 3] = [
    Index {
        name: "Large cap",
        day: 0.82,
        seed: 3,
    },
    Index {
        name: "Tech",
        day: 1.22,
        seed: 8,
    },
    Index {
        name: "Industrials",
        day: 0.65,
        seed: 14,
    },
];

/// A list of the Markets tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MarketList {
    /// The starred assets.
    Watchlist,
    /// The stocks.
    #[default]
    Stocks,
    /// The coins.
    Crypto,
}

impl MarketList {
    /// Every list, in button order.
    pub const ALL: [MarketList; 3] = [
        MarketList::Watchlist,
        MarketList::Stocks,
        MarketList::Crypto,
    ];

    /// The button's text.
    pub const fn label(self) -> &'static str {
        match self {
            MarketList::Watchlist => "Watchlist",
            MarketList::Stocks => "Stocks",
            MarketList::Crypto => "Crypto",
        }
    }

    /// The list's rows, top to bottom.
    pub const fn assets(self) -> &'static [AssetId] {
        match self {
            MarketList::Watchlist => &[
                AssetId::Larkwyn,
                AssetId::Nimbrel,
                AssetId::Tidemint,
                AssetId::Wagonel,
            ],
            MarketList::Stocks => &[
                AssetId::Quillon,
                AssetId::Larkwyn,
                AssetId::Morvane,
                AssetId::Nimbrel,
                AssetId::Wagonel,
            ],
            MarketList::Crypto => &[AssetId::Ferncoin, AssetId::Tidemint],
        }
    }
}

/// The assets whose name or ticker contains `query`, whatever its case, in
/// portfolio order. A blank query finds nothing: the page then shows a
/// [`MarketList`].
pub fn search(query: &str) -> Vec<AssetId> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    AssetId::ALL
        .into_iter()
        .filter(|id| {
            let asset = id.asset();
            format!("{} {}", asset.name, asset.ticker)
                .to_lowercase()
                .contains(&query)
        })
        .collect()
}

// --- Earnings and rating ----------------------------------------------------------

/// Earnings per share in one quarter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quarter {
    /// The column's text.
    pub label: &'static str,
    /// The quarter in full.
    pub name: &'static str,
    /// The report's date; `None` for the next report.
    pub reported: Option<&'static str>,
    /// What was expected.
    pub expected: f64,
    /// What was reported; `None` for the next report.
    pub actual: Option<f64>,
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

    /// The tone of [`Quarter::headline`].
    pub fn tone(&self) -> Tone {
        self.actual
            .map_or(Tone::Plain, |actual| Tone::of(actual - self.expected))
    }

    /// The line under it: `Q4 2026, reported Oct 27`.
    pub fn caption(&self) -> String {
        match self.reported {
            Some(date) => format!("{}, reported {date}", self.name),
            None => format!("{}, next report", self.name),
        }
    }
}

/// What was expected of the first quarter: a price in dollars, not pi.
#[allow(clippy::approx_constant)]
const FIRST_QUARTER_EXPECTED: f64 = 3.14;

/// The five quarters of the earnings chart; every stock shares them. The last
/// reported one is [`LATEST_QUARTER`].
pub const EARNINGS: [Quarter; 5] = [
    Quarter {
        label: "Q1",
        name: "Q1 2026",
        reported: Some("Jan 29"),
        expected: FIRST_QUARTER_EXPECTED,
        actual: Some(3.17),
    },
    Quarter {
        label: "Q2",
        name: "Q2 2026",
        reported: Some("Apr 28"),
        expected: 3.10,
        actual: Some(3.31),
    },
    Quarter {
        label: "Q3",
        name: "Q3 2026",
        reported: Some("Jul 28"),
        expected: 3.23,
        actual: Some(3.32),
    },
    Quarter {
        label: "Q4",
        name: "Q4 2026",
        reported: Some("Oct 27"),
        expected: 3.43,
        actual: Some(3.48),
    },
    Quarter {
        label: "Next",
        name: "Q1 2027",
        reported: None,
        expected: 3.64,
        actual: None,
    },
];
/// The index in [`EARNINGS`] of the last reported quarter.
pub const LATEST_QUARTER: usize = 3;

/// The rating row's figure; every stock shares it.
pub const RATING: &str = "Buy, 74 of 100";
/// The three parts of [`RATING`], each out of 100.
pub const RATING_PARTS: [(&str, u32); 3] = [("Business", 97), ("Growth", 92), ("Health", 81)];

// --- Words ----------------------------------------------------------------------

/// How a figure is coloured (`theme::tone_color`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Neither: a plain amount.
    Plain,
    /// Up, or unchanged.
    Gain,
    /// Down.
    Loss,
}

impl Tone {
    /// [`Tone::Loss`] below zero, else [`Tone::Gain`].
    pub fn of(change: f64) -> Self {
        if change < 0.0 { Tone::Loss } else { Tone::Gain }
    }
}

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

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.005
    }

    #[test]
    fn each_id_names_its_own_asset() {
        for id in AssetId::ALL {
            assert_eq!(id.asset().id, id);
        }
    }

    #[test]
    fn the_holdings_sum_to_the_portfolio() {
        let value: f64 = ASSETS.iter().map(|a| a.value).sum();
        let cost: f64 = ASSETS.iter().map(|a| a.cost).sum();
        assert!(close(value + SMALLER_HOLDINGS.value, PORTFOLIO_VALUE));
        assert!(close(cost + SMALLER_HOLDINGS.cost, PORTFOLIO_COST));
    }

    #[test]
    fn a_holding_is_its_units_times_its_price() {
        for asset in &ASSETS {
            let units: f64 = asset.owned.split(' ').next().unwrap().parse().unwrap();
            // The coin's units are rounded to four places.
            assert!(
                (units * asset.price - asset.value).abs() < 1.0,
                "{}",
                asset.name
            );
        }
    }

    #[test]
    fn the_insight_figures_agree_with_the_data() {
        let allocation: f64 = ALLOCATION.iter().map(|slice| slice.value).sum();
        assert!(close(allocation, PORTFOLIO_VALUE));
        for (slice, id) in ALLOCATION.iter().zip(AssetId::ALL).take(4) {
            assert_eq!(slice.label, id.asset().ticker);
            assert_eq!(slice.name, id.asset().name);
            assert!(close(slice.value, id.asset().value));
        }
        assert_eq!(ALLOCATION[0].share(), "25%");
        assert_eq!(usd(DIVIDENDS.iter().sum()), INSIGHTS[0].figure);
        assert_eq!(
            signed_usd(PORTFOLIO_VALUE - PORTFOLIO_COST),
            INSIGHTS[1].figure
        );
    }

    #[test]
    fn a_path_is_repeatable_and_ends_on_todays_figure() {
        for range in Range::ALL {
            let path = portfolio_path(range);
            assert_eq!(path, portfolio_path(range));
            assert_eq!(path.values().len(), PricePath::STEPS + 1);
            assert!((path.values()[PricePath::STEPS] - PORTFOLIO_VALUE).abs() < 1e-6);
            let start = PORTFOLIO_VALUE / (1.0 + portfolio_change(range) / 100.0);
            assert!((path.start() - start).abs() < 1e-6);
        }
        assert_ne!(portfolio_path(Range::Day), portfolio_path(Range::Week));
    }

    /// Fixed values, so a change to the generator cannot pass unseen.
    #[test]
    fn a_path_keeps_its_known_values() {
        let samples = |path: PricePath| [0, 17, 45, 72, 90].map(|i| path.values()[i]);
        let expect = |actual: [f64; 5], expected: [f64; 5]| {
            for (a, e) in actual.iter().zip(expected) {
                assert!((a - e).abs() < 1e-5, "{a} is not {e}");
            }
        };
        expect(
            samples(PricePath::new(8, 218_294.80, 1.0, Range::Day)),
            [
                216_133.465347,
                216_964.698791,
                216_248.010965,
                217_421.924776,
                218_294.80,
            ],
        );
        expect(
            samples(PricePath::new(61, 460.21, -2.0, Range::Month)),
            [469.602041, 464.142151, 467.710895, 460.161633, 460.21],
        );
        let line = AssetId::Nimbrel.asset().sparkline();
        assert_eq!(line.len(), 27);
        assert!((line[13] - 103.064144919507).abs() < 1e-9);
    }

    #[test]
    fn a_reading_names_its_change_and_its_moment() {
        let path = PricePath::new(8, 218_294.80, 1.0, Range::Day);
        let now = path.reading(None);
        assert_eq!(now.change, "+$2,161.33 (1.00%)");
        assert_eq!((now.when.as_str(), now.tone), ("today", Tone::Gain));
        let noon = path.reading(Some(45));
        assert_eq!(noon.change, "+$114.55 (0.05%)");
        assert_eq!(noon.when, "at 12:45 PM");
    }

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

    #[test]
    fn a_figure_column_cycles_and_colours_its_figures() {
        let coin = AssetId::Tidemint.asset();
        let today = HoldingFigure::default();
        assert_eq!(today.of(coin), ("+3.13%".to_string(), Tone::Gain));
        assert_eq!(
            today.next().of(coin),
            ("$15,687.20".to_string(), Tone::Plain)
        );
        assert_eq!(
            today.next().next().of(coin),
            ("−$1,562.80".to_string(), Tone::Loss)
        );
        assert_eq!(today.next().next().next(), today);
        assert_eq!(today.of_smaller().0, "+0.30%");
    }

    #[test]
    fn search_matches_names_and_tickers() {
        assert_eq!(search("coin"), [AssetId::Ferncoin]);
        assert_eq!(search(" qlln "), [AssetId::Quillon]);
        assert_eq!(search("zzz"), []);
        assert_eq!(search("  "), []);
    }

    #[test]
    fn units_and_quarters_read_as_sentences() {
        assert_eq!(
            AssetId::Larkwyn.asset().units_line(2_400.0),
            "8.29 shares at $289.42"
        );
        assert_eq!(
            AssetId::Ferncoin.asset().units_line(2_400.0),
            "0.0487 FRNC at $49,247.83"
        );
        let beats = EARNINGS.map(|quarter| quarter.headline());
        assert_eq!(
            beats,
            [
                "Beat by $0.03",
                "Beat by $0.21",
                "Beat by $0.09",
                "Beat by $0.05",
                "Not out yet"
            ]
        );
        let missed = Quarter {
            actual: Some(3.0),
            ..EARNINGS[0]
        };
        assert_eq!(missed.headline(), "Missed by $0.14");
        assert_eq!(
            [&EARNINGS[0], &missed, &EARNINGS[4]].map(Quarter::tone),
            [Tone::Gain, Tone::Loss, Tone::Plain]
        );
        assert_eq!(usd(EARNINGS[0].expected), "$3.14");
        let latest = EARNINGS[LATEST_QUARTER];
        assert_eq!(latest.caption(), "Q4 2026, reported Oct 27");
        assert_eq!(EARNINGS[4].caption(), "Q1 2027, next report");
    }
}
