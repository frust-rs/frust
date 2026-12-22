//! The `Text` widget: a leaf that lays out and paints a string.
//!
//! [`text`] is the declarative view-fn; it produces a [`TextView`] descriptor
//! that materialises into a retained [`TextWidget`]. The widget shapes its
//! content during the layout pass (via the shared `frust_text::TextContext`
//! threaded through [`LayoutCtx`]) and emits the resulting glyph runs during
//! paint.

use frust_core::accesskit::Role;
use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, InspectDetail, LayoutCtx, PaintCtx, PaintScene,
    SemanticsCtx, TextInspect, View, Widget,
};
use frust_text::{
    DecorationKind, FontFamily, FontStyle, FontWeight, LineHeight, LocaleStamp, OverflowWrap,
    TextAlign, TextContext, TextDecoration, TextLayout, TextOverflow, TextStyle,
};
use frust_theme::{Theme, TypeScale};
use kurbo::{Point, Size};
use peniko::Color;

/// Which themed color role a text's glyphs default to when no explicit
/// `.color()`/`.style()` was set and a theme is active.
///
/// A plain [`text`] defaults to [`ThemeTextColor::OnSurface`] (body text on the
/// app surface); a [`crate::Button`]'s label is built with
/// [`ThemeTextColor::OnPrimary`] so it reads correctly against the primary-filled
/// button. The role is only consulted when the color was *not* set explicitly —
/// an app-supplied `.color()` always wins (precedence: explicit > theme >
/// fallback). With no theme threaded in, the style's own color (black by default)
/// is the unthemed fallback.
///
/// Part of the widget-authoring toolkit — re-exported as
/// [`crate::authoring::ThemeTextColor`], which is the path a design system
/// outside this crate names it by.
// Every variant names an M3 "on_*" color role (`on_surface`/`on_primary`/
// `on_surface_variant`/`on_primary_container`) — the shared `On` prefix
// reflects the token vocabulary, not a naming smell.
#[allow(clippy::enum_variant_names)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeTextColor {
    /// `colors.on_surface` — the default for standalone/body text.
    OnSurface,
    /// `colors.on_primary` — a label painted over a `primary`-filled surface
    /// (used by [`crate::Button`]).
    OnPrimary,
    /// `colors.on_surface_variant` — a de-emphasized label/caption on the app
    /// surface (a navigation bar's unselected item labels, an app bar's
    /// trailing action slots).
    OnSurfaceVariant,
    /// `colors.on_primary_container` — a label painted over a
    /// `primary_container`-filled surface (an extended FAB's visible label).
    OnPrimaryContainer,
    /// `colors.error` — a label reading as a destructive/error action (used
    /// by [`crate::Button`]'s `ButtonStyle::Danger`).
    Error,
}

/// Which type-scale role a text's font FAMILY resolves from at layout, when
/// opted into with [`TextView::themed_family`] and a theme is active — one
/// variant per [`TypeScale`] slot (15 baseline roles plus their 15
/// `_emphasized` siblings).
///
/// Through `themed_family` only the family is taken from the role: size,
/// weight, line height and tracking stay whatever the text view itself set
/// ([`TextView::themed_type`] takes all five). Resolving it at layout
/// rather than at build is what lets a text follow a live theme swap — an app
/// rewriting its type scale's family repaints every opted-in run in the new
/// face on the next layout, the same way a themed [`ThemeTextColor`] follows a
/// brightness flip. An explicit [`TextView::family`]/[`TextView::style`] always
/// wins (precedence: explicit > theme > fallback); with no theme, or no role
/// set, the style's own family (`FontFamily::SystemUi` by default) is used
/// unchanged.
///
/// Part of the widget-authoring toolkit — re-exported as
/// [`crate::authoring::ThemeTextType`], which is the path a design system
/// outside this crate names it by.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeTextType {
    /// `type_scale.display_large`.
    DisplayLarge,
    /// `type_scale.display_medium`.
    DisplayMedium,
    /// `type_scale.display_small`.
    DisplaySmall,
    /// `type_scale.headline_large`.
    HeadlineLarge,
    /// `type_scale.headline_medium`.
    HeadlineMedium,
    /// `type_scale.headline_small`.
    HeadlineSmall,
    /// `type_scale.title_large`.
    TitleLarge,
    /// `type_scale.title_medium`.
    TitleMedium,
    /// `type_scale.title_small`.
    TitleSmall,
    /// `type_scale.body_large`.
    BodyLarge,
    /// `type_scale.body_medium`.
    BodyMedium,
    /// `type_scale.body_small`.
    BodySmall,
    /// `type_scale.label_large`.
    LabelLarge,
    /// `type_scale.label_medium`.
    LabelMedium,
    /// `type_scale.label_small`.
    LabelSmall,
    /// `type_scale.display_large_emphasized`.
    DisplayLargeEmphasized,
    /// `type_scale.display_medium_emphasized`.
    DisplayMediumEmphasized,
    /// `type_scale.display_small_emphasized`.
    DisplaySmallEmphasized,
    /// `type_scale.headline_large_emphasized`.
    HeadlineLargeEmphasized,
    /// `type_scale.headline_medium_emphasized`.
    HeadlineMediumEmphasized,
    /// `type_scale.headline_small_emphasized`.
    HeadlineSmallEmphasized,
    /// `type_scale.title_large_emphasized`.
    TitleLargeEmphasized,
    /// `type_scale.title_medium_emphasized`.
    TitleMediumEmphasized,
    /// `type_scale.title_small_emphasized`.
    TitleSmallEmphasized,
    /// `type_scale.body_large_emphasized`.
    BodyLargeEmphasized,
    /// `type_scale.body_medium_emphasized`.
    BodyMediumEmphasized,
    /// `type_scale.body_small_emphasized`.
    BodySmallEmphasized,
    /// `type_scale.label_large_emphasized`.
    LabelLargeEmphasized,
    /// `type_scale.label_medium_emphasized`.
    LabelMediumEmphasized,
    /// `type_scale.label_small_emphasized`.
    LabelSmallEmphasized,
}

impl ThemeTextType {
    /// The full [`TextStyle`] this role names in `scale` — what
    /// [`TextView::themed_family`] reads at layout to resolve an opted-in
    /// text's family, and the one mapping a design-system crate outside this
    /// one calls into directly instead of restating its own copy of the
    /// 30-arm role-to-slot table.
    pub fn style_in(self, scale: &TypeScale) -> &TextStyle {
        match self {
            Self::DisplayLarge => &scale.display_large,
            Self::DisplayMedium => &scale.display_medium,
            Self::DisplaySmall => &scale.display_small,
            Self::HeadlineLarge => &scale.headline_large,
            Self::HeadlineMedium => &scale.headline_medium,
            Self::HeadlineSmall => &scale.headline_small,
            Self::TitleLarge => &scale.title_large,
            Self::TitleMedium => &scale.title_medium,
            Self::TitleSmall => &scale.title_small,
            Self::BodyLarge => &scale.body_large,
            Self::BodyMedium => &scale.body_medium,
            Self::BodySmall => &scale.body_small,
            Self::LabelLarge => &scale.label_large,
            Self::LabelMedium => &scale.label_medium,
            Self::LabelSmall => &scale.label_small,
            Self::DisplayLargeEmphasized => &scale.display_large_emphasized,
            Self::DisplayMediumEmphasized => &scale.display_medium_emphasized,
            Self::DisplaySmallEmphasized => &scale.display_small_emphasized,
            Self::HeadlineLargeEmphasized => &scale.headline_large_emphasized,
            Self::HeadlineMediumEmphasized => &scale.headline_medium_emphasized,
            Self::HeadlineSmallEmphasized => &scale.headline_small_emphasized,
            Self::TitleLargeEmphasized => &scale.title_large_emphasized,
            Self::TitleMediumEmphasized => &scale.title_medium_emphasized,
            Self::TitleSmallEmphasized => &scale.title_small_emphasized,
            Self::BodyLargeEmphasized => &scale.body_large_emphasized,
            Self::BodyMediumEmphasized => &scale.body_medium_emphasized,
            Self::BodySmallEmphasized => &scale.body_small_emphasized,
            Self::LabelLargeEmphasized => &scale.label_large_emphasized,
            Self::LabelMediumEmphasized => &scale.label_medium_emphasized,
            Self::LabelSmallEmphasized => &scale.label_small_emphasized,
        }
    }
}

/// Where an opted-in themed family resolves from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FamilySource {
    /// The family of a type-scale slot ([`TextView::themed_family`]).
    Role(ThemeTextType),
    /// The theme's monospace family ([`TextView::themed_mono_family`]).
    Monospace,
}

/// A declarative description of a run of text.
///
/// Content does not read application state in v0 — the build closure interpolates the
/// string and hands the finished text in. Styling is applied with the
/// [`TextView::size`]/[`TextView::color`]/[`TextView::weight`]/
/// [`TextView::family`]/[`TextView::italic`]/[`TextView::letter_spacing`]/
/// [`TextView::line_height`]/[`TextView::align`] builder methods, or in bulk
/// with [`TextView::style`]. [`TextView::themed_role`] and
/// [`TextView::themed_family`] instead defer the color and the font family to
/// the active theme, resolved at layout; [`TextView::themed_type`] defers the
/// type-scale metrics with the family.
///
/// [`TextView::align`] positions each wrapped line within the layout's
/// width (centre/right-aligned paragraphs, not just the block's own
/// position within its parent). It applies to this static leaf only; a
/// live-edited `TextInput`'s text is always start-aligned — see
/// `frust_text::TextEditor`'s docs.
pub struct TextView {
    content: String,
    style: TextStyle,
    /// Whether the app set the glyph color explicitly (via `.color()`/`.style()`).
    /// When `false` and a theme is active, the color resolves from `role`; an
    /// explicit color always wins (explicit > theme > fallback).
    color_explicit: bool,
    /// The themed default color role used when `color_explicit` is `false`.
    role: ThemeTextColor,
    /// Whether the app set the font family explicitly (via
    /// `.family()`/`.style()`). When `true`, `family_source` is never consulted.
    family_explicit: bool,
    /// Whether the app set the font size explicitly (via `.size()`/`.style()`).
    /// When `false` and a theme carries a text scale, the default size (and an
    /// absolute line height and the letter spacing) is multiplied by
    /// `Theme::text_scale` at layout. An explicit size is never scaled: catalogs
    /// pass sizes already taken from the scaled type scale.
    size_explicit: bool,
    /// Whether the app set the weight explicitly (via `.weight()`/`.style()`);
    /// only consulted when `type_role` is set.
    weight_explicit: bool,
    /// Whether the app set the letter spacing explicitly (via
    /// `.letter_spacing()`/`.style()`); only consulted when `type_role` is set.
    tracking_explicit: bool,
    /// Whether the app set the line height explicitly (via
    /// `.line_height()`/`.style()`); only consulted when `type_role` is set.
    line_height_explicit: bool,
    /// The type-scale slot whose metrics and family apply under a theme, set
    /// via [`Self::themed_type`].
    type_role: Option<ThemeTextType>,
    /// Where the family resolves from at layout, set via
    /// [`Self::themed_family`] or [`Self::themed_mono_family`]. `None`
    /// (default) keeps the style's own family.
    family_source: Option<FamilySource>,
    /// The maximum number of lines to render, set via [`Self::max_lines`].
    /// `None` (default) is unbounded — today's behavior.
    max_lines: Option<usize>,
    /// How content past `max_lines` is handled, set via [`Self::overflow`].
    /// Only meaningful alongside `max_lines`; defaults to
    /// [`TextOverflow::Clip`], a no-op with no `max_lines` set.
    overflow: TextOverflow,
    /// The zero-based heading level, set via [`Self::heading`]. `None` (the
    /// default) publishes a static-text [`Role::Label`] node instead.
    heading: Option<usize>,
}

/// Create a text view rendering `content` with default styling (16px). Its glyph
/// color defaults to the active theme's `on_surface` role, falling back to black
/// when no theme is set; an explicit [`TextView::color`] overrides both.
pub fn text(content: impl Into<String>) -> TextView {
    TextView {
        content: content.into(),
        style: TextStyle::default(),
        color_explicit: false,
        role: ThemeTextColor::OnSurface,
        family_explicit: false,
        size_explicit: false,
        weight_explicit: false,
        tracking_explicit: false,
        line_height_explicit: false,
        type_role: None,
        family_source: None,
        max_lines: None,
        overflow: TextOverflow::default(),
        heading: None,
    }
}

impl TextView {
    /// Set the font size, in logical pixels. Marks the size as explicitly set,
    /// so the theme's text scale no longer applies to it.
    pub fn size(mut self, size: f32) -> Self {
        self.style.size = size;
        self.size_explicit = true;
        self
    }

