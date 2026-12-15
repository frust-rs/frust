//! IME vocabulary: composition events, the keyboard hint flags, and the published IME surface.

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

/// Independent keyboard-behaviour flags; the default leaves every assistance on.
/// Build a value from a preset with the `with_*` methods.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct ImeHints {
    /// Secure entry, never shown, suggested, learned or logged; overrides every assistance flag.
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
    /// A secret field is an account password the platform password manager may offer to fill and
    /// save; clear it for a masked value that is not one (an API key, a token). Only meaningful
    /// with `secret`: masking and every other secret behaviour stay. A hint the platform may
    /// ignore: iOS gives the field the one-time-code content type when it is off, which removes
    /// the Passwords QuickType button (a secure field otherwise always shows it); Android
    /// publishes no autofill structure either way; desktop has nothing to map it to; web keeps
    /// `autocomplete=new-password` on every secret field (a plain `off` is ignored on
    /// password inputs) and, when this is off, adds the `data-1p-ignore` and
    /// `data-lpignore` opt-outs that common password-manager extensions honour.
    pub password_autofill: bool,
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
        password_autofill: true,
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
        password_autofill: true,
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
        password_autofill: true,
    };

    /// Set `secret`.
    #[must_use]
    pub const fn with_secret(mut self, secret: bool) -> Self {
        self.secret = secret;
        self
    }

    /// Set `autocorrect`.
    #[must_use]
    pub const fn with_autocorrect(mut self, autocorrect: bool) -> Self {
        self.autocorrect = autocorrect;
        self
    }

    /// Set `suggestions`.
    #[must_use]
    pub const fn with_suggestions(mut self, suggestions: bool) -> Self {
        self.suggestions = suggestions;
        self
    }

    /// Set `learning`.
    #[must_use]
    pub const fn with_learning(mut self, learning: bool) -> Self {
        self.learning = learning;
        self
    }

    /// Set `smart_punctuation`.
    #[must_use]
    pub const fn with_smart_punctuation(mut self, smart_punctuation: bool) -> Self {
        self.smart_punctuation = smart_punctuation;
        self
    }

    /// Set `autocapitalize`.
    #[must_use]
    pub const fn with_autocapitalize(mut self, autocapitalize: bool) -> Self {
        self.autocapitalize = autocapitalize;
        self
    }

    /// Set `empty_backspace`.
    #[must_use]
    pub const fn with_empty_backspace(mut self, empty_backspace: bool) -> Self {
        self.empty_backspace = empty_backspace;
        self
    }

    /// Set `password_autofill`.
    #[must_use]
    pub const fn with_password_autofill(mut self, password_autofill: bool) -> Self {
        self.password_autofill = password_autofill;
        self
    }

    /// Whether the platform must treat the field as secret.
    pub const fn is_secret(self) -> bool {
        self.secret
    }

    /// Whether the platform must suppress the suggestion strip.
    pub const fn suppresses_suggestions(self) -> bool {
        self.secret || !self.suggestions
    }

    /// The flags a platform must apply: `secret` turns every assistance flag off; `secret`,
    /// `empty_backspace` and `password_autofill` pass through unchanged.
    pub const fn effective(self) -> ImeHints {
        if self.secret {
            Self {
                autocorrect: false,
                suggestions: false,
                learning: false,
                smart_punctuation: false,
                autocapitalize: false,
                ..self
            }
        } else {
            self
        }
    }
}

impl Default for ImeHints {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Soft-keyboard layout hint; never filters input and is independent of [`ImeHints`].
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
    /// The keyboard-behaviour flags the field asks the platform IME for.
    pub hints: ImeHints,
    /// Keep the input surface wired (copy still needs it) without raising an on-screen keyboard.
    pub suppress_soft_keyboard: bool,
    /// The soft-keyboard layout the field asks for.
    pub keyboard_type: KeyboardType,
}

impl Default for ImeState {
    fn default() -> Self {
        Self {
            active: false,
            editing: EditingState::default(),
            caret: None,
            hints: ImeHints::DEFAULT,
            suppress_soft_keyboard: false,
            keyboard_type: KeyboardType::Text,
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
        if self.hints.secret {
            s.field("editing", &Redacted(&self.editing));
        } else {
            s.field("editing", &self.editing);
        }
        s.field("caret", &self.caret)
            .field("hints", &self.hints)
            .field("suppress_soft_keyboard", &self.suppress_soft_keyboard)
            .field("keyboard_type", &self.keyboard_type)
            .finish()
    }
}
