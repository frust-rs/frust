//! The design's palette, type scale, radii and metrics as named constants, the
//! app [`theme`] built from them and [`install`], which `frust::app!` runs
//! before any screen is built. The app has one, dark, look.

use std::time::Duration;

use frust::authoring::text::{FontFamily, FontWeight, GenericSlot, LineHeight, TextStyle};
use frust::kurbo::Point;
use frust::peniko::Gradient;
use frust::{
    Brightness, Color, ColorScheme, Curve, DesignLanguage, Theme, Timing, TypeScale,
    register_app_fonts, set_app_theme,
};

use crate::data::models::Tone;

// --- Palette ------------------------------------------------------------------

/// The ground every screen but the launch screen sits on.
pub const GROUND: Color = Color::from_rgb8(0x00, 0x00, 0x00);
/// The launch screen's ground, under its shader.
pub const LAUNCH_GROUND: Color = Color::from_rgb8(0x0B, 0x08, 0x20);
/// Primary text and icons.
pub const TEXT: Color = Color::from_rgb8(0xFF, 0xFF, 0xFF);
/// Unselected labels in a segmented control, and long notes.
pub const TEXT_SOFT: Color = Color::from_rgb8(0xD6, 0xD6, 0xDA);
/// The search field's icon.
pub const TEXT_SEARCH: Color = Color::from_rgb8(0xC4, 0xC4, 0xCA);
/// Explanations under a disclosure row and the summary card's captions.
pub const TEXT_BODY: Color = Color::from_rgb8(0xB4, 0xB4, 0xBB);
/// The cents and the time beside the portfolio's value, over the tint.
pub const TEXT_ON_TINT: Color = Color::from_rgb8(0xA9, 0xAE, 0xC9);
/// Secondary text, placeholders and chevrons.
pub const TEXT_MUTED: Color = Color::from_rgb8(0x9C, 0x9C, 0xA4);
/// The placeholder in the launch screen's white email field.
pub const PLACEHOLDER_ON_LIGHT: Color = Color::from_rgb8(0x6A, 0x6A, 0x72);
/// Text and icons on a white fill.
pub const ON_LIGHT: Color = Color::from_rgb8(0x00, 0x00, 0x00);
/// A gain.
pub const GAIN: Color = Color::from_rgb8(0x35, 0xD4, 0x6E);
/// A loss.
pub const LOSS: Color = Color::from_rgb8(0xFF, 0x5A, 0x67);
/// The market status dot and a lit star.
pub const AMBER: Color = Color::from_rgb8(0xFF, 0x9F, 0x2E);

/// A card on a tab: white at 8.5 %.
pub const PANEL: Color = Color::from_rgba8(0xFF, 0xFF, 0xFF, 22);
/// A round button or the search field: white at 9 %.
pub const CONTROL: Color = Color::from_rgba8(0xFF, 0xFF, 0xFF, 23);
/// The hairline around a [`CONTROL`]: white at 10 %.
pub const CONTROL_BORDER: Color = Color::from_rgba8(0xFF, 0xFF, 0xFF, 26);
/// A card on a black page, and the ground of the earnings panel.
pub const SHEET: Color = Color::from_rgb8(0x16, 0x16, 0x17);
/// A selected segment or column that is not white.
pub const SELECTED: Color = Color::from_rgb8(0x2A, 0x2A, 0x2D);
/// The selected allocation pill.
pub const SELECTED_PILL: Color = Color::from_rgb8(0x2E, 0x2E, 0x32);
/// The letter disc of the smaller holdings.
pub const REST_DISC: Color = Color::from_rgb8(0x2C, 0x2C, 0x2F);
/// A progress track and a divider line.
pub const TRACK: Color = Color::from_rgb8(0x30, 0x30, 0x34);
/// The dashed base line of a value chart.
pub const CHART_BASE: Color = Color::from_rgb8(0x6E, 0x6E, 0x76);
/// The dashed ring that marks an expected result.
pub const EXPECTED: Color = Color::from_rgb8(0xA6, 0xA6, 0xAE);
/// A dividend bar.
pub const BAR: Color = Color::from_rgb8(0x35, 0x57, 0xFF);
/// The current month's dividend bar.
pub const BAR_NOW: Color = Color::from_rgb8(0xFF, 0x6A, 0x1A);
/// The current month's letter.
pub const BAR_NOW_TEXT: Color = Color::from_rgb8(0xFF, 0x8A, 0x4A);
/// The glow in a holding's summary card when it gained.
pub const GLOW_GAIN: Color = Color::from_rgb8(0x15, 0x37, 0x1F);
/// The glow in a holding's summary card when it lost.
pub const GLOW_LOSS: Color = Color::from_rgb8(0x3A, 0x1A, 0x1E);
/// The avatar disc.
pub const AVATAR: Color = Color::from_rgb8(0xC9, 0xD3, 0xF2);
/// The figure on the avatar disc.
pub const AVATAR_FIGURE: Color = Color::from_rgb8(0x18, 0x23, 0x5E);

