//! [`SelectionTone`]: how a component colours its selected item.

/// Which colour roles a component uses to mark its selected item.
///
/// This type only names the choice. Each component that accepts it resolves
/// its own parts, and documents exactly which of them change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum SelectionTone {
    /// Selection is marked with the theme's primary roles.
    #[default]
    Accent,
    /// Selection is marked with the foreground roles (`on_surface`,
    /// `outline`), which leaves the accent free for a screen's one primary
    /// action.
    Neutral,
}

#[cfg(test)]
mod tests {
    use super::SelectionTone;

    #[test]
    fn defaults_to_accent() {
        assert_eq!(SelectionTone::default(), SelectionTone::Accent);
    }
}
