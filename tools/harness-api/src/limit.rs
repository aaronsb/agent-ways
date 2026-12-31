// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Limits: facts about a harness that an adapter reports and the engine
//! asks for.
//!
//! References:
//! - ADR-521 item 2: an adapter reports limits, and unknown is an answer.

/// A limit as an adapter reports it. An adapter that cannot tell reports
/// [`Limit::Unknown`], never 0 or a guess, and the engine then takes the
/// quieter choice: it shows less and starts nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Limit<T> {
    Known(T),
    #[default]
    Unknown,
}

impl<T> Limit<T> {
    /// The value, `None` when unknown.
    pub fn known(self) -> Option<T> {
        match self {
            Limit::Known(v) => Some(v),
            Limit::Unknown => None,
        }
    }

    pub fn is_known(&self) -> bool {
        matches!(self, Limit::Known(_))
    }
}

impl<T> From<Option<T>> for Limit<T> {
    fn from(value: Option<T>) -> Self {
        value.map_or(Limit::Unknown, Limit::Known)
    }
}

/// The most text one hook may add to the session's context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextLimit {
    pub max: usize,
    pub unit: TextUnit,
    pub over: Over,
}

impl TextLimit {
    /// The size of `text` in this limit's unit.
    pub fn measure(&self, text: &str) -> usize {
        match self.unit {
            TextUnit::Bytes => text.len(),
            TextUnit::Utf16 => text.encode_utf16().count(),
        }
    }
}

/// What a harness counts a hook's text in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextUnit {
    Bytes,
    /// UTF-16 code units, a JavaScript string's length.
    Utf16,
}

/// What becomes of a text over the limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    /// The agent still gets a preview and a path to the whole text.
    Preview,
    /// The whole output is dropped.
    Dropped,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_is_a_value_and_the_default() {
        assert_eq!(Limit::<u64>::default(), Limit::Unknown);
        assert_eq!(Limit::<u64>::from(None).known(), None);
        assert_eq!(Limit::from(Some(0u64)), Limit::Known(0), "a known 0 is not unknown");
        assert!(!Limit::<u64>::Unknown.is_known() && Limit::Known(1).is_known());
    }

    #[test]
    fn a_text_is_measured_in_its_limits_unit() {
        let limit = |unit| TextLimit { max: 10, unit, over: Over::Dropped };
        assert_eq!((limit(TextUnit::Bytes).measure("é😀"), limit(TextUnit::Utf16).measure("é😀")), (6, 3));
    }
}