/// The colour a figure of this tone is written in.
pub const fn tone_color(tone: Tone) -> Color {
    match tone {
        Tone::Plain => TEXT,
        Tone::Gain => GAIN,
        Tone::Loss => LOSS,
    }
}

/// The colour wash at the top of a tab: `top` at the screen edge, `middle`
/// [`Tint::MIDDLE_Y`] below it, the black ground from [`Tint::END_Y`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    /// The colour at the top edge.
    pub top: Color,
    /// The colour at [`Tint::MIDDLE_Y`].
    pub middle: Color,
}

impl Tint {
    /// Where the wash passes through [`Tint::middle`].
    pub const MIDDLE_Y: f64 = 190.0;
    /// Where the wash has reached the ground.
    pub const END_Y: f64 = 420.0;

    /// The wash as a top-to-bottom gradient in the painted box's own space.
    pub fn gradient(self) -> Gradient {
        Gradient::new_linear(Point::ZERO, Point::new(0.0, Self::END_Y)).with_stops([
            (0.0, self.top),
            ((Self::MIDDLE_Y / Self::END_Y) as f32, self.middle),
            (1.0, GROUND),
        ])
    }
}

/// The Portfolio tab's navy.
pub const TINT_PORTFOLIO: Tint = Tint {
    top: Color::from_rgb8(0x1A, 0x24, 0x68),
    middle: Color::from_rgb8(0x0D, 0x12, 0x38),
};
/// The Insights tab's plum.
pub const TINT_INSIGHTS: Tint = Tint {
    top: Color::from_rgb8(0x40, 0x18, 0x5C),
    middle: Color::from_rgb8(0x20, 0x0C, 0x30),
};
/// The Markets tab's teal.
pub const TINT_MARKETS: Tint = Tint {
    top: Color::from_rgb8(0x0C, 0x44, 0x3E),
    middle: Color::from_rgb8(0x07, 0x24, 0x21),
};

// --- Type ---------------------------------------------------------------------

/// The bundled typeface's family name.
pub const FONT_FAMILY: &str = "Inter Variable";

/// Inter as one variable file: it covers the four weights the design uses.
const INTER: &[u8] = include_bytes!("../assets/fonts/InterVariable.ttf");

/// The design's four weights.
pub const REGULAR: FontWeight = FontWeight::REGULAR;
/// Weight 500.
pub const MEDIUM: FontWeight = FontWeight::MEDIUM;
/// Weight 600.
pub const SEMIBOLD: FontWeight = FontWeight::SEMI_BOLD;
/// Weight 700.
pub const BOLD: FontWeight = FontWeight::BOLD;

/// One step of the type scale. `text(..).style(theme::ROW.style(theme::TEXT))`
/// writes in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeToken {
    /// Font size in logical pixels.
    pub size: f32,
    /// Line height in logical pixels.
    pub line: f32,
    /// Font weight.
    pub weight: FontWeight,
    /// Letter spacing as a fraction of the size (CSS `em`).
    pub tracking: f32,
}

