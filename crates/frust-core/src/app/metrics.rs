//! [`WindowMetrics`], [`Orientation`] and [`WindowSizeClass`]: shell-provided window-shape context;
//! `RenderRoot` never stores or reads it.

use kurbo::Size;

use crate::insets::WindowInsets;

/// The window's logical size, device-pixel scale, derived [`Orientation`] and [`WindowInsets`],
/// as a plain `provide_context` value: `use_context` subscribes to nothing, so a changed value is
/// visible only on the next rebuild. Re-provide it only on change, beside the standalone insets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowMetrics {
    /// The window's logical (density-independent) size.
    pub size: Size,
    /// The device-pixel scale factor (logical → physical px multiplier).
    pub scale: f64,
    /// Derived from `size`; no platform callback carries an orientation.
    pub orientation: Orientation,
    pub insets: WindowInsets,
}

impl WindowMetrics {
    /// Construct a [`WindowMetrics`], deriving [`orientation`](Self::orientation) from `size`.
    pub fn new(size: Size, scale: f64, insets: WindowInsets) -> Self {
        Self {
            size,
            scale,
            orientation: Orientation::from_size(size),
            insets,
        }
    }

    /// The [`WindowSizeClass`] of the logical [`size`](Self::size).
    pub fn size_class(&self) -> WindowSizeClass {
        WindowSizeClass::from_size(self.size)
    }
}

/// The smallest logical width in [`WidthSizeClass::Medium`].
pub const WIDTH_CLASS_MEDIUM_MIN: f64 = 600.0;
/// The smallest logical width in [`WidthSizeClass::Expanded`].
pub const WIDTH_CLASS_EXPANDED_MIN: f64 = 840.0;
/// The smallest logical width in [`WidthSizeClass::Large`].
pub const WIDTH_CLASS_LARGE_MIN: f64 = 1200.0;
/// The smallest logical width in [`WidthSizeClass::ExtraLarge`].
pub const WIDTH_CLASS_EXTRA_LARGE_MIN: f64 = 1600.0;
/// The smallest logical height in [`HeightSizeClass::Medium`].
pub const HEIGHT_CLASS_MEDIUM_MIN: f64 = 480.0;
/// The smallest logical height in [`HeightSizeClass::Expanded`].
pub const HEIGHT_CLASS_EXPANDED_MIN: f64 = 900.0;

/// Window width, narrowest first; each class starts at its `WIDTH_CLASS_*_MIN`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WidthSizeClass {
    Compact,
    Medium,
    Expanded,
    Large,
    ExtraLarge,
}

/// Window height, shortest first; each class starts at its `HEIGHT_CLASS_*_MIN`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HeightSizeClass {
    Compact,
    Medium,
    Expanded,
}

/// A window's width and height size classes.
///
/// These are Android's window size class breakpoints applied to frust logical px
/// on every platform. They describe the window, not the device: a resized or
/// split-screen window changes class on the same hardware.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowSizeClass {
    pub width: WidthSizeClass,
    pub height: HeightSizeClass,
}

impl WindowSizeClass {
    /// The classes of a window of `size` logical px; each lower bound is
    /// inclusive. A non-finite or negative dimension counts as `Compact`.
    pub fn from_size(size: Size) -> Self {
        let usable = |v: f64| if v.is_finite() { v } else { 0.0 };
        let (w, h) = (usable(size.width), usable(size.height));
        let width = if w >= WIDTH_CLASS_EXTRA_LARGE_MIN {
            WidthSizeClass::ExtraLarge
        } else if w >= WIDTH_CLASS_LARGE_MIN {
            WidthSizeClass::Large
        } else if w >= WIDTH_CLASS_EXPANDED_MIN {
            WidthSizeClass::Expanded
        } else if w >= WIDTH_CLASS_MEDIUM_MIN {
            WidthSizeClass::Medium
        } else {
            WidthSizeClass::Compact
        };
        let height = if h >= HEIGHT_CLASS_EXPANDED_MIN {
            HeightSizeClass::Expanded
        } else if h >= HEIGHT_CLASS_MEDIUM_MIN {
            HeightSizeClass::Medium
        } else {
            HeightSizeClass::Compact
        };
        Self { width, height }
    }
}

/// A window's derived portrait/landscape orientation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    /// `size.height >= size.width`, including the exact-square case.
    Portrait,
    /// `size.height < size.width`.
    Landscape,
}

impl Orientation {
    /// Portrait when `height >= width` (an exact square reads as portrait), landscape otherwise.
    pub fn from_size(size: Size) -> Self {
        if size.height >= size.width {
            Orientation::Portrait
        } else {
            Orientation::Landscape
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_breakpoints_are_inclusive_lower_bounds() {
        use WidthSizeClass::*;
        for (at, below, class) in [
            (600.0, Compact, Medium),
            (840.0, Medium, Expanded),
            (1200.0, Expanded, Large),
            (1600.0, Large, ExtraLarge),
        ] {
            let width = |w| WindowSizeClass::from_size(Size::new(w, 700.0)).width;
            assert_eq!(width(at - 0.01), below, "below {at}");
            assert_eq!(width(at), class, "at {at}");
            assert_eq!(width(at + 0.01), class, "above {at}");
        }
    }

    #[test]
    fn height_breakpoints_are_inclusive_lower_bounds() {
        use HeightSizeClass::*;
        for (at, below, class) in [(480.0, Compact, Medium), (900.0, Medium, Expanded)] {
            let height = |h| WindowSizeClass::from_size(Size::new(700.0, h)).height;
            assert_eq!(height(at - 0.01), below, "below {at}");
            assert_eq!(height(at), class, "at {at}");
            assert_eq!(height(at + 0.01), class, "above {at}");
        }
    }

    #[test]
    fn non_finite_and_negative_dimensions_are_compact() {
        let compact = WindowSizeClass {
            width: WidthSizeClass::Compact,
            height: HeightSizeClass::Compact,
        };
        for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -2000.0] {
            assert_eq!(WindowSizeClass::from_size(Size::new(v, v)), compact, "{v}");
        }
        let mixed = WindowSizeClass::from_size(Size::new(f64::NAN, 1000.0));
        assert_eq!(mixed.width, WidthSizeClass::Compact);
        assert_eq!(mixed.height, HeightSizeClass::Expanded);
    }

    #[test]
    fn size_class_reads_the_logical_size_and_orders() {
        let metrics = WindowMetrics::new(Size::new(900.0, 500.0), 3.0, WindowInsets::default());
        let class = metrics.size_class();
        assert_eq!(class.width, WidthSizeClass::Expanded);
        assert_eq!(class.height, HeightSizeClass::Medium);
        assert!(class.width >= WidthSizeClass::Medium);
        assert!(class.height < HeightSizeClass::Expanded);
    }
}
