//! Why the study does not do what was asked.

/// What kind of a no it is. The server gives each its HTTP status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// There is no such place, book, recording.
    NotThere,
    /// It cannot be done the way it was asked.
    Unfit,
    /// This site does not do it.
    Off,
    /// The paid work of the day or the month is used up.
    Spent,
    /// Who does it for us failed.
    Provider,
    /// It could not be stored or read here.
    Store,
}

/// The words are what the page shows.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{words}")]
pub struct Refusal {
    pub why: Why,
    pub words: String,
}

impl Refusal {
    pub(crate) fn new(why: Why, words: impl Into<String>) -> Self {
        let words = words.into();
        Self { why, words }
    }

    pub(crate) fn unfit(words: impl Into<String>) -> Self {
        Self::new(Why::Unfit, words)
    }

    pub(crate) fn not_there(words: impl Into<String>) -> Self {
        Self::new(Why::NotThere, words)
    }
}
