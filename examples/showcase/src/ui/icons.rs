//! The design's line icons, as stroked outlines on a 24-unit box, and the
//! bytes of the three tab icons. Draw one with
//! `icon(icons::PLUS).size(24.0).color(theme::TEXT)`.

use std::sync::{Arc, OnceLock};

use frust::{IconElement, IconShape, StrokedIconSource};

/// The design box's side.
const DESIGN: f64 = 24.0;
/// The design's line width.
const STROKE: f64 = 1.8;
/// The brand mark's line width.
const MARK_STROKE: f64 = 2.6;

const fn outline(elements: &'static [IconElement]) -> StrokedIconSource {
    StrokedIconSource {
        elements,
        design: DESIGN,
        stroke_width: STROKE,
    }
}

const fn path(d: &'static str) -> IconElement {
    IconElement::stroke(IconShape::Path(d))
}

/// The Portfolio tab.
pub const WALLET: StrokedIconSource = outline(&[
    IconElement::stroke(IconShape::Rect {
        x: 4.0,
        y: 6.0,
        w: 16.0,
        h: 13.0,
        rx: 3.0,
    }),
    path("M4 10h16M15 14.5h1.5"),
]);
/// The Insights tab.
pub const PIE: StrokedIconSource = outline(&[
    path("M12 4a8 8 0 1 0 8 8h-8z"),
    path("M15.5 4.8a8 8 0 0 1 3.7 3.7h-3.7z"),
]);
/// The Markets tab.
pub const GLOBE: StrokedIconSource = outline(&[
    IconElement::stroke(IconShape::Circle {
        cx: 12.0,
        cy: 12.0,
        r: 8.0,
    }),
    path("M4 12h16M12 4c3 2.5 3 13.5 0 16M12 4c-3 2.5-3 13.5 0 16"),
]);
/// Add a transaction.
pub const PLUS: StrokedIconSource = outline(&[path("M12 5v14M5 12h14")]);
/// The search field.
pub const SEARCH: StrokedIconSource = outline(&[
    IconElement::stroke(IconShape::Circle {
        cx: 11.0,
        cy: 11.0,
        r: 6.5,
    }),
    path("M16 16l4.5 4.5"),
]);
/// Close a sheet.
pub const CLOSE: StrokedIconSource = outline(&[path("M6 6l12 12M18 6L6 18")]);
/// Go back inside a sheet.
pub const BACK: StrokedIconSource = outline(&[path("M15 5l-7 7 7 7")]);
/// A row that opens something.
pub const CHEVRON_RIGHT: StrokedIconSource = outline(&[path("M9 6l6 6-6 6")]);
/// A row that unfolds.
pub const CHEVRON_DOWN: StrokedIconSource = outline(&[path("M6 9l6 6 6-6")]);
/// A figure column that can be switched.
pub const CHEVRON_UP_DOWN: StrokedIconSource = outline(&[path("M8 10l4-4 4 4M8 14l4 4 4-4")]);

const STAR_PATH: &str = "M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.9-5.2-2.8-5.2 2.8 1-5.9-4.3-4.1 5.9-.8z";
/// An asset that is not on the watchlist.
pub const STAR: StrokedIconSource = outline(&[path(STAR_PATH)]);
/// An asset that is on the watchlist.
pub const STAR_FILLED: StrokedIconSource = outline(&[
    IconElement::fill(IconShape::Path(STAR_PATH)),
    path(STAR_PATH),
]);

/// The app's own mark: a rising line.
pub const BRAND_MARK: StrokedIconSource = StrokedIconSource {
    elements: &[path("M4 16l5-5 4 3.5 7-8")],
    design: DESIGN,
    stroke_width: MARK_STROKE,
};
/// The figure in the avatar disc; its shoulders end at the box's bottom edge.
pub const PERSON: StrokedIconSource = outline(&[
    IconElement::fill(IconShape::Circle {
        cx: 12.0,
        cy: 9.0,
        r: 4.5,
    }),
    IconElement::fill(IconShape::Path("M3 24c0-5.5 4-8.5 9-8.5s9 3 9 8.5z")),
]);

/// The `assets/icons` PNG of the tab at `index`: what the Android tab bar and
/// the drawn tab bar of the desktop preview show. Decoded and shared once, so
/// every build hands the bar the same bytes. `scripts/gen_tab_icons.py`
/// draws them from the same outlines as [`WALLET`], [`PIE`] and [`GLOBE`].
pub fn tab_png(index: usize) -> Arc<[u8]> {
    static PNGS: OnceLock<[Arc<[u8]>; 3]> = OnceLock::new();
    let pngs = PNGS.get_or_init(|| {
        [
            Arc::from(&include_bytes!("../../assets/icons/portfolio.png")[..]),
            Arc::from(&include_bytes!("../../assets/icons/insights.png")[..]),
            Arc::from(&include_bytes!("../../assets/icons/markets.png")[..]),
        ]
    });
    Arc::clone(&pngs[index])
}

#[cfg(test)]
mod tests {
    use frust::IconData;

    use super::*;

    #[test]
    fn every_icon_parses_and_stays_in_its_box() {
        for source in [
            WALLET,
            PIE,
            GLOBE,
            PLUS,
            SEARCH,
            CLOSE,
            BACK,
            CHEVRON_RIGHT,
            CHEVRON_DOWN,
            CHEVRON_UP_DOWN,
            STAR,
            STAR_FILLED,
            BRAND_MARK,
            PERSON,
        ] {
            let (outline, design) = IconData::from(source).resolve();
            let bounds = outline.control_box();
            assert!(!outline.is_empty() && bounds.x0 >= 0.0 && bounds.y0 >= 0.0);
            assert!(bounds.x1 <= design + 0.01 && bounds.y1 <= design + 0.01);
        }
    }
}