impl TypeToken {
    const fn new(size: f32, line: f32, weight: FontWeight, tracking: f32) -> Self {
        Self {
            size,
            line,
            weight,
            tracking,
        }
    }

    /// The text style of this step in `color`. Figures are tabular, as they
    /// are everywhere in the design, so a changing number does not move.
    pub fn style(self, color: Color) -> TextStyle {
        TextStyle::default()
            .with_family(font_family())
            .with_size(self.size)
            .with_weight(self.weight)
            .with_letter_spacing(self.size * self.tracking)
            .with_line_height(LineHeight::Absolute(self.line))
            .with_feature(*b"tnum", 1)
            .with_color(color)
    }
}

/// The amount being typed on the Add sheet.
pub const AMOUNT: TypeToken = TypeToken::new(60.0, 68.0, SEMIBOLD, -0.035);
/// The portfolio's value.
pub const HERO: TypeToken = TypeToken::new(46.0, 54.0, SEMIBOLD, -0.03);
/// The cents after [`HERO`].
pub const HERO_CENTS: TypeToken = TypeToken::new(28.0, 54.0, SEMIBOLD, -0.02);
/// The launch headline.
pub const HEADLINE: TypeToken = TypeToken::new(44.0, 48.0, SEMIBOLD, -0.035);
/// A holding's price.
pub const PRICE: TypeToken = TypeToken::new(42.0, 50.0, SEMIBOLD, -0.03);
/// The cents after [`PRICE`].
pub const PRICE_CENTS: TypeToken = TypeToken::new(26.0, 50.0, SEMIBOLD, -0.03);
/// The share in the middle of the donut.
pub const SHARE: TypeToken = TypeToken::new(38.0, 44.0, SEMIBOLD, -0.03);
/// The earnings result.
pub const RESULT: TypeToken = TypeToken::new(36.0, 42.0, SEMIBOLD, -0.03);
/// A key of the keypad.
pub const KEY: TypeToken = TypeToken::new(28.0, 34.0, MEDIUM, 0.0);
/// Expected and actual earnings per share.
pub const FIGURE: TypeToken = TypeToken::new(26.0, 32.0, SEMIBOLD, 0.0);
/// The two figures of a holding's summary card.
pub const SUMMARY: TypeToken = TypeToken::new(22.0, 28.0, SEMIBOLD, -0.015);
/// A section heading.
pub const SECTION: TypeToken = TypeToken::new(20.0, 26.0, SEMIBOLD, 0.0);
/// The letter on a holding's disc, and the wordmark at [`SEMIBOLD`].
pub const DISC: TypeToken = TypeToken::new(18.0, 22.0, BOLD, 0.0);
/// The letter on the disc in the asset sheet's header.
pub const HEADER_DISC: TypeToken = TypeToken::new(13.0, 16.0, BOLD, 0.0);
/// A row's name, a title in the header and a button's label.
pub const TITLE: TypeToken = TypeToken::new(17.0, 22.0, SEMIBOLD, 0.0);
/// A row's figure, a disclosure row's label and text in a field.
pub const ROW: TypeToken = TypeToken::new(17.0, 22.0, MEDIUM, 0.0);
/// The change line under a value, and a column switch.
pub const CHANGE: TypeToken = TypeToken::new(16.0, 22.0, MEDIUM, 0.0);
/// A segment of a wide segmented control.
pub const SEGMENT: TypeToken = TypeToken::new(16.0, 20.0, SEMIBOLD, 0.0);
/// The line that says a search found nothing.
pub const EMPTY: TypeToken = TypeToken::new(17.0, 25.0, REGULAR, 0.0);
/// The note at the foot of the earnings panel.
pub const LONG_NOTE: TypeToken = TypeToken::new(16.0, 24.0, REGULAR, 0.0);
/// A plain line under a large figure.
pub const NOTE: TypeToken = TypeToken::new(16.0, 22.0, REGULAR, 0.0);
/// A range button.
pub const RANGE: TypeToken = TypeToken::new(15.0, 20.0, SEMIBOLD, 0.0);
/// A card's small title.
pub const CARD_TITLE: TypeToken = TypeToken::new(15.0, 20.0, MEDIUM, 0.0);
/// Explanations of more than one line.
pub const BODY: TypeToken = TypeToken::new(15.0, 22.0, REGULAR, 0.0);
/// A one-line caption: a card's small labels and a rating bar's name and figure.
pub const CAPTION: TypeToken = TypeToken::new(15.0, 20.0, REGULAR, 0.0);
/// An allocation pill.
pub const PILL: TypeToken = TypeToken::new(13.0, 18.0, MEDIUM, 0.0);
/// A month under its bar.
pub const TICK: TypeToken = TypeToken::new(12.0, 14.0, REGULAR, 0.0);

