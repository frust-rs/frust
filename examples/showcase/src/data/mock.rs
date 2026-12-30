//! The sample portfolio: the tables, the seeded generator that draws a price
//! path for them, and [`MockRepository`], which answers from both.
//!
//! Every company, coin and ticker here is invented, and nothing is fetched:
//! the same inputs always give the same path, on every platform.
//!
//! The tables and the lookups on them are public so that a test can say what a
//! screen should show. The app itself asks the repository.

use frust::Color;

use super::format::whole_percent;
use super::models::{
    Asset, AssetId, AssetKind, HoldingFigure, Index, Insight, InsightId, MarketList, PricePath,
    Quarter, Range, Rating, Slice, SmallerHoldings, Tone,
};
use super::repository::PortfolioRepository;

// --- The repository -------------------------------------------------------------

/// The sample data as the app's repository.
pub struct MockRepository;

impl PortfolioRepository for MockRepository {
    fn assets(&self) -> Vec<Asset> {
        ASSETS.to_vec()
    }

    fn asset(&self, id: AssetId) -> Asset {
        *id.asset()
    }

    fn price_path(&self, id: AssetId, range: Range) -> PricePath {
        id.asset().path(range)
    }

    fn sparkline(&self, id: AssetId) -> Vec<f64> {
        id.asset().sparkline()
    }

    fn smaller_holdings(&self) -> SmallerHoldings {
        SMALLER_HOLDINGS
    }

    fn portfolio_path(&self, range: Range) -> PricePath {
        portfolio_path(range)
    }

    fn allocation(&self) -> Vec<Slice> {
        ALLOCATION.to_vec()
    }

    fn dividends(&self) -> Vec<f64> {
        DIVIDENDS.to_vec()
    }

    fn insights(&self) -> Vec<Insight> {
        INSIGHTS.to_vec()
    }

    fn market_status(&self) -> &'static str {
        MARKET_STATUS
    }

    fn indices(&self) -> Vec<Index> {
        INDICES.to_vec()
    }

    fn index_line(&self, index: &Index) -> Vec<f64> {
        index.sparkline()
    }

    fn market_list(&self, list: MarketList) -> Vec<AssetId> {
        list.assets().to_vec()
    }

    fn search(&self, query: &str) -> Vec<AssetId> {
        search(query)
    }

    fn earnings(&self, _id: AssetId) -> Vec<Quarter> {
        EARNINGS.to_vec()
    }

    fn latest_quarter(&self, _id: AssetId) -> usize {
        LATEST_QUARTER
    }

    fn rating(&self, _id: AssetId) -> Rating {
        Rating {
            summary: RATING,
            parts: RATING_PARTS,
        }
    }
}

// --- Assets ---------------------------------------------------------------------

impl AssetId {
    /// The asset's figures.
    pub const fn asset(self) -> &'static Asset {
        &ASSETS[self as usize]
    }
}

impl Asset {
    /// The asset's price path over `range`.
    pub fn path(&self, range: Range) -> PricePath {
        PricePath::new(self.seed, self.price, self.change(range), range)
    }

    /// The small line of a Markets row: today's direction, `27` values.
    pub fn sparkline(&self) -> Vec<f64> {
        sparkline(self.seed, self.day * 1.6)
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

impl HoldingFigure {
    /// The figure of the sample's "Smaller holdings" row, and its tone.
    pub fn of_smaller(self) -> (String, Tone) {
        let rest = SMALLER_HOLDINGS;
        self.written(rest.value, rest.cost, rest.day)
    }
}

// --- Price paths ----------------------------------------------------------------

impl PricePath {
    /// A path that ends on `now` after a `change` in percent over `range`.
    fn new(seed: u64, now: f64, change: f64, range: Range) -> Self {
        let start = now / (1.0 + change / 100.0);
        Self::from_values(
            range,
            walk(
                seed,
                Self::STEPS,
                start,
                now,
                range.roughness(),
                range as u64,
            ),
        )
    }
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

impl Slice {
    /// Its part of the portfolio, `0.0..=1.0`.
    pub fn fraction(&self) -> f64 {
        self.value / PORTFOLIO_VALUE
    }

    /// Its part of the portfolio in whole percent: `25%`.
    pub fn share(&self) -> String {
        whole_percent(self.fraction())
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

impl MarketList {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::format::{signed_usd, usd};

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.005
    }

    #[test]
    fn the_repository_answers_from_the_tables() {
        let repo = MockRepository;
        assert_eq!(repo.assets(), ASSETS);
        for id in AssetId::ALL {
            assert_eq!(repo.asset(id), *id.asset());
            assert_eq!(repo.sparkline(id), id.asset().sparkline());
        }
        let larkwyn = AssetId::Larkwyn;
        assert_eq!(
            repo.price_path(larkwyn, Range::Year),
            larkwyn.asset().path(Range::Year)
        );
        assert_eq!(
            repo.portfolio_path(Range::Week),
            portfolio_path(Range::Week)
        );
        for list in MarketList::ALL {
            assert_eq!(repo.market_list(list), list.assets());
        }
        assert_eq!(repo.search("qlln"), [AssetId::Quillon]);
        assert_eq!(repo.dividends(), DIVIDENDS);
        let latest = repo.latest_quarter(larkwyn);
        assert_eq!(repo.earnings(larkwyn)[latest], EARNINGS[LATEST_QUARTER]);
        assert_eq!(repo.rating(larkwyn).parts, RATING_PARTS);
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
