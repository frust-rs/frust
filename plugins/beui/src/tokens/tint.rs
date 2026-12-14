//! Status tints: one fill, border and ink per [`StatusTone`], the colours
//! beUI's own status surfaces paint with.
//!
//! The alert, the status badge and the animated badge all paint a status as a
//! soft surface in the tone's hue, a stronger rule in the same hue, and ink that
//! reads on that surface. [`tint`](fn@tint) is the one place those three colours
//! are derived, so an app drawing its own notice row matches the catalog's parts
//! exactly.
//!
//! # The hue per tone
//!
//! | Tone | Hue |
//! |------|-----|
//! | [`Info`](StatusTone::Info) | the scheme's `primary_container`, which beUI fills with its accent |
//! | [`Success`](StatusTone::Success) | [`BeuiTokens::success`] |
//! | [`Warning`](StatusTone::Warning) | [`BeuiTokens::warning`] |
//! | [`Danger`](StatusTone::Danger) | the scheme's `error` |
//! | [`Neutral`](StatusTone::Neutral) | none: `surface_container`, `outline_variant` and `on_surface_variant` |
//!
//! # How a hue becomes three colours
//!
//! - **`fill`** is opaque: the hue mixed into the scheme's `surface` at 14 %.
//!   Being opaque, the ink's contrast against it is the same whatever the
//!   surface sits on.
//! - **`border`** is the hue mixed into `surface` at 34 %.
//! - **`ink`** starts at the hue and steps toward `on_surface` until its WCAG
//!   contrast ratio against `fill` reaches 4.5:1, the normal-text floor. If
//!   even `on_surface` falls short (a custom scheme), the ink is black or
//!   white, whichever contrasts more, so the floor holds for any theme.
//!
//! Neutral's fill is `surface_container` (flattened onto `surface` when a scheme
//! makes it translucent), its border is `outline_variant`, and its ink starts at
//! `on_surface_variant` under the same contrast rule.
//!
//! The scheme is the theme's own for its brightness, so a tint follows a
//! light/dark flip. With no theme the light tables answer, the fallback the
//! components have always used.

use frust::{Color, ColorScheme, Theme};

use super::theme::{BeuiTokens, color_scheme_light};

/// How far a tone's hue is mixed into the surface for its fill.
const FILL_MIX: f32 = 0.14;
/// How far a tone's hue is mixed into the surface for its border.
const BORDER_MIX: f32 = 0.34;
/// The WCAG contrast an ink must reach against its fill (AA, normal text).
const MIN_INK_CONTRAST: f64 = 4.5;
/// How many even steps the ink takes from its start to `on_surface`.
const INK_STEPS: u16 = 20;

/// The meaning a status surface carries.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StatusTone {
    /// No particular meaning: the muted surface roles.
    #[default]
    Neutral,
    /// Informational: the accent.
    Info,
    /// Completed or healthy.
    Success,
    /// Needs attention.
    Warning,
    /// Failed or destructive.
    Danger,
}

/// The colours one [`StatusTone`] paints with, resolved by [`tint`](fn@tint).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    /// The surface: opaque, so the ink's contrast does not depend on what lies
    /// underneath.
    pub fill: Color,
    /// The outline drawn around the fill.
    pub border: Color,
    /// Text and icon colour, at least 4.5:1 against [`fill`](Self::fill).
    pub ink: Color,
}

/// The fill, border and ink `tone` paints with under `theme`. See the
/// [module docs](self) for how each colour is derived.
///
/// `theme` is the one a widget resolves with `Theme::from_paint_ctx`; `None`
/// answers from beUI's light tables.
pub fn tint(theme: Option<&Theme>, tone: StatusTone) -> Tint {
    let light;
    let scheme = match theme {
        Some(theme) => theme.scheme(),
        None => {
            light = color_scheme_light();
            &light
        }
    };
    let surface = opaque(scheme.surface);
    let (fill, border, ink_start) = match hue(theme, scheme, tone) {
        Some(hue) => (
            mix(surface, hue, FILL_MIX),
            mix(surface, hue, BORDER_MIX),
            hue,
        ),
        None => (
            over(scheme.surface_container, surface),
            scheme.outline_variant,
            opaque(scheme.on_surface_variant),
        ),
    };
    Tint {
        fill,
        border,
        ink: legible_ink(ink_start, opaque(scheme.on_surface), fill),
    }
}