    /// Set the glyph fill color. Marks the color as explicitly set, so it wins
    /// over any themed default (explicit > theme > fallback).
    pub fn color(mut self, color: Color) -> Self {
        self.style.color = color;
        self.color_explicit = true;
        self
    }

    /// Set the font weight.
    pub fn weight(mut self, weight: FontWeight) -> Self {
        self.style.weight = weight;
        self.weight_explicit = true;
        self
    }

    /// Set the font family (or fallback stack). Marks the family as explicitly
    /// set, so it wins over any [`Self::themed_family`] role.
    pub fn family(mut self, family: FontFamily) -> Self {
        self.style.family = family;
        self.family_explicit = true;
        self
    }

    /// Set the font style to italic.
    pub fn italic(mut self) -> Self {
        self.style.style = FontStyle::Italic;
        self
    }

    /// Set the extra spacing between letters, in logical pixels.
    pub fn letter_spacing(mut self, letter_spacing: f32) -> Self {
        self.style.letter_spacing = letter_spacing;
        self.tracking_explicit = true;
        self
    }

    /// Set the line height.
    pub fn line_height(mut self, line_height: LineHeight) -> Self {
        self.style.line_height = line_height;
        self.line_height_explicit = true;
        self
    }

    /// Set the paragraph alignment (start/center/end/left/right/justify).
    ///
    /// Only visible once the text wraps to more than one line under a
    /// bounded width — a single-line layout's width already equals the
    /// line's own content width, so every alignment renders identically to
    /// the default ([`TextAlign::Start`]).
    pub fn align(mut self, align: TextAlign) -> Self {
        self.style.align = align;
        self
    }

    /// Set what a word wider than the line does (CSS `overflow-wrap`).
    ///
    /// [`OverflowWrap::Normal`] (the default) lets an overlong token such as
    /// a URL overflow the line; [`OverflowWrap::Anywhere`] breaks it between
    /// characters so it wraps inside the available width.
    pub fn overflow_wrap(mut self, overflow_wrap: OverflowWrap) -> Self {
        self.style.overflow_wrap = overflow_wrap;
        self
    }

    /// Underline the text, using the font's own underline position and
    /// thickness. Keeps any line-through, colour and thickness already set.
    pub fn underline(mut self) -> Self {
        self.style.decoration.underline = true;
        self
    }

    /// Strike a line through the text, using the font's own strikeout
    /// position and thickness. Keeps any underline, colour and thickness
    /// already set.
    pub fn line_through(mut self) -> Self {
        self.style.decoration.line_through = true;
        self
    }

    /// Replace the text's decoration (underline, line-through, colour and
    /// thickness) wholesale.
    pub fn decoration(mut self, decoration: TextDecoration) -> Self {
        self.style.decoration = decoration;
        self
    }

    /// Tag the text with a BCP 47 locale (`"ja"`, `"th"`, `"zh-Hant"`): it
    /// steers font fallback, language-specific shaping and CJK line breaking.
    ///
    /// Unlike [`Self::style`], this touches only the locale, so the color,
    /// family and size keep resolving as if it had not been called.
    pub fn locale(mut self, locale: impl Into<String>) -> Self {
        self.style.locale = Some(locale.into());
        self
    }

    /// Set one OpenType feature (`font_feature(*b"tnum", 1)`, or
    /// `font_feature(*b"liga", 0)` to switch ligatures off), appended after
    /// any already set; a later setting of the same tag wins. A feature the
    /// resolved face lacks is ignored.
    pub fn font_feature(mut self, tag: [u8; 4], value: u16) -> Self {
        self.style.features.push((tag, value));
        self
    }

    /// Replace the OpenType feature settings with `features` (`(tag, value)`
    /// pairs, a later setting of the same tag wins).
    pub fn font_features(mut self, features: impl IntoIterator<Item = ([u8; 4], u16)>) -> Self {
        self.style.features = features.into_iter().collect();
        self
    }

    /// Use tabular (fixed-width) figures, the `tnum` feature: digits share one
    /// advance, so prices and timers do not jitter as they change. A face
    /// without tabular figures renders as before.
    pub fn tabular_figures(self) -> Self {
        self.font_feature(*b"tnum", 1)
    }

    /// Replace the whole style in one call. Treated as an explicit color,
    /// family, size, weight, letter spacing and line height choice (the
    /// supplied style carries its own of each), so it wins over the themed
    /// color default and any [`Self::themed_family`] or [`Self::themed_type`]
    /// role, and the theme's text scale does not apply to it.
    pub fn style(mut self, style: TextStyle) -> Self {
        self.style = style;
        self.color_explicit = true;
        self.family_explicit = true;
        self.size_explicit = true;
        self.weight_explicit = true;
        self.tracking_explicit = true;
        self.line_height_explicit = true;
        self
    }

    /// [`Self::style`], except that a style still carrying the default color
    /// ([`TextStyle::default`]'s) leaves the color to the themed role. Used by
    /// widgets that accept a caller's label style.
    pub(crate) fn style_keeping_role_color(mut self, style: TextStyle) -> Self {
        let sets_color = style_sets_color(&style);
        self = self.style(style);
        self.color_explicit = sets_color;
        self
    }

    /// Cap the rendered line count. Content past the limit is handled per
    /// [`Self::overflow`] (default [`TextOverflow::Clip`]: extra lines are
    /// dropped, nothing else changes). `0` renders nothing.
    pub fn max_lines(mut self, max_lines: usize) -> Self {
        self.max_lines = Some(max_lines);
        self
    }

    /// Set how content past [`Self::max_lines`] is handled. A no-op without
    /// `max_lines` set — there is nothing to overflow past.
    pub fn overflow(mut self, overflow: TextOverflow) -> Self {
        self.overflow = overflow;
        self
    }

    /// Publish this text as a heading at `level` (1 is the top level). Assistive
    /// technology reads it as a heading rather than as plain static text. A
    /// `level` of 0 is treated as 1. Visual rendering is unchanged.
    pub fn heading(mut self, level: usize) -> Self {
        self.heading = Some(level.max(1) - 1);
        self
    }

    /// Set the themed default color role used when no explicit color was set
    /// (e.g. [`crate::Button`] labels its text [`ThemeTextColor::OnPrimary`] so it
    /// reads against the primary-filled button).
    ///
    /// Part of the widget-authoring toolkit (see [`crate::authoring`]): it stays
    /// an inherent method here — an inherent impl cannot be added from another
    /// crate — while the role enum itself is re-exported from `authoring`.
    pub fn themed_role(mut self, role: ThemeTextColor) -> Self {
        self.role = role;
        self
    }

    /// Resolve the font family from the active theme's `type_scale` slot
    /// `role` at layout — the family only; size, weight, line height and
    /// tracking stay as this view sets them (see [`ThemeTextType`]).
    ///
    /// Opt-in: a text without it keeps its style's own family. An explicit
    /// [`Self::family`]/[`Self::style`] wins regardless of call order, and an
    /// explicit [`Self::color`] does not affect it — color and family resolve
    /// independently. With no theme threaded in, the style's own family is
    /// used unchanged.
    ///
    /// Part of the widget-authoring toolkit (see [`crate::authoring`]),
    /// alongside [`Self::themed_role`].
    pub fn themed_family(mut self, role: ThemeTextType) -> Self {
        self.family_source = Some(FamilySource::Role(role));
        self
    }

    /// Take size, weight, letter spacing, line height and family from the
    /// theme's `type_scale` slot `role` at layout; color still resolves through
    /// [`Self::themed_role`]. With no theme the view's style is used unchanged.
    ///
    /// Precedence is per field, in any call order: [`Self::size`],
    /// [`Self::weight`], [`Self::letter_spacing`], [`Self::line_height`],
    /// [`Self::family`], [`Self::themed_family`] and
    /// [`Self::themed_mono_family`] win over the slot for their own field, and
    /// [`Self::style`] wins for all. A size set alone keeps the slot's line
    /// height. Slot values already carry `Theme::text_scale` and are not
    /// scaled again; explicit values are never scaled.
    pub fn themed_type(mut self, role: ThemeTextType) -> Self {
        self.type_role = Some(role);
        self
    }

    /// Resolve the font family from the active theme's monospace family
    /// ([`Theme::monospace_family`]) at layout — the family only; size,
    /// weight, line height and tracking stay as this view sets them.
    ///
    /// Opt-in, with the same precedence as [`Self::themed_family`]: an
    /// explicit [`Self::family`]/[`Self::style`] wins regardless of call
    /// order, and with no theme threaded in the style's own family is used
    /// unchanged. A theme that attaches no `MonospaceFamily` resolves to the
    /// generic monospace family.
    ///
    /// Part of the widget-authoring toolkit (see [`crate::authoring`]).
    pub fn themed_mono_family(mut self) -> Self {
        self.family_source = Some(FamilySource::Monospace);
        self
    }
}

impl<State: 'static> View<State> for TextView {
    type Element = TextWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> TextWidget {
        TextWidget {
            content: self.content.clone(),
            style: self.style.clone(),
            color_explicit: self.color_explicit,
            role: self.role,
            family_explicit: self.family_explicit,
            size_explicit: self.size_explicit,
            weight_explicit: self.weight_explicit,
            tracking_explicit: self.tracking_explicit,
            line_height_explicit: self.line_height_explicit,
            type_role: self.type_role,
            family_source: self.family_source,
            max_lines: self.max_lines,
            overflow: self.overflow,
            heading: self.heading,
            layout: None,
            laid_out_max_width: None,
            laid_out_box_width: 0.0,
            inspect: None,
            laid_out_style: None,
            laid_out_locale_stamp: LocaleStamp::default(),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut TextWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.content != self.content {
            element.content = self.content.clone();
            element.layout = None; // invalidate the cached shaping
            flags |= ChangeFlags::LAYOUT;
        }
        if prev.style != self.style {
            element.style = self.style.clone();
            element.layout = None;
            flags |= ChangeFlags::LAYOUT;
        }
        // The themed default color feeds into shaping (the glyph brush is baked at
        // layout), so a change to the explicit-flag or role invalidates the cache.
        if prev.color_explicit != self.color_explicit || prev.role != self.role {
            element.color_explicit = self.color_explicit;
            element.role = self.role;
            element.layout = None;
            flags |= ChangeFlags::LAYOUT;
        }
        // The themed family is resolved at layout and shaped with, exactly like
        // the themed color above — a role change must reshape.
        if prev.family_explicit != self.family_explicit || prev.family_source != self.family_source
        {
            element.family_explicit = self.family_explicit;
            element.family_source = self.family_source;
            element.layout = None;
            flags |= ChangeFlags::LAYOUT;
        }
        // Whether the default size follows the theme's text scale is resolved
        // at layout, so a flip must reshape.
        if prev.size_explicit != self.size_explicit {
            element.size_explicit = self.size_explicit;
            element.layout = None;
            flags |= ChangeFlags::LAYOUT;
        }
        // The type-scale role and the flags deciding which of its fields apply
        // are resolved at layout too.
        if prev.type_role != self.type_role
            || prev.weight_explicit != self.weight_explicit
            || prev.tracking_explicit != self.tracking_explicit
            || prev.line_height_explicit != self.line_height_explicit
        {
            element.type_role = self.type_role;
            element.weight_explicit = self.weight_explicit;
            element.tracking_explicit = self.tracking_explicit;
            element.line_height_explicit = self.line_height_explicit;
            element.layout = None;
            flags |= ChangeFlags::LAYOUT;
        }
        // Truncation inputs feed into shaping the same way content/style do
        // (`layout_bounded` reshapes on overflow) — a change here must
        // invalidate the cache exactly like those.
        if prev.max_lines != self.max_lines || prev.overflow != self.overflow {
            element.max_lines = self.max_lines;
            element.overflow = self.overflow;
            element.layout = None;
            flags |= ChangeFlags::LAYOUT;
        }
        // The heading level only shapes the semantics node, never the layout,
        // so a change repaints (which republishes semantics) without relayout.
        if prev.heading != self.heading {
            element.heading = self.heading;
            flags |= ChangeFlags::PAINT;
        }
        flags
    }
}