/// The bundled face, then the platform's sans-serif for a glyph it lacks.
pub fn font_family() -> FontFamily {
    #[cfg(test)]
    bundled_font_for_host_tests();
    FontFamily::stack_with_generic([FONT_FAMILY], GenericSlot::SansSerif)
}

/// Makes the bundled face the one the host tests shape text in. A test harness
/// has no shell to hand it [`install`]'s font; without this it shapes in
/// whatever the host finds under the family's name, which differs per machine.
#[cfg(test)]
fn bundled_font_for_host_tests() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        frust::authoring::text::TextContext::new()
            .register_fonts(INTER.to_vec())
            .expect("the bundled font registers");
    });
}

// --- Radii and metrics ----------------------------------------------------------

/// A card.
pub const PANEL_RADIUS: f64 = 22.0;
/// The donut's card.
pub const DONUT_PANEL_RADIUS: f64 = 26.0;
/// An index card.
pub const INDEX_RADIUS: f64 = 20.0;
/// A segmented control, a pill, a round button and the search field.
pub const CONTROL_RADIUS: f64 = 22.0;
/// The thumb inside a segmented control.
pub const THUMB_RADIUS: f64 = 18.0;
/// The earnings panel's two top corners.
pub const EARNINGS_RADIUS: f64 = 34.0;
/// The column of the chosen quarter.
pub const QUARTER_RADIUS: f64 = 18.0;
/// A key of the keypad.
pub const KEY_RADIUS: f64 = 20.0;

/// The space at both sides of a screen.
pub const GUTTER: f64 = 20.0;
/// The space between the status bar and the header.
pub const HEADER_TOP: f64 = 8.0;
/// The header, a round button, a segmented control and the search field.
pub const CONTROL_SIZE: f64 = 44.0;
/// The space under the header.
pub const HEADER_BOTTOM: f64 = 8.0;
/// A row with a letter disc.
pub const HOLDING_ROW: f64 = 62.0;
/// The letter disc of a [`HOLDING_ROW`].
pub const DISC_SIZE: f64 = 40.0;
/// The letter disc in the asset sheet's header.
pub const HEADER_DISC_SIZE: f64 = 30.0;
/// A disclosure row on the Insights tab.
pub const DISCLOSURE_ROW: f64 = 60.0;
/// A row in the asset sheet.
pub const DETAIL_ROW: f64 = 58.0;
/// The button at the foot of a sheet.
pub const SHEET_BUTTON: f64 = 54.0;
/// A button on the launch screen.
pub const LAUNCH_BUTTON: f64 = 56.0;

/// How long a tab change takes: the body, the tint and the header move together.
pub const TAB_CHANGE: Timing = Timing::Duration(Duration::from_millis(300), Curve::EaseInOut);

// --- The theme ------------------------------------------------------------------

/// Registers Inter and makes [`theme`] the app's theme. `frust::app!` calls it
/// once, before the root component exists.
pub fn install() {
    register_app_fonts(INTER.to_vec());
    set_app_theme(theme());
}

