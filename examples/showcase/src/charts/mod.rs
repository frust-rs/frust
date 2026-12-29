//! The drawn charts. [`value`] is the one two screens share, so its props are
//! fixed; the donut, the small lines and the dividend bars belong to the tabs
//! alone, and card b8-02c adds them here. The earnings columns belong to the
//! asset sheet alone and stay in `sheets/earnings.rs`.

pub mod value;