/// Retained widget for [`TextView`]: caches the shaped [`TextLayout`] produced
/// during layout for reuse in paint.
pub struct TextWidget {
    content: String,
    style: TextStyle,
    /// Whether the app set the glyph color explicitly — see [`TextView`].
    color_explicit: bool,
    /// The themed default color role used when `color_explicit` is `false`.
    role: ThemeTextColor,
    /// Whether the app set the font family explicitly — see [`TextView`].
    family_explicit: bool,
    /// Whether the app set the font size explicitly — see [`TextView`].
    size_explicit: bool,
    /// Whether the app set the weight explicitly — see [`TextView`].
    weight_explicit: bool,
    /// Whether the app set the letter spacing explicitly — see [`TextView`].
    tracking_explicit: bool,
    /// Whether the app set the line height explicitly — see [`TextView`].
    line_height_explicit: bool,
    /// The type-scale role — see [`TextView::themed_type`].
    type_role: Option<ThemeTextType>,
    /// Where the family resolves from when `family_explicit` is `false` —
    /// see [`TextView::themed_family`] and [`TextView::themed_mono_family`].
    family_source: Option<FamilySource>,
    /// The maximum rendered line count — see [`TextView::max_lines`].
    max_lines: Option<usize>,
    /// How content past `max_lines` is handled — see [`TextView::overflow`].
    overflow: TextOverflow,
    /// The zero-based heading level — see [`TextView::heading`].
    heading: Option<usize>,
    /// `None` until the first layout pass, or after a content/style change
    /// invalidates it.
    layout: Option<TextLayout>,
    /// The `max_width` the cached [`layout`](Self::layout) was shaped/broken at.
    /// A layout pass with the same width, same effective style, and a live
    /// cache reuses the shaped layout instead of re-shaping — the fix for a
    /// verified defect where `layout` re-shaped unconditionally
    /// every pass (see [`Widget::layout`]).
    laid_out_max_width: Option<f32>,
    /// The box width `layout`'s lines are aligned across. The shaped lines
    /// are reused when only this changes: they are re-aligned, not re-shaped.
    laid_out_box_width: f32,
    /// Layout report from the last real layout, served by `inspect_detail`.
    inspect: Option<TextInspect>,
    /// The effective (themed-color- and themed-family-resolved) style the
    /// cached `layout` was shaped with. Compared alongside
    /// `laid_out_max_width` so a bare theme swap — which re-resolves the baked
    /// glyph color, and an opted-in family, at layout time without a view
    /// change — still forces a re-shape (the layout-time-baked contract, see
    /// `docs/CODE_STANDARDS.md` Theming).
    laid_out_style: Option<TextStyle>,
    /// The [`LocaleStamp`] read just before `layout` was shaped: the app's
    /// default locale picks the face for untagged text, so a change re-shapes
    /// without a view change.
    laid_out_locale_stamp: LocaleStamp,
}

impl TextWidget {
    /// The style to shape with: the app's style, with two independent themed
    /// substitutions when a theme is active — the color replaced by the
    /// [`ThemeTextColor`] role unless the color was set explicitly, and the
    /// family replaced by the [`ThemeTextType`] role's family when one was
    /// opted into and the family was not set explicitly. With no theme the
    /// app's style is returned unchanged, which is what keeps the unthemed
    /// path pixel-identical to a text that never opted in. Resolving here,
    /// during layout, is what lets both follow a live theme swap.
    fn effective_style(&self, theme: Option<&Theme>) -> TextStyle {
        if let (Some(role), Some(theme)) = (self.type_role, theme) {
            return self.type_role_style(role, theme);
        }
        resolve_style(
            &self.style,
            self.color_explicit,
            self.role,
            self.family_explicit,
            self.family_source,
            self.size_explicit,
            theme,
        )
    }

    /// The style the cached layout was shaped with.
    #[cfg(test)]
    pub(crate) fn laid_out_style(&self) -> Option<&TextStyle> {
        self.laid_out_style.as_ref()
    }

    /// [`Self::effective_style`] for a [`TextView::themed_type`] run under a
    /// theme: the slot's metrics fill every field the app did not set.
    fn type_role_style(&self, role: ThemeTextType, theme: &Theme) -> TextStyle {
        let slot = role.style_in(&theme.type_scale);
        let mut style = self.style.clone();
        if !self.size_explicit {
            style.size = slot.size;
        }
        if !self.weight_explicit {
            style.weight = slot.weight;
        }
        if !self.tracking_explicit {
            style.letter_spacing = slot.letter_spacing;
        }
        if !self.line_height_explicit {
            style.line_height = slot.line_height;
        }
        resolve_style(
            &style,
            self.color_explicit,
            self.role,
            self.family_explicit,
            self.family_source.or(Some(FamilySource::Role(role))),
            // The published type scale already carries the text scale, so the
            // size must not be scaled a second time.
            true,
            Some(theme),
        )
    }
}

/// Whether `style` names a color of its own, i.e. one other than
/// [`TextStyle::default`]'s.
pub(crate) fn style_sets_color(style: &TextStyle) -> bool {
    style.color != TextStyle::default().color
}

/// Resolve the style to shape with from an app style and its explicit-choice
/// flags, shared by [`TextWidget`] and the rich-text spans so both follow one
/// precedence (explicit > theme > fallback). With no theme the style is
/// returned unchanged. The scaled size lands in the returned style, so a
/// cache comparing it re-shapes on a scale change without a view change.
pub(crate) fn resolve_style(
    base: &TextStyle,
    color_explicit: bool,
    role: ThemeTextColor,
    family_explicit: bool,
    family_source: Option<FamilySource>,
    size_explicit: bool,
    theme: Option<&Theme>,
) -> TextStyle {
    let mut style = base.clone();
    let Some(theme) = theme else {
        return style;
    };
    if !color_explicit {
        let scheme = theme.scheme();
        style.color = match role {
            ThemeTextColor::OnSurface => scheme.on_surface,
            ThemeTextColor::OnPrimary => scheme.on_primary,
            ThemeTextColor::OnSurfaceVariant => scheme.on_surface_variant,
            ThemeTextColor::OnPrimaryContainer => scheme.on_primary_container,
            ThemeTextColor::Error => scheme.error,
        };
    }
    if !family_explicit && let Some(source) = family_source {
        style.family = match source {
            FamilySource::Role(role) => role.style_in(&theme.type_scale).family.clone(),
            FamilySource::Monospace => theme.monospace_family(),
        };
    }
    // Applied last, after color and family resolution.
    if !size_explicit {
        scale_default_size(&mut style, theme.text_scale());
    }
    style
}

/// Scale a default-sized style by the theme's text `factor` through the
/// shared `frust_theme::scale_style` routine. A factor of `1.0` (no text scale
/// attached) leaves the style untouched, which keeps unscaled output
/// byte-identical. The factor is the body-clamped one, so default-sized text
/// clamps as a body role.
pub(crate) fn scale_default_size(style: &mut TextStyle, factor: f32) {
    if factor == 1.0 {
        return;
    }
    *style = frust_theme::scale_style(style, factor);
}

/// Paint a shaped layout: underline rects, glyph runs, then line-through rects.
pub(crate) fn paint_layout(layout: &TextLayout, origin: Point, scene: &mut dyn PaintScene) {
    let rects = layout.decoration_rects(origin);
    let fill = |scene: &mut dyn PaintScene, kind: DecorationKind| {
        for d in rects.iter().filter(|d| d.kind == kind) {
            scene.fill_rect(
                Point::new(d.rect.x0, d.rect.y0),
                Size::new(d.rect.width(), d.rect.height()),
                d.color,
            );
        }
    };
    fill(scene, DecorationKind::Underline);
    for run in layout.to_scene_runs(origin) {
        scene.draw_glyph_run(run);
    }
    fill(scene, DecorationKind::LineThrough);
}

/// Builds the inspect report for a freshly laid-out run.
pub(crate) fn text_inspect(
    text: &str,
    layout: &TextLayout,
    max_lines: Option<usize>,
) -> TextInspect {
    TextInspect {
        text: text.to_owned(),
        laid_out: layout.size(),
        max_width: layout.max_width().map(f64::from),
        lines: layout.line_count(),
        max_lines,
        did_exceed_max_lines: layout.did_exceed_max_lines(),
        ellipsized: layout.is_ellipsized(),
        overflows_width: layout.overflows_width(),
    }
}

impl Widget for TextWidget {
    fn baseline(&self) -> Option<f64> {
        self.layout.as_ref().map(TextLayout::first_baseline)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        // Wrap to the available width when it is bounded (it is, under the
        // root's window-sized loose constraints); an unbounded max width means
        // "lay out on a single line per hard break".
        let max_width = {
            let w = bc.max().width;
            if w.is_finite() { Some(w as f32) } else { None }
        };
        // Resolve the themed color and family first so the theme borrow ends
        // before the (mutable) text-context borrow below.
        let style = self.effective_style(Theme::from_layout_ctx(ctx));

        // Reuse the cached shaped layout when nothing that affects shaping has
        // changed since the last pass. `layout` is `Some` only while content /
        // base style / color and family roles are unchanged (rebuild clears it
        // otherwise), so the remaining variables are the wrap width and the
        // effective (themed) style — both compared here. This is the fix for a
        // verified defect where every layout pass re-shaped unconditionally,
        // and it preserves the theme-swap contract: a live appearance flip
        // changes `style.color` (and a type-scale family swap changes an
        // opted-in `style.family`), which mismatches `laid_out_style` and
        // forces a re-shape even without a view change.
        // Read before shaping (see `LocaleStamp`). `None`: this cache keys on
        // the current generation even for a tagged style, as it always has.
        let locale_stamp = LocaleStamp::for_style(None);
        if let Some(cached) = &self.layout
            && self.laid_out_max_width == max_width
            && self.laid_out_style.as_ref() == Some(&style)
            && self.laid_out_locale_stamp == locale_stamp
        {
            let size = bc.constrain(cached.size());
            let box_width = size.width as f32;
            if self.laid_out_box_width != box_width {
                self.layout = Some(cached.aligned_to(box_width));
                self.laid_out_box_width = box_width;
            }
            return size;
        }

        let text_ctx = ctx.text_context::<TextContext>();
        let layout = text_ctx.layout_bounded(
            &self.content,
            &style,
            max_width,
            self.max_lines,
            self.overflow,
        );
        let size = bc.constrain(layout.size());
        // Lines are aligned across the break width; paint them across the
        // box this widget reports instead, so none lands outside it.
        let box_width = size.width as f32;
        self.inspect = Some(text_inspect(&self.content, &layout, self.max_lines));
        self.layout = Some(layout.aligned_to(box_width));
        self.laid_out_box_width = box_width;
        self.laid_out_max_width = max_width;
        self.laid_out_style = Some(style);
        self.laid_out_locale_stamp = locale_stamp;
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let Some(layout) = &self.layout else {
            return;
        };
        paint_layout(layout, ctx.origin(), scene);
    }