/// The opaque hue `tone` derives from, or `None` for [`StatusTone::Neutral`],
/// which paints the muted surface roles instead.
fn hue(theme: Option<&Theme>, scheme: &ColorScheme, tone: StatusTone) -> Option<Color> {
    let tokens = BeuiTokens::resolve(theme);
    let hue = match tone {
        StatusTone::Neutral => return None,
        StatusTone::Info => scheme.primary_container,
        StatusTone::Success => tokens.success,
        StatusTone::Warning => tokens.warning,
        StatusTone::Danger => scheme.error,
    };
    Some(opaque(hue))
}

/// The first of `start`'s even steps toward `toward` (`toward` itself last)
/// that reads on `fill` at [`MIN_INK_CONTRAST`]. When even `toward` does not —
/// a custom scheme whose `on_surface` is too close to its surface — black or
/// white, whichever contrasts more: one of the two always reaches at least
/// √21 ≈ 4.58:1 against any opaque colour, so the floor holds for every scheme.
fn legible_ink(start: Color, toward: Color, fill: Color) -> Color {
    (0..=INK_STEPS)
        .map(|step| mix(start, toward, f32::from(step) / f32::from(INK_STEPS)))
        .find(|ink| contrast_ratio(*ink, fill) >= MIN_INK_CONTRAST)
        .unwrap_or_else(|| {
            let (black, white) = (Color::BLACK, Color::WHITE);
            if contrast_ratio(black, fill) >= contrast_ratio(white, fill) {
                black
            } else {
                white
            }
        })
}

/// `color` with its alpha forced to 1.
fn opaque(color: Color) -> Color {
    let c = color.components;
    Color::new([c[0], c[1], c[2], 1.0])
}

/// `top` composited over the opaque `base` (straight alpha), as an opaque
/// colour.
fn over(top: Color, base: Color) -> Color {
    let alpha = top.components[3];
    if alpha >= 1.0 {
        top
    } else {
        mix(base, top, alpha)
    }
}

/// The opaque colour `amount` of the way from `from` to `to`, per sRGB channel.
fn mix(from: Color, to: Color, amount: f32) -> Color {
    let (a, b) = (from.components, to.components);
    let lerp = |i: usize| a[i] + (b[i] - a[i]) * amount;
    Color::new([lerp(0), lerp(1), lerp(2), 1.0])
}

