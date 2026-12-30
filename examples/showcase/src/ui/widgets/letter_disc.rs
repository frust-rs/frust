//! The round letter that stands for an asset.

use frust::{Align, Alignment, Color, Component, SizedBox, View, container, text};

use crate::data::models::Asset;
use crate::theme::{self, TypeToken};

/// An asset's letter on its own colour. Decoration: the name beside it says the
/// same, so a screen reader reads both as text.
#[derive(Clone, Debug, PartialEq)]
pub struct LetterDisc {
    mark: String,
    fill: Color,
    ink: Color,
    size: f64,
    letter: TypeToken,
}

impl LetterDisc {
    /// The disc of a list row, [`theme::DISC_SIZE`] wide.
    pub fn row(asset: &Asset) -> Self {
        Self {
            mark: asset.mark.to_string(),
            fill: asset.disc,
            ink: asset.on_disc,
            size: theme::DISC_SIZE,
            letter: theme::DISC,
        }
    }

    /// The small disc beside the name in the asset sheet's header,
    /// [`theme::HEADER_DISC_SIZE`] wide.
    pub fn header(asset: &Asset) -> Self {
        Self {
            size: theme::HEADER_DISC_SIZE,
            letter: theme::HEADER_DISC,
            ..Self::row(asset)
        }
    }

    /// The disc of a row that stands for `count` holdings.
    pub fn count(count: u32) -> Self {
        Self {
            mark: count.to_string(),
            fill: theme::REST_DISC,
            ink: theme::TEXT,
            size: theme::DISC_SIZE,
            letter: theme::RANGE,
        }
    }
}

impl Component for LetterDisc {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        SizedBox(Some(self.size), Some(self.size)).child(
            container(Align(
                Alignment::CENTER,
                text(self.mark.clone()).style(self.letter.style(self.ink)),
            ))
            .fill(self.fill)
            .radius(self.size / 2.0),
        )
    }
}

#[cfg(test)]
mod tests {
    use frust::kurbo::Size;
    use frust::testing::{Tester, TesterOptions, find};
    use frust::{column, component};

    use super::*;
    use crate::data::models::AssetId;

    #[test]
    fn a_disc_centres_its_letter_in_its_own_size() {
        let options = TesterOptions::default().theme(theme::theme());
        let asset = AssetId::Larkwyn.asset();
        let mut tester = Tester::new_with(Size::new(100.0, 200.0), &options, || {
            ((), move |_: &mut ()| {
                column()
                    .child(component(LetterDisc::row(asset)))
                    .child(component(LetterDisc::header(asset)))
                    .child(component(LetterDisc::count(12)))
            })
        });
        tester.pump_and_settle();
        let letters = tester.find(&find::text("L"));
        // The first disc is 40 px, the second starts under it and is 30 px.
        assert!((letters[0].bounds.center().y - 20.0).abs() < 1.0);
        assert!((letters[1].bounds.center().y - 55.0).abs() < 1.0);
        assert!((tester.bounds(&find::text("12")).center().y - 90.0).abs() < 1.0);
    }
}
