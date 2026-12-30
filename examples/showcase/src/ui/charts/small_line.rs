//! The small line of an index card and of a row on the Markets tab.

use frust::{Component, View};
use frust_charts::{Series, SparkStyle, YDomain, sparkline};

use crate::data::models::Tone;
use crate::theme;

/// `values` as a line in the colour of `tone`, filling the box it is given.
/// Decoration: the figure beside it says how it ended.
#[derive(Clone, Debug)]
pub struct SmallLine {
    /// The values, first to last.
    pub values: Vec<f64>,
    /// Which way they went.
    pub tone: Tone,
    /// The line's width.
    pub stroke: f32,
}

/// The line's samples, and the values they were taken from.
pub struct SmallLineState {
    series: Series,
    drawn: Vec<f64>,
}

impl Component for SmallLine {
    type State = SmallLineState;

    fn init(&self) -> SmallLineState {
        SmallLineState {
            series: Series::new(self.values.len().max(1)),
            drawn: Vec::new(),
        }
    }

    fn build(&self, state: &mut SmallLineState) -> impl View<SmallLineState> {
        if state.drawn != self.values {
            let samples = self.values.iter().map(|value| Some(*value as f32));
            state.series.replace(samples);
            state.drawn.clone_from(&self.values);
        }
        sparkline(state.series.clone())
            .style(SparkStyle::Line { width: self.stroke })
            .color(theme::tone_color(self.tone))
            .domain(domain(&self.values))
    }
}

/// From the lowest value to the highest: the line uses its whole height.
fn domain(values: &[f64]) -> YDomain {
    let samples = values.iter().map(|value| *value as f32);
    let (min, max) = samples.fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), value| {
        (low.min(value), high.max(value))
    });
    YDomain::Fixed { min, max }
}

#[cfg(test)]
mod tests {
    use frust::component;
    use frust::kurbo::Size;
    use frust::testing::{Tester, TesterOptions};

    use super::*;
    use crate::data::mock::INDICES;
    use crate::data::models::AssetId;

    #[test]
    fn a_line_runs_from_its_lowest_to_its_highest_value() {
        let assets = AssetId::ALL.map(|id| id.asset().sparkline());
        for values in assets.into_iter().chain(INDICES.map(|i| i.sparkline())) {
            let (bottom, top) = domain(&values).resolve(None);
            let held = |value: f32| values.iter().any(|v| *v as f32 == value);
            assert!(held(bottom) && held(top) && bottom < top);
            assert!(values.iter().all(|v| (bottom..=top).contains(&(*v as f32))));
        }
    }

    #[test]
    fn no_values_paint_nothing() {
        let drawn = |values: Vec<f64>| {
            let mut tester =
                Tester::new_with(Size::new(64.0, 28.0), &TesterOptions::default(), || {
                    let line = SmallLine {
                        values,
                        tone: Tone::Gain,
                        stroke: 1.5,
                    };
                    ((), move |_: &mut ()| component(line.clone()))
                });
            tester.pump_and_settle();
            let scene = tester.scene();
            scene.commands().iter().filter(|c| c.is_drawing()).count()
        };
        assert_eq!(drawn(vec![1.0, 2.0]), 1);
        assert_eq!(drawn(Vec::new()), 0);
    }
}
