//! The drawn charts. [`value`] is the one two screens share, so its props are
//! fixed; [`donut`] and [`dividends`] are the Insights tab's and [`small_line`]
//! the Markets tab's. The earnings columns belong to the asset sheet alone and
//! stay in `sheets/earnings.rs`.
//!
//! `frust-charts` draws the value line, its scrub and the small lines. Canvas
//! draws what it has no option for: an area that closes on a base line inside
//! the plot, and a ring with one thicker part that takes taps. The dividend
//! bars are plain boxes, because each has a colour and a label of its own.

pub mod dividends;
pub mod donut;
pub mod small_line;
pub mod value;