    fn inspect_detail(&self) -> Option<InspectDetail> {
        self.inspect.clone().map(InspectDetail::Text)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        match self.heading {
            // A heading: a Heading node whose accessible name is the content.
            Some(level) => {
                ctx.push_node(Role::Heading, |node| {
                    node.set_label(self.content.as_str());
                    node.set_level(level);
                });
            }
            // A static-text leaf: a Label node. accesskit guidance is that a
            // Role::Label node carries its text in `value` (not `label`), so a
            // screen reader announces the run's content.
            None => {
                ctx.push_node(Role::Label, |node| {
                    node.set_value(self.content.as_str());
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builder_methods_compose() {
        let view = text("x")
            .size(20.0)
            .weight(FontWeight::MEDIUM)
            .italic()
            .family(FontFamily::named("Inter"))
            .letter_spacing(2.0)
            .line_height(LineHeight::Absolute(30.0))
            .align(TextAlign::Center)
            .color(Color::from_rgb8(1, 2, 3))
            .max_lines(2)
            .overflow(frust_text::TextOverflow::Ellipsis);

        assert_eq!(view.style.size, 20.0);
        assert_eq!(view.style.weight, FontWeight::MEDIUM);
        assert_eq!(view.style.style, FontStyle::Italic);
        assert_eq!(view.style.family, FontFamily::named("Inter"));
        assert_eq!(view.style.letter_spacing, 2.0);
        assert_eq!(view.style.line_height, LineHeight::Absolute(30.0));
        assert_eq!(view.style.align, TextAlign::Center);
        assert_eq!(view.style.color, Color::from_rgb8(1, 2, 3));
        assert_eq!(view.max_lines, Some(2));
        assert_eq!(view.overflow, frust_text::TextOverflow::Ellipsis);
    }

    #[test]
    fn default_max_lines_and_overflow_are_unbounded_clip() {
        let view = text("x");
        assert_eq!(view.max_lines, None);
        assert_eq!(view.overflow, frust_text::TextOverflow::Clip);
    }

    #[test]
    fn bulk_style_setter_replaces_whole_style() {
        let custom = TextStyle::default().with_size(40.0);
        let view = text("x").style(custom.clone());
        assert_eq!(view.style, custom);
    }

    // --- Role-to-slot mapping ---

    /// Guards [`ThemeTextType::style_in`]'s 30-arm match against a
    /// copy-paste slip: each role, and no other, reads the slot it names.
    #[test]
    fn every_role_reads_its_own_type_scale_slot() {
        macro_rules! each_role {
            ($($role:ident => $slot:ident),+ $(,)?) => {$({
                let mut scale = TypeScale::neutral(&TextStyle::default());
                let probe = FontFamily::named(stringify!($slot));
                scale.$slot.family = probe.clone();
                assert_eq!(
                    ThemeTextType::$role.style_in(&scale).family,
                    probe,
                    "`{}` must read `{}`",
                    stringify!($role),
                    stringify!($slot)
                );
            })+};
        }
        each_role!(
            DisplayLarge => display_large,
            DisplayMedium => display_medium,
            DisplaySmall => display_small,
            HeadlineLarge => headline_large,
            HeadlineMedium => headline_medium,
            HeadlineSmall => headline_small,
            TitleLarge => title_large,
            TitleMedium => title_medium,
            TitleSmall => title_small,
            BodyLarge => body_large,
            BodyMedium => body_medium,
            BodySmall => body_small,
            LabelLarge => label_large,
            LabelMedium => label_medium,
            LabelSmall => label_small,
            DisplayLargeEmphasized => display_large_emphasized,
            DisplayMediumEmphasized => display_medium_emphasized,
            DisplaySmallEmphasized => display_small_emphasized,
            HeadlineLargeEmphasized => headline_large_emphasized,
            HeadlineMediumEmphasized => headline_medium_emphasized,
            HeadlineSmallEmphasized => headline_small_emphasized,
            TitleLargeEmphasized => title_large_emphasized,
            TitleMediumEmphasized => title_medium_emphasized,
            TitleSmallEmphasized => title_small_emphasized,
            BodyLargeEmphasized => body_large_emphasized,
            BodyMediumEmphasized => body_medium_emphasized,
            BodySmallEmphasized => body_small_emphasized,
            LabelLargeEmphasized => label_large_emphasized,
            LabelMediumEmphasized => label_medium_emphasized,
            LabelSmallEmphasized => label_small_emphasized,
        );
    }

    // --- Themed color resolution ---

    use frust_core::{BoxConstraints, LayoutCtx, PaintCtx, PaintScene, Widget};
    use frust_scene::GlyphRun;
    use frust_text::TextContext;
    use frust_theme::Theme;
    use kurbo::{Point, Size};
    use peniko::Brush;
    use std::any::Any;

    /// A recording scene that captures each glyph run's solid brush color.
    #[derive(Default)]
    struct GlyphRecorder {
        colors: Vec<Color>,
    }

    impl PaintScene for GlyphRecorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn draw_glyph_run(&mut self, run: GlyphRun) {
            if let Brush::Solid(color) = run.brush {
                self.colors.push(color);
            }
        }
    }

    /// Lay out and paint `view`, returning the brush color the single glyph run
    /// carried. `theme` is threaded into layout (where the glyph brush is baked)
    /// when `Some`.
    fn painted_color(view: TextView, theme: Option<&Theme>) -> Color {
        let mut widget = View::<()>::build(&view, &mut frust_core::BuildCtx::new(&mut 0u64));
        let mut tcx = TextContext::new();
        let theme_any = theme.map(|t| t as &dyn Any);
        let mut lctx = LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), theme_any);
        widget.layout(&mut lctx, &BoxConstraints::loose(Size::new(200.0, 100.0)));
        let mut rec = GlyphRecorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, Size::new(200.0, 100.0));
        widget.paint(&mut pctx, &mut rec);
        *rec.colors.first().expect("one glyph run painted")
    }

    /// The laid-out size of `view` under `theme` (or none).
    fn laid_out_size(view: TextView, theme: Option<&Theme>) -> Size {
        let mut widget = View::<()>::build(&view, &mut frust_core::BuildCtx::new(&mut 0u64));
        let mut tcx = TextContext::new();
        let theme_any = theme.map(|t| t as &dyn Any);
        let mut lctx = LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), theme_any);
        widget.layout(&mut lctx, &BoxConstraints::loose(Size::new(200.0, 400.0)))
    }

    fn scaled_theme(factor: f32) -> Theme {
        let base = Theme::neutral();
        let authored = base.type_scale.clone();
        base.with_text_scale(&authored, factor)
    }

    #[test]
    fn default_sized_text_scales_with_the_theme_text_scale() {
        let plain = laid_out_size(text("x"), Some(&scaled_theme(1.0)));
        let big = laid_out_size(text("x"), Some(&scaled_theme(1.5)));
        let ratio = big.height / plain.height;
        assert!(
            (ratio - 1.5).abs() < 0.1,
            "a 1.5 scale lays the line out 1.5x taller, got {ratio}"
        );
    }

    #[test]
    fn explicit_size_text_ignores_the_theme_text_scale() {
        let plain = laid_out_size(text("x").size(16.0), Some(&scaled_theme(1.0)));
        let big = laid_out_size(text("x").size(16.0), Some(&scaled_theme(1.5)));
        assert_eq!(plain, big);
        let styled = laid_out_size(
            text("x").style(TextStyle::new(16.0, Color::BLACK)),
            Some(&scaled_theme(1.5)),
        );
        assert_eq!(styled, plain);
    }

    #[test]
    fn size_builder_marks_size_explicit_but_family_and_color_builders_do_not() {
        assert!(!text("x").size_explicit);
        assert!(text("x").size(12.0).size_explicit);
        assert!(text("x").style(TextStyle::default()).size_explicit);
        let view = text("x")
            .color(Color::BLACK)
            .themed_family(ThemeTextType::BodyLarge)
            .italic()
            .weight(FontWeight::BOLD)
            .locale("ja");
        assert!(!view.size_explicit);
    }

    #[test]
    fn themed_family_text_without_a_size_still_scales() {
        let family = || text("x").themed_family(ThemeTextType::BodyLarge);
        let plain = laid_out_size(family(), Some(&scaled_theme(1.0)));
        let big = laid_out_size(family(), Some(&scaled_theme(1.5)));
        assert!(big.height > plain.height * 1.3);
    }

    /// A neutral theme whose `label_large` differs from the text default in
    /// all five properties `themed_type` takes.
    fn distinct_type_theme() -> Theme {
        let mut theme = Theme::neutral();
        let slot = &mut theme.type_scale.label_large;
        slot.size = 21.0;
        slot.weight = FontWeight::BOLD;
        slot.letter_spacing = 1.5;
        slot.line_height = LineHeight::Absolute(33.0);
        slot.family = FontFamily::named("Slot Face");
        theme
    }

    fn type_role_text() -> TextView {
        text("x").themed_type(ThemeTextType::LabelLarge)
    }

    fn effective(view: TextView, theme: Option<&Theme>) -> TextStyle {
        built(&view).effective_style(theme)
    }

    #[test]
    fn unthemed_themed_type_keeps_the_view_style() {
        assert_eq!(effective(type_role_text(), None), TextStyle::default());
        let sized = type_role_text().size(30.0);
        assert_eq!(effective(sized, None).size, 30.0);
    }

    #[test]
    fn themed_type_takes_all_five_slot_properties() {
        let theme = distinct_type_theme();
        let style = effective(type_role_text(), Some(&theme));
        let slot = &theme.type_scale.label_large;
        assert_eq!(style.size, slot.size);
        assert_eq!(style.weight, slot.weight);
        assert_eq!(style.letter_spacing, slot.letter_spacing);
        assert_eq!(style.line_height, slot.line_height);
        assert_eq!(style.family, slot.family);
        assert_eq!(style.color, theme.scheme().on_surface);
    }

    #[test]
    fn explicit_fields_win_over_the_type_role_one_by_one() {
        let theme = distinct_type_theme();
        let slot = theme.type_scale.label_large.clone();

        // Set before the opt-in: call order does not matter.
        let sized = effective(
            text("x").size(40.0).themed_type(ThemeTextType::LabelLarge),
            Some(&theme),
        );
        assert_eq!(sized.size, 40.0);
        assert_eq!(sized.weight, slot.weight);
        assert_eq!(sized.line_height, slot.line_height);

        let weighted = effective(type_role_text().weight(FontWeight::LIGHT), Some(&theme));
        assert_eq!(weighted.weight, FontWeight::LIGHT);
        assert_eq!(weighted.size, slot.size);

        let spaced = effective(
            type_role_text()
                .letter_spacing(4.0)
                .line_height(LineHeight::Absolute(50.0))
                .family(FontFamily::named("Own Face")),
            Some(&theme),
        );
        assert_eq!(spaced.letter_spacing, 4.0);
        assert_eq!(spaced.line_height, LineHeight::Absolute(50.0));
        assert_eq!(spaced.family, FontFamily::named("Own Face"));
        assert_eq!(spaced.size, slot.size);

        let own = TextStyle::new(12.0, Color::from_rgb8(1, 2, 3));
        let styled = effective(type_role_text().style(own.clone()), Some(&theme));
        assert_eq!(styled, own);
    }

    #[test]
    fn themed_family_wins_over_the_type_role_family() {
        let theme = distinct_type_theme();
        let view = type_role_text().themed_family(ThemeTextType::BodyLarge);
        let style = effective(view, Some(&theme));
        assert_eq!(style.family, theme.type_scale.body_large.family);
        assert_eq!(style.size, theme.type_scale.label_large.size);
    }

    #[test]
    fn themed_type_applies_the_text_scale_once() {
        let authored = Theme::neutral().type_scale.clone();
        let theme = Theme::neutral().with_text_scale(&authored, 1.5);
        let style = effective(type_role_text(), Some(&theme));
        assert_eq!(style.size, authored.label_large.size * 1.5);
        assert_eq!(style.size, theme.type_scale.label_large.size);
        assert_eq!(style.line_height, theme.type_scale.label_large.line_height);
        let sized = effective(type_role_text().size(20.0), Some(&theme));
        assert_eq!(sized.size, 20.0);
    }

    #[test]
    fn rebuild_reshapes_when_the_type_role_or_an_explicit_flag_changes() {
        let rebuilt = |prev: TextView, next: TextView| {
            let mut widget = built(&prev);
            View::<()>::rebuild(&next, &prev, &mut widget, &mut BuildCtx::new(&mut 0u64))
        };
        assert_eq!(rebuilt(text("x"), type_role_text()), ChangeFlags::LAYOUT);
        // Setting the default weight changes no style field, only the flag.
        assert_eq!(
            rebuilt(
                type_role_text(),
                type_role_text().weight(FontWeight::default())
            ),
            ChangeFlags::LAYOUT
        );
    }

    #[test]
    fn absolute_line_height_and_tracking_scale_with_a_default_size() {
        let mut style = TextStyle::new(16.0, Color::BLACK);
        style.line_height = LineHeight::Absolute(20.0);
        style.letter_spacing = 2.0;
        scale_default_size(&mut style, 1.5);
        assert_eq!(style.size, 24.0);
        assert_eq!(style.line_height, LineHeight::Absolute(30.0));
        assert_eq!(style.letter_spacing, 3.0);
        let mut relative = TextStyle::new(16.0, Color::BLACK);
        relative.line_height = LineHeight::FontSizeRelative(1.2);
        scale_default_size(&mut relative, 1.5);
        assert_eq!(relative.line_height, LineHeight::FontSizeRelative(1.2));
    }

    #[test]
    fn unthemed_text_keeps_black_default() {
        // Parity: with no theme threaded in, the glyph color is exactly the
        // TextStyle default (black) — unchanged from before the retrofit.
        assert_eq!(painted_color(text("x"), None), Color::BLACK);
    }

    #[test]
    fn themed_text_defaults_to_on_surface() {
        let theme = Theme::neutral();
        assert_eq!(
            painted_color(text("x"), Some(&theme)),
            theme.scheme().on_surface
        );
    }

    #[test]
    fn on_primary_role_resolves_to_on_primary() {
        let theme = Theme::neutral();
        let view = text("x").themed_role(ThemeTextColor::OnPrimary);
        assert_eq!(painted_color(view, Some(&theme)), theme.scheme().on_primary);
    }

    #[test]
    fn on_surface_variant_role_resolves_to_on_surface_variant() {
        let theme = Theme::neutral();
        let view = text("x").themed_role(ThemeTextColor::OnSurfaceVariant);
        assert_eq!(
            painted_color(view, Some(&theme)),
            theme.scheme().on_surface_variant
        );
    }

    #[test]
    fn on_primary_container_role_resolves_to_on_primary_container() {
        let theme = Theme::neutral();
        let view = text("x").themed_role(ThemeTextColor::OnPrimaryContainer);
        assert_eq!(
            painted_color(view, Some(&theme)),
            theme.scheme().on_primary_container
        );
    }

    #[test]
    fn error_role_resolves_to_error() {
        let theme = Theme::neutral();
        let view = text("x").themed_role(ThemeTextColor::Error);
        assert_eq!(painted_color(view, Some(&theme)), theme.scheme().error);
    }

    #[test]
    fn explicit_color_wins_over_theme() {
        // Precedence: an app-set `.color()` beats the themed default.
        let theme = Theme::neutral();
        let custom = Color::from_rgb8(1, 2, 3);
        assert_eq!(painted_color(text("x").color(custom), Some(&theme)), custom);
    }

    // --- First baseline ---

    fn built(view: &TextView) -> TextWidget {
        View::<()>::build(view, &mut frust_core::BuildCtx::new(&mut 0u64))
    }

    #[test]
    fn baseline_is_none_before_layout() {
        let widget = built(&text("Hello"));
        assert_eq!(widget.baseline(), None);
    }

    #[test]
    fn baseline_equals_layout_first_baseline() {
        let _slot = crate::test_support::LocaleSlotGuard::hold();
        let mut widget = built(&text("Hello").line_height(LineHeight::Absolute(40.0)));
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), None);
        widget.layout(&mut lctx, &BoxConstraints::loose(Size::new(200.0, 100.0)));
        let expected = widget.layout.as_ref().unwrap().first_baseline();
        assert_eq!(widget.baseline(), Some(expected));
        assert!(expected > 0.0);
    }

    #[test]
    fn baseline_unchanged_on_cached_relayout() {
        let _slot = crate::test_support::LocaleSlotGuard::hold();
        let mut widget = built(&text("Hello"));
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), None);
        let bc = BoxConstraints::loose(Size::new(200.0, 100.0));
        widget.layout(&mut lctx, &bc);
        let first = widget.baseline();
        widget.layout(&mut lctx, &bc);
        assert!(first.is_some());
        assert_eq!(widget.baseline(), first);
    }

    // --- Cached-shape reuse (the verified defect) ---

    #[test]
    fn unchanged_layout_pass_skips_reshaping_entirely() {
        let _slot = crate::test_support::LocaleSlotGuard::hold();
        // The verified defect: `TextWidget::layout` re-shaped on every pass. Now
        // an unchanged pass reuses the cached `TextLayout` WITHOUT touching the
        // text context at all — observable as the shape cache seeing exactly one
        // shape and, critically, zero further lookups (`hits == 0`). A non-zero
        // `hits` would mean the widget still called into the context and only
        // the frust-text cache saved it; `hits == 0` proves the widget-level
        // skip.
        let view = text("Hello from Frust");
        let mut widget = View::<()>::build(&view, &mut frust_core::BuildCtx::new(&mut 0u64));
        let mut tcx = TextContext::new();
        let bc = BoxConstraints::loose(Size::new(200.0, 100.0));
        {
            let mut lctx = LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), None);
            widget.layout(&mut lctx, &bc);
            widget.layout(&mut lctx, &bc);
            widget.layout(&mut lctx, &bc);
        }
        let stats = tcx.shape_cache_stats();
        assert_eq!(stats.shapes, 1, "shaping must run exactly once");
        assert_eq!(
            stats.hits, 0,
            "an unchanged layout pass must not consult the text context at all"
        );
        assert_eq!(stats.line_breaks, 0);
    }

    #[test]
    fn width_change_rebreaks_without_reshaping() {
        let _slot = crate::test_support::LocaleSlotGuard::hold();
        // A width change breaks the widget-level skip (the cached width differs),
        // so it re-lays-out through the context — but the frust-text shape cache
        // reuses the shaping and re-runs line-breaking only.
        let view = text("Hello from Frust, the pure Rust mobile UI toolkit");
        let mut widget = View::<()>::build(&view, &mut frust_core::BuildCtx::new(&mut 0u64));
        let mut tcx = TextContext::new();
        {
            let mut lctx = LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), None);
            widget.layout(&mut lctx, &BoxConstraints::loose(Size::new(200.0, 100.0)));
            widget.layout(&mut lctx, &BoxConstraints::loose(Size::new(120.0, 100.0)));
        }
        let stats = tcx.shape_cache_stats();
        assert_eq!(stats.shapes, 1, "the width change must not re-shape");
        assert_eq!(stats.line_breaks, 1, "the width change re-breaks once");
    }

    // --- inspect_detail layout report ---

    /// Lays `view` out at `width` and returns every text-run report in the tree.
    fn reports<V: View<()>>(
        root: &mut frust_core::RenderRoot<(), V>,
        width: f64,
    ) -> Vec<TextInspect> {
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(width, 400.0), &mut tcx as &mut dyn Any);
        root.inspect()
            .into_iter()
            .filter_map(|n| match n.detail {
                Some(InspectDetail::Text(t)) => Some(t),
                _ => None,
            })
            .collect()
    }

    fn report_of(mut view: impl FnMut() -> TextView, width: f64) -> TextInspect {
        let _slot = crate::test_support::LocaleSlotGuard::hold();
        let mut root: frust_core::RenderRoot<(), TextView> = frust_core::RenderRoot::new();
        root.rebuild(&mut |_: &mut ()| view(), &mut ());
        reports(&mut root, width).remove(0)
    }

    const PROSE: &str = "alpha beta gamma delta epsilon zeta eta theta iota kappa";

    #[test]
    fn wrapped_text_reports_its_line_count() {
        let r = report_of(|| text(PROSE), 120.0);
        assert!(r.lines >= 2, "{r:?}");
        assert_eq!(r.text, PROSE);
        assert_eq!(r.max_lines, None);
        assert!(!r.did_exceed_max_lines && !r.ellipsized && !r.overflows_width);
    }

    #[test]
    fn ellipsized_single_line_reports_the_cut() {
        let r = report_of(
            || text(PROSE).max_lines(1).overflow(TextOverflow::Ellipsis),
            120.0,
        );
        assert_eq!(r.lines, 1);
        assert!(r.did_exceed_max_lines && r.ellipsized, "{r:?}");
    }

    #[test]
    fn unbreakable_word_reports_width_overflow() {
        let r = report_of(
            || text("Supercalifragilisticexpialidocious").max_lines(1),
            40.0,
        );
        assert!(r.overflows_width && r.did_exceed_max_lines, "{r:?}");
        assert!(r.laid_out.width > r.max_width.expect("bounded"), "{r:?}");
    }

    #[test]
    fn detail_survives_a_cache_hit_and_updates_on_a_new_width() {
        let _slot = crate::test_support::LocaleSlotGuard::hold();
        let mut root: frust_core::RenderRoot<(), TextView> = frust_core::RenderRoot::new();
        root.rebuild(&mut |_: &mut ()| text(PROSE), &mut ());
        let first = reports(&mut root, 120.0).remove(0);
        let again = reports(&mut root, 120.0).remove(0);
        assert_eq!(first, again);
        let wide = reports(&mut root, 2000.0).remove(0);
        assert_eq!(wide.lines, 1);
        assert_ne!(first.max_width, wide.max_width);
    }

    /// The semantics nodes a bare `Text` view publishes, as `(role, label, value, level)`.
    /// One published node as `(role, label, value, level)`.
    type NodeRow = (Role, Option<String>, Option<String>, Option<usize>);

    fn text_nodes(mut build: impl FnMut() -> TextView) -> Vec<NodeRow> {
        let mut root: frust_core::RenderRoot<(), TextView> = frust_core::RenderRoot::new();
        let _slot = crate::test_support::LocaleSlotGuard::hold();
        root.rebuild(&mut |_: &mut ()| build(), &mut ());
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(200.0, 100.0), &mut tcx as &mut dyn Any);
        root.semantics()
            .nodes
            .iter()
            .filter(|(_, n)| n.role() != Role::Window)
            .map(|(_, n)| {
                (
                    n.role(),
                    n.label().map(str::to_owned),
                    n.value().map(str::to_owned),
                    n.level(),
                )
            })
            .collect()
    }

    #[test]
    fn heading_text_publishes_one_heading_node_with_zero_based_level() {
        let nodes = text_nodes(|| text("Settings").heading(2));
        assert_eq!(nodes.len(), 1, "{nodes:?}");
        let (role, label, value, level) = &nodes[0];
        assert_eq!(*role, Role::Heading);
        assert_eq!(label.as_deref(), Some("Settings"));
        assert_eq!(value.as_deref(), None);
        assert_eq!(*level, Some(1));
    }

    #[test]
    fn heading_level_zero_is_treated_as_the_top_level() {
        let nodes = text_nodes(|| text("Top").heading(0));
        assert_eq!(nodes[0].0, Role::Heading);
        assert_eq!(nodes[0].3, Some(0));
    }

    #[test]
    fn plain_text_still_publishes_a_label_value_node() {
        let nodes = text_nodes(|| text("Body copy"));
        assert_eq!(nodes.len(), 1, "{nodes:?}");
        let (role, label, value, level) = &nodes[0];
        assert_eq!(*role, Role::Label);
        assert_eq!(label.as_deref(), None);
        assert_eq!(value.as_deref(), Some("Body copy"));
        assert_eq!(*level, None);
    }

    #[test]
    fn changing_only_the_heading_level_advances_the_semantics_generation() {
        let mut root: frust_core::RenderRoot<(), TextView> = frust_core::RenderRoot::new();
        root.rebuild(&mut |_: &mut ()| text("Title").heading(1), &mut ());
        let before = root.semantics_generation();
        root.rebuild(&mut |_: &mut ()| text("Title").heading(2), &mut ());
        assert!(root.semantics_generation() > before);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Heading)
            .expect("the heading node");
        assert_eq!(node.level(), Some(1));
    }

    #[test]
    fn button_label_reports_through_inspect_but_not_semantics() {
        let _slot = crate::test_support::LocaleSlotGuard::hold();
        let mut root: frust_core::RenderRoot<(), crate::ButtonView<()>> =
            frust_core::RenderRoot::new();
        root.rebuild(
            &mut |_: &mut ()| crate::button::<(), _>("Supercalifragilisticexpialidocious", |_| {}),
            &mut (),
        );
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(40.0, 100.0), &mut tcx as &mut dyn Any);
        let nodes = root.inspect();
        let label = nodes
            .iter()
            .find(|n| n.type_name.contains("TextWidget"))
            .expect("label pod listed");
        let parent = nodes
            .iter()
            .find(|n| Some(n.id) == label.parent)
            .expect("parent");
        assert!(parent.type_name.contains("Button"), "{}", parent.type_name);
        assert!(matches!(&label.detail, Some(InspectDetail::Text(t)) if t.overflows_width));
        let update = root.semantics();
        assert!(
            update
                .nodes
                .iter()
                .all(|(_, n)| n.role() != frust_core::accesskit::Role::Label),
            "the label stays out of semantics"
        );
    }

    #[test]
    fn text_inside_either_and_shortcuts_reports_detail() {
        let _slot = crate::test_support::LocaleSlotGuard::hold();
        let mut root = frust_core::RenderRoot::new();
        root.rebuild(
            &mut |_: &mut ()| crate::either(true, || text(PROSE), || text("other")),
            &mut (),
        );
        assert_eq!(reports(&mut root, 120.0).len(), 1);
        let mut root = frust_core::RenderRoot::new();
        root.rebuild(
            &mut |_: &mut ()| crate::shortcuts::<(), _>(text(PROSE)),
            &mut (),
        );
        assert_eq!(reports(&mut root, 120.0).len(), 1);
    }

    // --- Paragraph alignment, end-to-end through the widget ---

    /// Builds, lays out, and paints `view` at `bc`, returning the painted
    /// glyph runs (unlike [`painted_color`], which discards everything but
    /// the brush).
    fn painted_runs(view: TextView, bc: BoxConstraints) -> Vec<GlyphRun> {
        let mut widget = View::<()>::build(&view, &mut frust_core::BuildCtx::new(&mut 0u64));
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), None);
        widget.layout(&mut lctx, &bc);
        let mut rec = GlyphRunRecorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, bc.max());
        widget.paint(&mut pctx, &mut rec);
        rec.runs
    }

    /// A recording scene that captures every painted glyph run in full
    /// (unlike [`GlyphRecorder`], which keeps only the brush color).
    #[derive(Default)]
    struct GlyphRunRecorder {
        runs: Vec<GlyphRun>,
    }

    impl PaintScene for GlyphRunRecorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn draw_glyph_run(&mut self, run: GlyphRun) {
            self.runs.push(run);
        }
    }

    /// Groups `runs`' glyphs by line (glyphs on the same line share a `y` —
    /// `frust_text`'s coordinate contract) and returns each line's minimum
    /// `x` (its rendered left edge), in line order.
    fn line_min_x(runs: &[GlyphRun]) -> Vec<f32> {
        let mut by_y: Vec<(f32, f32)> = Vec::new();
        for run in runs {
            for g in &run.glyphs {
                match by_y.iter_mut().find(|(y, _)| (*y - g.y).abs() < 0.01) {
                    Some((_, min_x)) => *min_x = min_x.min(g.x),
                    None => by_y.push((g.y, g.x)),
                }
            }
        }
        by_y.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        by_y.into_iter().map(|(_, x)| x).collect()
    }

    #[test]
    fn text_view_align_centers_and_right_aligns_wrapped_lines() {
        // The end-to-end path the finding names: `Align(CENTER, text(..))`
        // must actually centre every line, not just the block. Asserts on
        // per-line origins (via the painted glyph runs), not on the style
        // merely being set.
        let content = "A\nBBBBBBBBBB";
        let bc = BoxConstraints::loose(Size::new(400.0, 200.0));

        let start_x = line_min_x(&painted_runs(text(content), bc));
        let center_x = line_min_x(&painted_runs(text(content).align(TextAlign::Center), bc));
        let right_x = line_min_x(&painted_runs(text(content).align(TextAlign::Right), bc));

        assert_eq!(start_x.len(), 2, "expected two hard-broken lines");
        assert_eq!(center_x.len(), 2);
        assert_eq!(right_x.len(), 2);

        assert!(
            start_x[0].abs() < 0.5 && start_x[1].abs() < 0.5,
            "default (start) alignment must hug the left edge: {start_x:?}"
        );
        assert!(
            center_x[0] > center_x[1] + 1.0,
            "the shorter line must center further right than the longer one: {center_x:?}"
        );
        assert!(
            right_x[0] > right_x[1] + 1.0,
            "the shorter line's right-aligned left edge must sit further right: {right_x:?}"
        );
    }

    // --- Alignment is relative to the widget's reported box ---

    fn lay_out_widget(widget: &mut TextWidget, tcx: &mut TextContext, bc: BoxConstraints) -> Size {
        let mut lctx = LayoutCtx::with_resources(Some(tcx as &mut dyn Any), None);
        widget.layout(&mut lctx, &bc)
    }

    fn paint_widget(widget: &mut TextWidget, size: Size) -> Vec<GlyphRun> {
        let mut rec = GlyphRunRecorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, size);
        widget.paint(&mut pctx, &mut rec);
        rec.runs
    }

    /// The painted glyphs' smallest and largest pen x, run transform included.
    fn x_extent(runs: &[GlyphRun]) -> (f32, f32) {
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for run in runs {
            let dx = run.transform.translation().x as f32;
            for g in &run.glyphs {
                lo = lo.min(dx + g.x);
                hi = hi.max(dx + g.x);
            }
        }
        (lo, hi)
    }

    const SHIFTED: [TextAlign; 3] = [TextAlign::End, TextAlign::Right, TextAlign::Center];

    fn loose_400() -> BoxConstraints {
        BoxConstraints::loose(Size::new(400.0, 200.0))
    }

    fn tight_400() -> BoxConstraints {
        BoxConstraints::tight(Size::new(400.0, 200.0))
    }

    #[test]
    fn shifted_alignment_paints_inside_the_reported_box_under_loose_constraints() {
        for align in SHIFTED {
            let mut widget = built(&text("short").align(align));
            let mut tcx = TextContext::new();
            let size = lay_out_widget(&mut widget, &mut tcx, loose_400());
            assert!(size.width < 200.0, "{align:?}: box {size:?}");
            let (lo, hi) = x_extent(&paint_widget(&mut widget, size));
            assert!(lo >= -0.5, "{align:?}: glyphs start at {lo}");
            assert!(
                hi <= size.width as f32 + 0.5,
                "{align:?}: glyphs reach {hi}, box {}",
                size.width
            );
        }
    }

    #[test]
    fn shifted_alignment_under_tight_width_aligns_across_the_tight_width() {
        for align in SHIFTED {
            let mut tcx = TextContext::new();
            let mut probe = built(&text("short"));
            let line = lay_out_widget(&mut probe, &mut tcx, loose_400()).width as f32;

            let mut widget = built(&text("short").align(align));
            let size = lay_out_widget(&mut widget, &mut tcx, tight_400());
            assert_eq!(size.width, 400.0);
            let (lo, _) = x_extent(&paint_widget(&mut widget, size));
            let want = match align {
                TextAlign::Center => (400.0 - line) / 2.0,
                _ => 400.0 - line,
            };
            assert!((lo - want).abs() < 0.5, "{align:?}: {lo} vs {want}");
        }
    }

    #[test]
    fn end_alignment_of_two_lines_under_loose_constraints_meets_the_box_edges() {
        let mut widget = built(&text("A\nBBBBBBBBBB").align(TextAlign::End));
        let mut tcx = TextContext::new();
        let size = lay_out_widget(&mut widget, &mut tcx, loose_400());
        let runs = paint_widget(&mut widget, size);
        let starts = line_min_x(&runs);
        assert_eq!(starts.len(), 2);
        assert!(starts[1].abs() < 0.5, "widest line starts at 0: {starts:?}");
        assert!(starts[0] > 1.0, "the short line sits right: {starts:?}");

        let a_width = {
            let mut one = built(&text("A"));
            lay_out_widget(&mut one, &mut tcx, loose_400()).width as f32
        };
        assert!(
            (starts[0] + a_width - size.width as f32).abs() < 0.5,
            "the short line ends at the right edge {}: {starts:?}",
            size.width
        );
    }

    #[test]
    fn justify_under_loose_constraints_stretches_lines_across_the_box() {
        let content = "Alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi \
                       omicron pi rho sigma tau upsilon phi chi psi omega alpha beta gamma delta \
                       epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma";
        let mut widget = built(&text(content).align(TextAlign::Justify));
        let mut tcx = TextContext::new();
        let size = lay_out_widget(&mut widget, &mut tcx, loose_400());
        let box_w = size.width as f32;
        assert!(box_w <= 400.0, "box {box_w}");

        let runs = paint_widget(&mut widget, size);
        let mut lines: Vec<(f32, f32, f32)> = Vec::new();
        for run in &runs {
            let dx = run.transform.translation().x as f32;
            for g in &run.glyphs {
                let x = dx + g.x;
                match lines.iter_mut().find(|(y, ..)| (*y - g.y).abs() < 0.01) {
                    Some((_, lo, hi)) => {
                        *lo = lo.min(x);
                        *hi = hi.max(x);
                    }
                    None => lines.push((g.y, x, x)),
                }
            }
        }
        lines.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        assert!(lines.len() >= 3, "expected a wrapped paragraph: {lines:?}");

        // The box is the widest line, not the offered width.
        let mut probe = built(&text(content));
        let natural = lay_out_widget(&mut probe, &mut tcx, loose_400()).width as f32;
        assert!(
            (box_w - natural).abs() < 0.5,
            "box {box_w} vs widest {natural}"
        );

        let (last, body) = lines.split_last().unwrap();
        for (y, lo, hi) in body {
            assert!(
                *lo >= -0.5 && *hi <= box_w + 0.5,
                "line {y}: {lo}..{hi} in {box_w}"
            );
        }
        let tail = |hi: f32| box_w - hi;
        for (y, _, hi) in body {
            // The last glyph's pen x sits one glyph advance inside the edge.
            assert!(
                tail(*hi) < 20.0,
                "line {y} stops {} short of {box_w}",
                tail(*hi)
            );
        }
        assert!(
            tail(last.2) > tail(body[0].2) + 1.0,
            "the final line stays unstretched: {lines:?}"
        );
    }

    #[test]
    fn a_loose_then_tight_pass_realigns_without_serving_stale_offsets() {
        for align in SHIFTED {
            let mut tcx = TextContext::new();
            let mut widget = built(&text("short").align(align));
            let loose = lay_out_widget(&mut widget, &mut tcx, loose_400());
            let (lo, _) = x_extent(&paint_widget(&mut widget, loose));
            assert!(lo.abs() < 0.5, "{align:?}: loose start {lo}");

            let tight = lay_out_widget(&mut widget, &mut tcx, tight_400());
            let (lo, _) = x_extent(&paint_widget(&mut widget, tight));
            let mut fresh = built(&text("short").align(align));
            let fresh_size = lay_out_widget(&mut fresh, &mut tcx, tight_400());
            let (want, _) = x_extent(&paint_widget(&mut fresh, fresh_size));
            assert!(lo > 1.0, "{align:?}: tight pass painted at {lo}");
            assert!((lo - want).abs() < 0.01, "{align:?}: {lo} vs {want}");
        }
    }

    #[test]
    fn a_tight_then_loose_pass_realigns_without_serving_stale_offsets() {
        for align in SHIFTED {
            let mut tcx = TextContext::new();
            let mut widget = built(&text("short").align(align));
            lay_out_widget(&mut widget, &mut tcx, tight_400());
            let loose = lay_out_widget(&mut widget, &mut tcx, loose_400());
            let (lo, hi) = x_extent(&paint_widget(&mut widget, loose));
            assert!(lo >= -0.5, "{align:?}: {lo}");
            assert!(hi <= loose.width as f32 + 0.5, "{align:?}: {hi}");
        }
    }

    #[test]
    fn start_alignment_under_loose_constraints_hugs_the_left_edge() {
        let mut widget = built(&text("short"));
        let mut tcx = TextContext::new();
        let size = lay_out_widget(&mut widget, &mut tcx, loose_400());
        let (lo, _) = x_extent(&paint_widget(&mut widget, size));
        assert!(lo.abs() < 0.01, "{lo}");
    }

    #[test]
    fn end_aligned_text_in_an_end_aligned_wrap_paints_inside_its_own_rect() {
        use crate::{WrapAlignment, wrap};
        let view = wrap::<()>()
            .alignment(WrapAlignment::End)
            .child(text("caption").align(TextAlign::End));
        let mut w = View::<()>::build(&view, &mut frust_core::BuildCtx::new(&mut 0u64));
        let mut tcx = TextContext::new();
        let bc = tight_400();
        let size = {
            let mut lctx = LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), None);
            w.layout(&mut lctx, &bc)
        };
        let mut rec = GlyphRunRecorder::default();
        w.paint(&mut PaintCtx::new(Point::ZERO, size), &mut rec);
        let (lo, hi) = x_extent(&rec.runs);
        // The text is narrower than the wrap and sits at its right edge: its
        // glyphs must stay inside that box rather than run past 400.
        assert!(lo > 100.0 && lo < 400.0, "{lo}");
        assert!(hi <= 400.5, "glyphs run past the parent: {hi}");
    }

    #[test]
    fn overflow_wrap_anywhere_wraps_an_overlong_token() {
        let content = "a1b2c3d4e5f6a7b8c9d0a1b2c3d4e5f6a7b8c9d0";
        let bc = BoxConstraints::loose(Size::new(100.0, 400.0));

        let normal = line_min_x(&painted_runs(text(content), bc));
        let anywhere = line_min_x(&painted_runs(
            text(content).overflow_wrap(OverflowWrap::Anywhere),
            bc,
        ));

        assert_eq!(normal.len(), 1, "the unbroken token overflows one line");
        assert!(
            anywhere.len() > 1,
            "Anywhere must break the token across lines: {anywhere:?}"
        );
    }

    #[test]
    fn feature_builders_fill_the_style_without_marking_color_or_family_explicit() {
        let view = text("x").font_feature(*b"liga", 0).tabular_figures();
        assert_eq!(view.style.features, vec![(*b"liga", 0), (*b"tnum", 1)]);
        assert!(!view.color_explicit);
        assert!(!view.family_explicit);
        let replaced = view.font_features([(*b"smcp", 1)]);
        assert_eq!(replaced.style.features, vec![(*b"smcp", 1)]);
    }

    /// Geist carries `tnum`; the same face the shaper's own tests use.
    const GEIST: &[u8] = include_bytes!("../../../plugins/beui/fonts/geist/Geist-Variable.ttf");

    #[test]
    fn tabular_figures_reach_the_shaped_layout() {
        let slot = crate::test_support::LocaleSlotGuard::hold();
        let mut tcx = TextContext::new();
        tcx.register_fonts(GEIST.to_vec())
            .expect("the Geist test face registers");
        // The x of the last of four digits is three digit advances.
        let mut last_x = |content: &str, tabular: bool| {
            let mut view = text(content).family(FontFamily::named("Geist"));
            if tabular {
                view = view.tabular_figures();
            }
            let runs = painted_runs_in(&view, None, &mut tcx);
            runs.iter().flat_map(|r| r.glyphs.iter()).last().unwrap().x
        };
        let (tab_ones, tab_eights) = (last_x("1111", true), last_x("8888", true));
        let (ones, eights) = (last_x("1111", false), last_x("8888", false));
        assert_eq!(tab_ones, tab_eights);
        assert_ne!(ones, eights);
        drop(slot);
    }

    #[test]
    fn locale_builder_tags_the_style_without_marking_color_or_family_explicit() {
        let view = text("x").locale("ja");
        assert_eq!(view.style.locale.as_deref(), Some("ja"));
        assert!(!view.color_explicit);
        assert!(!view.family_explicit);
    }

    // --- max_lines / TextOverflow, end-to-end through the widget ---

    use frust_text::TextOverflow;

    #[test]
    fn max_lines_truncates_wrapped_content_to_one_line() {
        let content = "Hello from Frust, the pure Rust mobile UI toolkit";
        let bc = BoxConstraints::loose(Size::new(80.0, 200.0));

        let unbounded = line_min_x(&painted_runs(text(content), bc));
        assert!(
            unbounded.len() > 1,
            "fixture sanity: expected this phrase to wrap at 80px, got {} line(s)",
            unbounded.len()
        );

        let bounded = line_min_x(&painted_runs(
            text(content).max_lines(1).overflow(TextOverflow::Ellipsis),
            bc,
        ));
        assert_eq!(
            bounded.len(),
            1,
            "max_lines(1) must render exactly one line"
        );
    }

    #[test]
    fn clip_overflow_also_drops_extra_lines() {
        // Clip is the default overflow — `.max_lines()` alone must already
        // cap the rendered line count, with no `.overflow()` call needed.
        let content = "Hello from Frust, the pure Rust mobile UI toolkit";
        let bc = BoxConstraints::loose(Size::new(80.0, 200.0));

        let clipped = line_min_x(&painted_runs(text(content).max_lines(1), bc));
        assert_eq!(clipped.len(), 1);
    }

    #[test]
    fn changing_max_lines_between_rebuilds_invalidates_the_cached_shape() {
        // `TextWidget::layout`'s fast path skips reshaping when nothing that
        // affects shaping changed; `max_lines`/`overflow` must be wired into
        // that invalidation the same way content/style already are, or a
        // rebuild that only changes the line cap would keep painting the
        // stale (differently-truncated) layout.
        let content = "Hello from Frust, the pure Rust mobile UI toolkit";
        let bc = BoxConstraints::loose(Size::new(80.0, 200.0));

        let view_a = text(content).max_lines(1).overflow(TextOverflow::Ellipsis);
        let mut widget = View::<()>::build(&view_a, &mut frust_core::BuildCtx::new(&mut 0u64));
        {
            let mut tcx = TextContext::new();
            let mut lctx = LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), None);
            widget.layout(&mut lctx, &bc);
        }

        let view_b = text(content).max_lines(2).overflow(TextOverflow::Ellipsis);
        View::<()>::rebuild(
            &view_b,
            &view_a,
            &mut widget,
            &mut frust_core::BuildCtx::new(&mut 0u64),
        );

        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), None);
        widget.layout(&mut lctx, &bc);
        let mut rec = GlyphRunRecorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, bc.max());
        widget.paint(&mut pctx, &mut rec);
        assert_eq!(
            line_min_x(&rec.runs).len(),
            2,
            "the rebuild must have re-shaped against the new max_lines(2), \
             not replayed the max_lines(1) cache"
        );
    }

    #[test]
    fn a_default_locale_change_invalidates_the_cached_shape() {
        // The slot is process-global: the guard serialises this writer against the
        // shape-count tests and restores the prior default even if an assertion panics.
        let _slot = crate::test_support::LocaleSlotGuard::hold();
        let bc = BoxConstraints::loose(Size::new(200.0, 200.0));
        let view = text("\u{76f4}");
        let mut widget = View::<()>::build(&view, &mut frust_core::BuildCtx::new(&mut 0u64));
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), None);
        widget.layout(&mut lctx, &bc);
        let before = frust_text::default_locale_generation();
        frust_text::set_default_locale(Some("ja"));
        let after = frust_text::default_locale_generation();
        assert_ne!(before, after);
        let stale = widget.laid_out_locale_stamp;
        assert!(
            !stale.is_current(None),
            "the change stales the stored stamp"
        );
        widget.layout(&mut lctx, &bc);
        let laid_out = widget.laid_out_locale_stamp;
        assert_eq!(
            laid_out,
            LocaleStamp::for_style(None),
            "the layout re-ran under the new default"
        );
    }

    // --- Theme-swap regression ---
    //
    // `effective_style` (above) resolves the themed color at LAYOUT time and
    // bakes it into the cached `TextLayout`'s glyph brush; `paint` only replays
    // the cached layout. Every shell calls layout unconditionally every frame
    // (none gates on `RenderRoot::take_change_flags` today — see
    // `frust_core::app`'s doc comment on that seam), so a bare `set_theme`
    // with no view change must still repaint with the new theme's color. This
    // test drives that exact shell contract end-to-end through a real
    // `RenderRoot` and is deliberately independent of the `set_theme`
    // change-flags fix in `frust-core::app` — temporarily reverting that fix
    // must not break this test, since it never consults `take_change_flags`.
    #[test]
    fn theme_swap_with_no_view_change_repaints_new_glyph_color() {
        use frust_core::{FrameTime, RenderRoot};

        fn logic(_state: &mut ()) -> TextView {
            text("label").themed_role(ThemeTextColor::OnPrimary)
        }

        let mut root: RenderRoot<(), TextView> = RenderRoot::new();
        let mut state = ();

        let mut theme_a = Theme::neutral();
        theme_a.brightness = frust_theme::Brightness::Light;
        let color_a = theme_a.scheme().on_primary;
        root.set_theme(Box::new(theme_a));
        root.rebuild(&mut logic, &mut state);

        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(200.0, 100.0), &mut tcx as &mut dyn Any);
        let mut rec = GlyphRecorder::default();
        root.paint(&mut rec, FrameTime::ZERO);
        assert_eq!(
            *rec.colors.first().expect("glyph run painted"),
            color_a,
            "sanity: first paint reflects theme A's on_primary role"
        );

        // Swap to a theme whose on_primary genuinely differs (dark scheme), with
        // NO view change (same `logic`, so `rebuild` diffs identical views) —
        // mirroring a live appearance flip. Every shell re-lays-out/repaints
        // unconditionally on the next frame regardless of `rebuild`'s own
        // ChangeFlags, so drive layout/paint again here without a view change.
        let mut theme_b = Theme::neutral();
        theme_b.brightness = frust_theme::Brightness::Dark;
        let color_b = theme_b.scheme().on_primary;
        assert_ne!(
            color_a, color_b,
            "fixture sanity: themes must actually differ"
        );
        root.set_theme(Box::new(theme_b));

        root.layout_with_text(Size::new(200.0, 100.0), &mut tcx as &mut dyn Any);
        let mut rec2 = GlyphRecorder::default();
        root.paint(&mut rec2, FrameTime::ZERO);
        assert_eq!(
            *rec2.colors.first().expect("glyph run painted"),
            color_b,
            "a bare theme swap (no view change) must re-resolve the themed glyph \
             color at the next layout, since the color is baked into the cached \
             TextLayout at layout time, not read fresh at paint time"
        );
    }

    // --- Themed family resolution ---
    //
    // Asserted on the painted runs' font bytes, not on the style a builder
    // stored: a family that is set but never reaches shaping is exactly the
    // failure this seam exists to close. One registered test face (Tuffy) and
    // one family nothing registers make a run's bytes say which family it
    // shaped against.
    //
    // Only Tuffy is registered here, never its "Helvetica"-renamed twin:
    // `register_fonts` also publishes process-wide (`frust_text`'s app-font
    // record seeds every later `TextContext`), and `textinput`'s
    // late-registration test needs "Helvetica" unregistered when it starts.

    /// The public-domain subsetted test face `frust-text`'s own registration
    /// tests use (included cross-crate, like `textinput`'s tests do).
    const TUFFY: &[u8] = include_bytes!("../../frust-text/tests/fonts/Tuffy-Subset.ttf");

    /// A family no test registers: it resolves to a host fallback face, whose
    /// bytes cannot be [`TUFFY`]'s (`textinput`'s unregistered-family control).
    const UNREGISTERED: &str = "Frust No Such Family";

    /// A text context with the Tuffy test face registered, and the slot lock
    /// held for as long as the caller keeps the guard: the registration lands
    /// in the process-global app-font record, which every `TextInput`'s
    /// `sync_app_fonts` reads.
    fn tuffy_context() -> (TextContext, crate::test_support::LocaleSlotGuard) {
        let slot = crate::test_support::LocaleSlotGuard::hold();
        let mut tcx = TextContext::new();
        tcx.register_fonts(TUFFY.to_vec())
            .expect("the Tuffy test face registers");
        (tcx, slot)
    }

    /// A neutral theme whose `body_large`/`label_large` slots name the given
    /// families — every other slot keeps the neutral scale's generic stack.
    fn role_theme(body_large: &str, label_large: &str) -> Theme {
        let mut theme = Theme::neutral();
        theme.type_scale.body_large.family = FontFamily::named(body_large);
        theme.type_scale.label_large.family = FontFamily::named(label_large);
        theme
    }

    /// Builds, lays out (with `theme` threaded in when `Some`) and paints
    /// `view` against `tcx`, returning every painted glyph run.
    fn painted_runs_in(
        view: &TextView,
        theme: Option<&Theme>,
        tcx: &mut TextContext,
    ) -> Vec<GlyphRun> {
        let mut widget = View::<()>::build(view, &mut frust_core::BuildCtx::new(&mut 0u64));
        let mut lctx =
            LayoutCtx::with_resources(Some(tcx as &mut dyn Any), theme.map(|t| t as &dyn Any));
        widget.layout(&mut lctx, &BoxConstraints::loose(Size::new(200.0, 100.0)));
        let mut rec = GlyphRunRecorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, Size::new(200.0, 100.0));
        widget.paint(&mut pctx, &mut rec);
        rec.runs
    }

    /// Whether every run shaped against `face`, with at least one run painted.
    fn all_runs_are(runs: &[GlyphRun], face: &[u8]) -> bool {
        !runs.is_empty() && runs.iter().all(|r| r.font.font().data.as_ref() == face)
    }

    /// Whether no run shaped against `face`, with at least one run painted.
    fn no_run_is(runs: &[GlyphRun], face: &[u8]) -> bool {
        !runs.is_empty() && runs.iter().all(|r| r.font.font().data.as_ref() != face)
    }

    #[test]
    fn a_themed_family_resolves_the_theme_roles_family() {
        let (mut tcx, _slot) = tuffy_context();
        let body = text("Hello").themed_family(ThemeTextType::BodyLarge);
        let label = text("Hello").themed_family(ThemeTextType::LabelLarge);

        // Each role reads its own slot — the mapping is per role, not one
        // family for every opted-in text — so swapping which slot names Tuffy
        // swaps which text shapes in it.
        let body_is_tuffy = role_theme("Tuffy", UNREGISTERED);
        assert!(
            all_runs_are(
                &painted_runs_in(&body, Some(&body_is_tuffy), &mut tcx),
                TUFFY
            ),
            "BodyLarge must shape in the theme's body_large family (Tuffy)"
        );
        assert!(
            no_run_is(
                &painted_runs_in(&label, Some(&body_is_tuffy), &mut tcx),
                TUFFY
            ),
            "LabelLarge must not read the body_large slot"
        );

        let label_is_tuffy = role_theme(UNREGISTERED, "Tuffy");
        assert!(
            all_runs_are(
                &painted_runs_in(&label, Some(&label_is_tuffy), &mut tcx),
                TUFFY
            ),
            "LabelLarge must shape in the theme's label_large family (Tuffy)"
        );
        assert!(
            no_run_is(
                &painted_runs_in(&body, Some(&label_is_tuffy), &mut tcx),
                TUFFY
            ),
            "BodyLarge must not read the label_large slot"
        );

        // Fixture sanity: without opting in, the same text under the same
        // theme never picks up a type-scale family.
        assert!(
            no_run_is(
                &painted_runs_in(&text("Hello"), Some(&body_is_tuffy), &mut tcx),
                TUFFY
            ),
            "a text that never opted in must not pick up a type-scale family"
        );
    }

    #[test]
    fn an_explicit_family_or_style_wins_over_a_themed_family_in_either_order() {
        // The role names a family nothing registers; only the explicit
        // family can make these runs Tuffy.
        let theme = role_theme(UNREGISTERED, UNREGISTERED);
        let (mut tcx, _slot) = tuffy_context();
        let tuffy = FontFamily::named("Tuffy");
        let views = [
            text("Hello")
                .themed_family(ThemeTextType::BodyLarge)
                .family(tuffy.clone()),
            text("Hello")
                .family(tuffy.clone())
                .themed_family(ThemeTextType::BodyLarge),
            text("Hello")
                .style(TextStyle::default().with_family(tuffy.clone()))
                .themed_family(ThemeTextType::BodyLarge),
        ];
        for (i, view) in views.iter().enumerate() {
            let runs = painted_runs_in(view, Some(&theme), &mut tcx);
            assert!(
                all_runs_are(&runs, TUFFY),
                "case {i}: an explicit family must win over the BodyLarge role"
            );
        }
    }

    #[test]
    fn an_explicit_color_does_not_suppress_the_themed_family() {
        // Color and family resolve independently: the explicit color keeps
        // its value AND the family still follows the role.
        let theme = role_theme("Tuffy", UNREGISTERED);
        let (mut tcx, _slot) = tuffy_context();
        let custom = Color::from_rgb8(1, 2, 3);
        let runs = painted_runs_in(
            &text("Hello")
                .color(custom)
                .themed_family(ThemeTextType::BodyLarge),
            Some(&theme),
            &mut tcx,
        );
        assert!(
            all_runs_are(&runs, TUFFY),
            "an explicit color must not stop the family resolving from BodyLarge"
        );
        assert!(
            runs.iter()
                .all(|r| matches!(r.brush, Brush::Solid(c) if c == custom)),
            "the explicit color must still win over the themed color role"
        );
    }

    #[test]
    fn without_a_theme_or_a_role_the_family_is_exactly_the_style_default() {
        // The opt-in property every unthemed app and benchmark relies on.
        let view = text("Hello").themed_family(ThemeTextType::BodyLarge);
        let widget = View::<()>::build(&view, &mut frust_core::BuildCtx::new(&mut 0u64));
        assert_eq!(
            widget.effective_style(None),
            TextStyle::default(),
            "no theme: a themed family must leave the style untouched (SystemUi)"
        );
        assert_eq!(widget.effective_style(None).family, FontFamily::SystemUi);

        let theme = role_theme("Tuffy", "Tuffy");
        let plain = View::<()>::build(&text("Hello"), &mut frust_core::BuildCtx::new(&mut 0u64));
        assert_eq!(
            plain.effective_style(Some(&theme)).family,
            FontFamily::SystemUi,
            "no role: a theme must not change the family of a text that never opted in"
        );

        // And what paints matches a text that never opted in at all.
        let (mut tcx, _slot) = tuffy_context();
        let opted_in = painted_runs_in(&view, None, &mut tcx);
        let never = painted_runs_in(&text("Hello"), None, &mut tcx);
        let faces = |runs: &[GlyphRun]| -> Vec<Vec<u8>> {
            runs.iter()
                .map(|r| r.font.font().data.as_ref().to_vec())
                .collect()
        };
        assert_eq!(faces(&opted_in), faces(&never));
    }

    #[test]
    fn themed_mono_family_resolves_extension_generic_fallback_or_style_family() {
        let build =
            |view: TextView| View::<()>::build(&view, &mut frust_core::BuildCtx::new(&mut 0u64));
        let mono = FontFamily::named("Acme Mono");
        let attached = Theme::builder(Theme::neutral())
            .extension(frust_theme::MonospaceFamily {
                family: mono.clone(),
            })
            .build();
        let bare = Theme::neutral();
        let generic = FontFamily::NamedWithGeneric(vec![frust_text::FamilyName::Generic(
            frust_text::GenericSlot::Monospace,
        )]);

        let widget = build(text("1").themed_mono_family());
        assert_eq!(widget.effective_style(Some(&attached)).family, mono);
        assert_eq!(widget.effective_style(Some(&bare)).family, generic);
        assert_eq!(widget.effective_style(None).family, FontFamily::SystemUi);

        // An explicit family wins in either call order.
        let explicit = FontFamily::named("Explicit");
        let a = build(text("1").themed_mono_family().family(explicit.clone()));
        let b = build(text("1").family(explicit.clone()).themed_mono_family());
        assert_eq!(a.effective_style(Some(&attached)).family, explicit);
        assert_eq!(b.effective_style(Some(&attached)).family, explicit);
    }

    #[test]
    fn switching_between_role_and_mono_family_on_rebuild_requests_layout() {
        let view_a = text("1").themed_family(ThemeTextType::BodyLarge);
        let view_b = text("1").themed_mono_family();
        let mut widget = View::<()>::build(&view_a, &mut frust_core::BuildCtx::new(&mut 0u64));
        let flags = View::<()>::rebuild(
            &view_b,
            &view_a,
            &mut widget,
            &mut frust_core::BuildCtx::new(&mut 0u64),
        );
        assert!(flags.needs_layout());
    }

    #[test]
    fn changing_the_family_role_on_rebuild_invalidates_the_cached_shape() {
        let theme = role_theme(UNREGISTERED, "Tuffy");
        let (mut tcx, _slot) = tuffy_context();
        let bc = BoxConstraints::loose(Size::new(200.0, 100.0));
        let paint = |widget: &mut TextWidget, tcx: &mut TextContext| {
            let mut lctx =
                LayoutCtx::with_resources(Some(tcx as &mut dyn Any), Some(&theme as &dyn Any));
            widget.layout(&mut lctx, &bc);
            let mut rec = GlyphRunRecorder::default();
            widget.paint(&mut PaintCtx::new(Point::ZERO, bc.max()), &mut rec);
            rec.runs
        };

        let view_a = text("Hello").themed_family(ThemeTextType::BodyLarge);
        let mut widget = View::<()>::build(&view_a, &mut frust_core::BuildCtx::new(&mut 0u64));
        assert!(no_run_is(&paint(&mut widget, &mut tcx), TUFFY));

        let view_b = text("Hello").themed_family(ThemeTextType::LabelLarge);
        let flags = View::<()>::rebuild(
            &view_b,
            &view_a,
            &mut widget,
            &mut frust_core::BuildCtx::new(&mut 0u64),
        );
        assert!(flags.needs_layout(), "a role change must request layout");
        assert!(
            all_runs_are(&paint(&mut widget, &mut tcx), TUFFY),
            "the rebuild must re-shape in LabelLarge's family (Tuffy), not \
             replay the BodyLarge cache"
        );
    }

    #[test]
    fn a_type_scale_family_swap_with_no_view_change_reshapes() {
        // The live-theme contract a design system's font picker depends on:
        // a bare `set_theme` whose type scale names a new family repaints an
        // opted-in text in that family at the next layout. The effective
        // style — family included — keys both the widget's own cache and the
        // text context's shape cache, so the swap cannot replay stale shaping.
        use frust_core::{FrameTime, RenderRoot};

        fn logic(_state: &mut ()) -> TextView {
            text("label").themed_family(ThemeTextType::BodyLarge)
        }
        let paint_faces = |root: &mut RenderRoot<(), TextView>, tcx: &mut TextContext| {
            root.layout_with_text(Size::new(200.0, 100.0), tcx as &mut dyn Any);
            let mut rec = FaceRecorder::default();
            root.paint(&mut rec, FrameTime::ZERO);
            rec.faces
        };

        let mut root: RenderRoot<(), TextView> = RenderRoot::new();
        let (mut tcx, _slot) = tuffy_context();
        root.set_theme(Box::new(role_theme(UNREGISTERED, UNREGISTERED)));
        root.rebuild(&mut logic, &mut ());
        let before = paint_faces(&mut root, &mut tcx);
        assert!(!before.is_empty() && before.iter().all(|f| f != TUFFY));

        root.set_theme(Box::new(role_theme("Tuffy", UNREGISTERED)));
        let after = paint_faces(&mut root, &mut tcx);
        assert!(
            !after.is_empty() && after.iter().all(|f| f == TUFFY),
            "a bare type-scale family swap must re-shape the opted-in text in the \
             new family"
        );
    }

    /// Records the font bytes of every painted glyph run, in paint order.
    #[derive(Default)]
    struct FaceRecorder {
        faces: Vec<Vec<u8>>,
    }

    impl PaintScene for FaceRecorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn draw_glyph_run(&mut self, run: GlyphRun) {
            self.faces.push(run.font.font().data.as_ref().to_vec());
        }
    }

    #[test]
    fn a_monospace_only_theme_swap_re_faces_the_text() {
        // Two themes identical except for the `MonospaceFamily` value. The
        // extension set is the same type either way, so only the effective
        // style can tell them apart: the text must re-shape in the new family.
        use frust_core::{FrameTime, RenderRoot};

        fn logic(_state: &mut ()) -> TextView {
            text("0123456789").themed_mono_family()
        }
        let with_mono = |family: &str| {
            Theme::builder(Theme::neutral())
                .extension(frust_theme::MonospaceFamily {
                    family: FontFamily::named(family),
                })
                .build()
        };
        let paint_faces = |root: &mut RenderRoot<(), TextView>, tcx: &mut TextContext| {
            root.layout_with_text(Size::new(200.0, 100.0), tcx as &mut dyn Any);
            let mut rec = FaceRecorder::default();
            root.paint(&mut rec, FrameTime::ZERO);
            rec.faces
        };

        let (mut tcx, _slot) = tuffy_context();
        let mut root: RenderRoot<(), TextView> = RenderRoot::new();
        root.set_theme(Box::new(with_mono("Tuffy")));
        root.rebuild(&mut logic, &mut ());
        let before = paint_faces(&mut root, &mut tcx);
        assert!(
            !before.is_empty() && before.iter().all(|f| f == TUFFY),
            "before the monospace-only swap the text shapes in the theme's mono face"
        );

        root.set_theme(Box::new(with_mono(UNREGISTERED)));
        let after = paint_faces(&mut root, &mut tcx);
        assert!(
            !after.is_empty() && after.iter().all(|f| f != TUFFY),
            "a monospace-only swap must re-shape the text in the new mono family, \
             not replay the cached face"
        );
    }

    /// One recorded paint operation, in order.
    #[derive(Debug, PartialEq)]
    enum Op {
        Rect(Point, Size, Color),
        Glyphs,
    }

    #[derive(Default)]
    struct OrderRecorder(Vec<Op>);

    impl PaintScene for OrderRecorder {
        fn fill_rect(&mut self, o: Point, s: Size, c: Color) {
            self.0.push(Op::Rect(o, s, c));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn draw_glyph_run(&mut self, _run: GlyphRun) {
            self.0.push(Op::Glyphs);
        }
    }

    fn painted_ops(view: TextView) -> Vec<Op> {
        let mut widget = View::<()>::build(&view, &mut frust_core::BuildCtx::new(&mut 0u64));
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), None);
        widget.layout(&mut lctx, &BoxConstraints::loose(Size::new(300.0, 100.0)));
        let mut rec = OrderRecorder::default();
        let mut pctx = PaintCtx::new(Point::new(4.0, 6.0), Size::new(300.0, 100.0));
        widget.paint(&mut pctx, &mut rec);
        rec.0
    }

    #[test]
    fn underline_fills_a_rect_before_the_glyph_run() {
        let ops = painted_ops(text("link").underline());
        assert_eq!(ops.len(), 2, "{ops:?}");
        assert!(matches!(ops[0], Op::Rect(..)), "{ops:?}");
        assert_eq!(ops[1], Op::Glyphs);
        let Op::Rect(origin, size, _) = ops[0] else {
            unreachable!()
        };
        assert!(origin.x >= 4.0 && origin.y > 6.0, "placed at the origin");
        assert!(size.width > 0.0 && size.height > 0.0);
    }

    #[test]
    fn line_through_fills_a_rect_after_the_glyph_run() {
        let ops = painted_ops(text("done").line_through());
        assert_eq!(ops.len(), 2, "{ops:?}");
        assert_eq!(ops[0], Op::Glyphs);
        assert!(matches!(ops[1], Op::Rect(..)), "{ops:?}");
    }

    #[test]
    fn both_decorations_bracket_the_glyph_run() {
        let red = Color::from_rgb8(200, 0, 0);
        let ops = painted_ops(
            text("x")
                .decoration(TextDecoration::underline().with_color(red))
                .line_through(),
        );
        assert!(matches!(ops[0], Op::Rect(_, _, c) if c == red), "{ops:?}");
        assert_eq!(ops[1], Op::Glyphs);
        assert!(matches!(ops[2], Op::Rect(_, _, c) if c == red), "{ops:?}");
    }

    #[test]
    fn undecorated_text_fills_no_rect() {
        assert_eq!(painted_ops(text("plain")), vec![Op::Glyphs]);
    }

    #[test]
    fn decoration_builders_set_the_style() {
        let view = text("x").underline().line_through();
        assert_eq!(view.style.decoration, {
            let mut both = TextDecoration::underline();
            both.line_through = true;
            both
        });
        let replaced = view.decoration(TextDecoration::none());
        assert!(replaced.style.decoration.is_none());
    }
}
