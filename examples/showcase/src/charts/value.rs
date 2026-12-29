//! The value-over-time chart of the Portfolio tab and the asset sheet.

use frust::{Component, GetUntracked, RwSignal, Set, View};
use frust_charts::{ScrubSample, Series, SeriesStyle, YDomain, time_series};

use crate::data::PricePath;
use crate::theme;

/// The chart's height on the Portfolio tab.
pub const PORTFOLIO_HEIGHT: f64 = 190.0;
/// The chart's height in the asset sheet.
pub const ASSET_HEIGHT: f64 = 200.0;

/// A price path as a line, as wide as it is allowed to be and `height` high.
///
/// **The props are a contract between two cards: change the drawing, not them.**
///
/// * The base line is [`PricePath::start`], where the range began. The line is
///   [`theme::GAIN`] above it and [`theme::LOSS`] below, the base line
///   [`theme::CHART_BASE`]; a caller passes no colours.
/// * While a finger is on the chart, `scrub` holds the index of the nearest
///   sample, `0..=PricePath::STEPS`; otherwise `None`. The chart only writes it.
///   The caller hands it to [`PricePath::reading`] for its words, and clears it
///   when it changes `path`.
///
/// The drawing is a placeholder: one line in the colour of the whole change,
/// without the base line, the area or the end dot. Card b8-02c replaces it.
#[derive(Clone, Debug)]
pub struct ValueChart {
    /// What to draw.
    pub path: PricePath,
    /// The height, [`PORTFOLIO_HEIGHT`] or [`ASSET_HEIGHT`].
    pub height: f64,
    /// The scrubbed sample.
    pub scrub: RwSignal<Option<usize>>,
}

impl Component for ValueChart {
    type State = Series;

    fn init(&self) -> Series {
        Series::new(PricePath::STEPS + 1)
    }

    fn build(&self, series: &mut Series) -> impl View<Series> {
        series.replace(self.path.values().iter().map(|value| Some(*value as f32)));
        let color = theme::tone_color(self.path.reading(None).tone);
        let scrub = self.scrub;
        time_series()
            .series(series.clone(), SeriesStyle::color(color).no_fill())
            .domain(YDomain::AutoRange {
                nice: false,
                min_span: 0.01,
            })
            .height(self.height as f32)
            .crosshair(theme::TEXT, 1.0)
            .semantics("Value over time")
            .on_scrub(move |_: &mut Series, event| {
                let sample = match event.and_then(|event| event.sample) {
                    Some(ScrubSample::Index(index)) => Some(index),
                    _ => None,
                };
                if scrub.get_untracked() != sample {
                    scrub.set(sample);
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use frust::component;
    use frust::kurbo::{Size, Vec2};
    use frust::testing::{Tester, TesterOptions, find};

    use super::*;
    use crate::data::{Range, portfolio_path};

    #[test]
    fn a_finger_on_the_chart_names_its_sample_until_it_lifts() {
        let options = TesterOptions::default().theme(theme::theme());
        let size = Size::new(390.0, PORTFOLIO_HEIGHT);
        let mut tester = Tester::new_with(size, &options, || {
            let scrub = RwSignal::new(None);
            let build = move |_: &mut RwSignal<Option<usize>>| {
                component(ValueChart {
                    path: portfolio_path(Range::Day),
                    height: PORTFOLIO_HEIGHT,
                    scrub,
                })
            };
            (scrub, build)
        });
        tester.pump_and_settle();
        assert_eq!(
            tester.bounds(&find::text("Value over time")).height(),
            PORTFOLIO_HEIGHT
        );
        assert_eq!(tester.state().get_untracked(), None);

        let mut finger = tester.press((195.0, 90.0));
        let middle = tester.state().get_untracked().expect("a sample");
        assert!((40..=50).contains(&middle), "sample {middle}");
        tester.move_by(&mut finger, Vec2::new(100.0, 0.0));
        let right = tester.state().get_untracked().expect("a sample");
        assert!(right > middle && right <= PricePath::STEPS);
        tester.up(finger);
        tester.pump_and_settle();
        assert_eq!(tester.state().get_untracked(), None);
    }
}
