//! IME vocabulary: composition events, the content-type hint, and the published IME surface.

use std::fmt;

use kurbo::Rect;

use super::key::EditingState;

/// An IME event, delivered down the focus path. Desktop sends `Compose`/`Commit`, mobile bridges
/// sync whole values (`ApplyEditingState`), and `Enabled`/`Disabled` bracket a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImeEvent {
    /// Preedit (marked) text; `cursor` is a byte-indexed selection inside it, as winit reports.
    Compose {
        text: String,
        cursor: Option<(usize, usize)>,
    },
    /// Insert the finished composition and clear the composing region.
    Commit(String),
    /// Replace the whole editing state (mobile state-sync path).
    ApplyEditingState(EditingState),
    Enabled,
    Disabled,
}

/// The platform text system behind the tree (`None`: widgets own every key; desktop, web, tests).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlatformTextInput {
    #[default]
    None,
    Android,
    Ios,
}

/// What a focused editable holds — the hint a shell maps onto its platform IME. Masking alone
/// does not stop a soft keyboard showing or learning the text; only this hint does. Shells branch
/// security on [`is_secret`](Self::is_secret), never on a `_ =>` arm (the enum is non-exhaustive).
///
/// # Platform mapping
/// | Variant | Android (`InputType` / `EditorInfo.imeOptions`) | iOS (`UITextInputTraits`) | Desktop (winit) |
/// |---|---|---|---|
/// | [`Normal`](Self::Normal) | `TYPE_CLASS_TEXT` | platform defaults | `ImePurpose::Normal` |
/// | [`Password`](Self::Password) | `TYPE_CLASS_TEXT \| TYPE_TEXT_VARIATION_PASSWORD`, plus `TYPE_TEXT_FLAG_NO_SUGGESTIONS` and `IME_FLAG_NO_PERSONALIZED_LEARNING` | `isSecureTextEntry = true`, `textContentType = .password`, `autocorrectionType = .no`, `spellCheckingType = .no`, plus smart-punctuation suppression (see [`Terminal`](Self::Terminal)) | `ImePurpose::Password` |
/// | [`NoSuggestions`](Self::NoSuggestions) | `TYPE_CLASS_TEXT \| TYPE_TEXT_FLAG_NO_SUGGESTIONS`, plus `IME_FLAG_NO_PERSONALIZED_LEARNING` | `autocorrectionType = .no`, `spellCheckingType = .no`, plus smart-punctuation suppression | no equivalent — `ImePurpose::Normal` |
/// | [`Terminal`](Self::Terminal) | `TYPE_CLASS_TEXT \| TYPE_TEXT_FLAG_NO_SUGGESTIONS`, plus `IME_FLAG_NO_PERSONALIZED_LEARNING` (same as `NoSuggestions`) | `isSecureTextEntry = false`, `autocorrectionType = .no`, `spellCheckingType = .no`, `smartQuotesType = .no`, `smartDashesType = .no`, `smartInsertDeleteType = .no`, `autocapitalizationType = .none`, `textContentType = nil` | `ImePurpose::Terminal` |
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImeContentType {
    /// No hint: platform defaults. What every field publishes unless it opts in.
    #[default]
    Normal,
    /// Secret text: secure entry, with suggestions and personalized learning suppressed.
    Password,
    /// Non-secret text never suggested, autocorrected or learned; no secure entry.
    NoSuggestions,
    /// Byte-exact entry: `NoSuggestions` plus no smart punctuation or autocapitalization; unmasked.
    Terminal,
}

impl ImeContentType {
    /// Whether the platform must treat the field as secret (secure entry); matches exhaustively.
    pub fn is_secret(self) -> bool {
        match self {
            Self::Password => true,
            Self::Normal | Self::NoSuggestions | Self::Terminal => false,
        }
    }

    /// Whether the platform must suppress suggestions, autocorrect and word learning.
    pub fn suppresses_suggestions(self) -> bool {
        match self {
            Self::Password | Self::NoSuggestions | Self::Terminal => true,
            Self::Normal => false,
        }
    }
}

/// Independent keyboard-behaviour flags; the default leaves every assistance on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImeHints {
    /// Secure entry; the platform must not show, suggest, learn or log the text.
    pub secret: bool,
    /// The keyboard may correct what is typed.
    pub autocorrect: bool,
    /// The keyboard may show word suggestions.
    pub suggestions: bool,
    /// The keyboard may learn from the text (Android personalized learning; no effect elsewhere).
    pub learning: bool,
    /// Smart quotes, dashes and insert/delete spacing.
    pub smart_punctuation: bool,
    /// Sentence capitalisation.
    pub autocapitalize: bool,
    /// Report a Backspace even when the field is empty (iOS keeps calling deleteBackward).
    pub empty_backspace: bool,
}