/// The app theme: what the base widgets, the drawn tab bar of the desktop
/// preview and the OS controls take their colours and type from.
pub fn theme() -> Theme {
    Theme::builder(Theme::neutral())
        .map_colors_light(colors)
        .map_colors_dark(colors)
        .map_type_scale(|_| type_scale())
        .brightness(Brightness::Dark)
        .design_language(DesignLanguage::Custom("showcase"))
        .build()
}

/// The palette on the theme's colour roles; the same for both brightnesses.
fn colors(base: ColorScheme) -> ColorScheme {
    ColorScheme {
        primary: TEXT,
        on_primary: ON_LIGHT,
        primary_container: SELECTED,
        on_primary_container: TEXT,
        secondary: TEXT_SOFT,
        on_secondary: ON_LIGHT,
        secondary_container: SELECTED_PILL,
        on_secondary_container: TEXT,
        error: LOSS,
        on_error: ON_LIGHT,
        surface: GROUND,
        on_surface: TEXT,
        on_surface_variant: TEXT_MUTED,
        surface_dim: GROUND,
        surface_bright: SELECTED,
        surface_container_lowest: GROUND,
        surface_container_low: SHEET,
        surface_container: SHEET,
        surface_container_high: SELECTED,
        surface_container_highest: SELECTED_PILL,
        outline: CHART_BASE,
        outline_variant: TRACK,
        inverse_surface: TEXT,
        inverse_on_surface: ON_LIGHT,
        inverse_primary: ON_LIGHT,
        surface_tint: TEXT,
        ..base
    }
}

/// The neutral type scale set in Inter.
fn type_scale() -> TypeScale {
    let mut scale = TypeScale::neutral(&TextStyle::default());
    for style in [
        &mut scale.display_large,
        &mut scale.display_medium,
        &mut scale.display_small,
        &mut scale.headline_large,
        &mut scale.headline_medium,
        &mut scale.headline_small,
        &mut scale.title_large,
        &mut scale.title_medium,
        &mut scale.title_small,
        &mut scale.body_large,
        &mut scale.body_medium,
        &mut scale.body_small,
        &mut scale.label_large,
        &mut scale.label_medium,
        &mut scale.label_small,
        &mut scale.display_large_emphasized,
        &mut scale.display_medium_emphasized,
        &mut scale.display_small_emphasized,
        &mut scale.headline_large_emphasized,
        &mut scale.headline_medium_emphasized,
        &mut scale.headline_small_emphasized,
        &mut scale.title_large_emphasized,
        &mut scale.title_medium_emphasized,
        &mut scale.title_small_emphasized,
        &mut scale.body_large_emphasized,
        &mut scale.body_medium_emphasized,
        &mut scale.body_small_emphasized,
        &mut scale.label_large_emphasized,
        &mut scale.label_medium_emphasized,
        &mut scale.label_small_emphasized,
    ] {
        style.family = font_family();
    }
    scale
}

#[cfg(test)]
mod tests {
    use frust::authoring::text::TextContext;

    use frust::kurbo::Size;
    use frust::testing::{Tester, find};
    use frust::text;

    use super::*;
    use crate::data::mock::INDICES;

    #[test]
    fn the_bundled_file_registers_under_the_family_the_scale_names() {
        let families = TextContext::new()
            .register_fonts(INTER.to_vec())
            .expect("the bundled font registers");
        assert!(families.iter().any(|family| family.name == FONT_FAMILY));
    }

    /// A card of the Markets tab has 82 px for the name of its index.
    #[test]
    fn an_index_name_fits_one_line_of_its_card() {
        install();
        for index in INDICES {
            let mut tester = Tester::new(
                (),
                move |_| text(index.name).style(CARD_TITLE.style(TEXT)),
                Size::new(390.0, 40.0),
            );
            tester.pump_and_settle();
            let width = tester.bounds(&find::text(index.name)).width();
            assert!(width > 20.0 && width <= 82.0, "{}: {width}", index.name);
        }
    }

    #[test]
    fn every_type_token_asks_for_tabular_figures() {
        assert_eq!(HERO.style(TEXT).features, vec![(*b"tnum", 1)]);
    }
}