/// The WCAG contrast ratio between two colours, `(L1 + 0.05) / (L2 + 0.05)`
/// with `L1` the lighter — the formula frust-theme's own legibility check uses.
fn contrast_ratio(a: Color, b: Color) -> f64 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// WCAG relative luminance of `color`'s 8-bit sRGB channels.
fn relative_luminance(color: Color) -> f64 {
    let [r, g, b, _] = color.to_rgba8().to_u8_array();
    let linear = |channel: u8| {
        let c = f64::from(channel) / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::palette::{BEUI_DARK, BEUI_LIGHT};
    use frust::Brightness;

    const TONES: [StatusTone; 5] = [
        StatusTone::Neutral,
        StatusTone::Info,
        StatusTone::Success,
        StatusTone::Warning,
        StatusTone::Danger,
    ];

    fn themed(brightness: Brightness) -> Theme {
        Theme::builder(crate::theme())
            .brightness(brightness)
            .build()
    }

    #[test]
    fn every_tone_has_legible_ink_on_an_opaque_fill_in_light_and_dark() {
        for brightness in [Brightness::Light, Brightness::Dark] {
            let theme = themed(brightness);
            for tone in TONES {
                let t = tint(Some(&theme), tone);
                assert_eq!(t.fill.components[3], 1.0, "{tone:?} {brightness:?}");
                let ratio = contrast_ratio(t.ink, t.fill);
                assert!(
                    ratio >= MIN_INK_CONTRAST,
                    "{tone:?} {brightness:?}: {ratio:.2}"
                );
            }
        }
    }

    #[test]
    fn info_takes_the_accent_and_the_others_their_roles() {
        for (brightness, palette) in [
            (Brightness::Light, BEUI_LIGHT),
            (Brightness::Dark, BEUI_DARK),
        ] {
            let theme = themed(brightness);
            let scheme = theme.scheme();
            let tokens = BeuiTokens::beui();
            let pick = |tone| hue(Some(&theme), scheme, tone);
            assert_eq!(
                pick(StatusTone::Info),
                Some(palette.accent),
                "{brightness:?}"
            );
            assert_eq!(pick(StatusTone::Info), Some(scheme.primary_container));
            assert_eq!(pick(StatusTone::Success), Some(tokens.success));
            assert_eq!(pick(StatusTone::Warning), Some(tokens.warning));
            assert_eq!(pick(StatusTone::Danger), Some(scheme.error));
            assert_eq!(pick(StatusTone::Neutral), None);

            let info = tint(Some(&theme), StatusTone::Info);
            assert_eq!(info.fill, mix(scheme.surface, palette.accent, FILL_MIX));
            assert_eq!(info.border, mix(scheme.surface, palette.accent, BORDER_MIX));
        }
    }

    #[test]
    fn neutral_paints_the_muted_roles() {
        for brightness in [Brightness::Light, Brightness::Dark] {
            let theme = themed(brightness);
            let scheme = theme.scheme();
            let t = tint(Some(&theme), StatusTone::Neutral);
            assert_eq!(t.fill, scheme.surface_container, "{brightness:?}");
            assert_eq!(t.border, scheme.outline_variant, "{brightness:?}");
            // beUI's muted ink already clears the floor on its card.
            assert_eq!(t.ink, scheme.on_surface_variant, "{brightness:?}");
        }
    }

    #[test]
    fn the_tones_are_distinct_and_follow_brightness() {
        let light = themed(Brightness::Light);
        let dark = themed(Brightness::Dark);
        for (i, a) in TONES.iter().enumerate() {
            assert_ne!(
                tint(Some(&light), *a).fill,
                tint(Some(&dark), *a).fill,
                "{a:?}"
            );
            for b in &TONES[i + 1..] {
                assert_ne!(
                    tint(Some(&light), *a).fill,
                    tint(Some(&light), *b).fill,
                    "{a:?} {b:?}"
                );
            }
        }
    }

    #[test]
    fn no_theme_answers_from_the_light_tables() {
        let light = themed(Brightness::Light);
        for tone in TONES {
            assert_eq!(tint(None, tone), tint(Some(&light), tone), "{tone:?}");
        }
        assert_eq!(StatusTone::default(), StatusTone::Neutral);
    }

    #[test]
    fn a_theme_without_the_extension_still_reads() {
        // Not beUI's tables at all: the framework's neutral floor, with no
        // `BeuiTokens` attached.
        for brightness in [Brightness::Light, Brightness::Dark] {
            let theme = Theme::builder(Theme::neutral())
                .brightness(brightness)
                .build();
            for tone in TONES {
                let t = tint(Some(&theme), tone);
                assert_eq!(t.fill.components[3], 1.0);
                assert!(
                    contrast_ratio(t.ink, t.fill) >= MIN_INK_CONTRAST,
                    "{tone:?}"
                );
            }
        }
    }

    #[test]
    fn the_floor_holds_when_on_surface_itself_is_too_weak() {
        // A custom scheme whose on_surface is a mid grey close to its surface:
        // stepping toward it cannot reach 4.5:1, so the ink falls back to the
        // better of black and white.
        let grey = Color::from_rgb8(0x9a, 0x9a, 0x9a);
        let surface = Color::from_rgb8(0x80, 0x80, 0x80);
        let theme = Theme::builder(crate::theme())
            .brightness(Brightness::Light)
            .map_colors_light(|mut s| {
                s.surface = surface;
                s.on_surface = grey;
                s.on_surface_variant = grey;
                s
            })
            .build();
        for tone in TONES {
            let t = tint(Some(&theme), tone);
            assert!(
                contrast_ratio(t.ink, t.fill) >= MIN_INK_CONTRAST,
                "{tone:?}"
            );
        }
    }

    #[test]
    fn the_ink_steps_toward_on_surface_only_as_far_as_it_must() {
        // Warning's amber cannot read on its own light wash, so its ink is
        // darkened; on the same wash `on_surface` itself reads.
        let theme = themed(Brightness::Light);
        let scheme = theme.scheme();
        let t = tint(Some(&theme), StatusTone::Warning);
        assert_ne!(t.ink, BeuiTokens::beui().warning);
        assert_ne!(t.ink, scheme.on_surface);
        // One step less would fail the floor.
        let start = BeuiTokens::beui().warning;
        let steps: Vec<Color> = (0..INK_STEPS)
            .map(|s| {
                mix(
                    start,
                    scheme.on_surface,
                    f32::from(s) / f32::from(INK_STEPS),
                )
            })
            .collect();
        let at = steps.iter().position(|c| *c == t.ink).unwrap();
        assert!(at > 0);
        assert!(contrast_ratio(steps[at - 1], t.fill) < MIN_INK_CONTRAST);
    }
}