impl ImeHints {
    /// Assistance on, not secret, no empty-field Backspace.
    pub const DEFAULT: Self = Self {
        secret: false,
        autocorrect: true,
        suggestions: true,
        learning: true,
        smart_punctuation: true,
        autocapitalize: true,
        empty_backspace: false,
    };

    /// Secret entry with every assistance flag off.
    pub const SECRET: Self = Self {
        secret: true,
        autocorrect: false,
        suggestions: false,
        learning: false,
        smart_punctuation: false,
        autocapitalize: false,
        empty_backspace: false,
    };

    /// Byte-exact entry: every assistance flag off and empty-field Backspace reported.
    pub const EXACT: Self = Self {
        secret: false,
        autocorrect: false,
        suggestions: false,
        learning: false,
        smart_punctuation: false,
        autocapitalize: false,
        empty_backspace: true,
    };

    /// Whether the platform must treat the field as secret.
    pub const fn is_secret(self) -> bool {
        self.secret
    }

    /// Whether the platform must suppress the suggestion strip.
    pub const fn suppresses_suggestions(self) -> bool {
        self.secret || !self.suggestions
    }
}

impl Default for ImeHints {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl From<ImeContentType> for ImeHints {
    fn from(content_type: ImeContentType) -> Self {
        match content_type {
            ImeContentType::Password => Self::SECRET,
            ImeContentType::NoSuggestions => Self {
                autocorrect: false,
                suggestions: false,
                learning: false,
                ..Self::DEFAULT
            },
            ImeContentType::Terminal => Self::EXACT,
            ImeContentType::Normal => Self::DEFAULT,
        }
    }
}

impl ImeContentType {
    /// The hint flags this content type stands for.
    pub fn hints(self) -> ImeHints {
        ImeHints::from(self)
    }
}

/// Soft-keyboard layout hint; never filters input and is independent of [`ImeContentType`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum KeyboardType {
    /// Ordinary text.
    #[default]
    Text,
    /// Digits only.
    Number,
    /// Digits with a minus sign.
    SignedNumber,
    /// Digits with a decimal separator.
    Decimal,
    /// Digits with a minus sign and a decimal separator.
    SignedDecimal,
    /// Telephone pad.
    Phone,
    /// Email address entry.
    Email,
    /// Web address entry.
    Url,
}

impl KeyboardType {
    /// The numeric layout with the given sign and decimal-separator support.
    pub const fn number_with_options(signed: bool, decimal: bool) -> Self {
        match (signed, decimal) {
            (false, false) => Self::Number,
            (true, false) => Self::SignedNumber,
            (false, true) => Self::Decimal,
            (true, true) => Self::SignedDecimal,
        }
    }
}

/// The IME surface a focused editable publishes through `EventCtx::publish_ime_state`; the shell
/// reads it from [`crate::app::RenderRoot::ime_state`]. `editing` is plaintext even for a secret
/// field (the platform mirror needs it); [`fmt::Debug`] redacts it then.
#[derive(Clone, PartialEq)]
pub struct ImeState {
    /// Whether the focused widget wants IME active.
    pub active: bool,
    pub editing: EditingState,
    /// The caret rectangle in logical coordinates, for candidate placement.
    pub caret: Option<Rect>,
    pub content_type: ImeContentType,
    /// Keep the input surface wired (copy still needs it) without raising an on-screen keyboard.
    pub suppress_soft_keyboard: bool,
    /// The soft-keyboard layout the field asks for.
    pub keyboard_type: KeyboardType,
    /// Mobile `Terminal` fields: hardware Alt + character arrives as a base-character chord.
    pub alt_is_meta: bool,
}

impl Default for ImeState {
    fn default() -> Self {
        Self {
            active: false,
            editing: EditingState::default(),
            caret: None,
            content_type: ImeContentType::Normal,
            suppress_soft_keyboard: false,
            keyboard_type: KeyboardType::Text,
            alt_is_meta: false,
        }
    }
}

impl fmt::Debug for ImeState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        struct Redacted<'a>(&'a EditingState);
        impl fmt::Debug for Redacted<'_> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct("EditingState")
                    .field("text", &"<redacted>")
                    .field("selection_base", &self.0.selection_base)
                    .field("selection_extent", &self.0.selection_extent)
                    .field("composing_base", &self.0.composing_base)
                    .field("composing_extent", &self.0.composing_extent)
                    .finish()
            }
        }

        let mut s = f.debug_struct("ImeState");
        s.field("active", &self.active);
        if self.content_type.is_secret() {
            s.field("editing", &Redacted(&self.editing));
        } else {
            s.field("editing", &self.editing);
        }
        s.field("caret", &self.caret)
            .field("content_type", &self.content_type)
            .field("suppress_soft_keyboard", &self.suppress_soft_keyboard)
            .field("keyboard_type", &self.keyboard_type)
            .field("alt_is_meta", &self.alt_is_meta)
            .finish()
    }
}
