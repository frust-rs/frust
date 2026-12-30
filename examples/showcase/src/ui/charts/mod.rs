//! The drawn charts more than one screen uses: [`value`], the line with its
//! scrub, and [`small_line`], which a list row carries. A chart only one screen
//! uses is in that screen's folder: the ring and the dividend bars in
//! `features/insights`, the earnings columns in `features/asset_detail`.
//!
//! `frust-charts` draws the value line, its scrub and the small lines. Canvas
//! draws what it has no option for: an area that closes on a base line inside
//! the plot.

pub mod small_line;
pub mod value;
