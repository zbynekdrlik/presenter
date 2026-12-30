//! What a page holds of something that it reads from the server. Only what is
//! `Here` may say that there is nothing: a list that nobody could read is not an
//! empty one (#1142).

use leptos::prelude::*;

use crate::api::ApiError;

/// Said before the reason, where the place itself says what was read.
pub const NOT_READ: &str = "Nepodarilo sa načítať";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Read<T> {
    #[default]
    Underway,
    Here(T),
    /// With the words for who looks at the page.
    Failed(String),
}

impl<T> Read<T> {
    pub fn of(answer: Result<T, ApiError>) -> Self {
        Self::told(answer, NOT_READ)
    }

    pub fn told(answer: Result<T, ApiError>, failed: &str) -> Self {
        match answer {
            Ok(here) => Self::Here(here),
            Err(err) => Self::Failed(err.told(failed)),
        }
    }

    pub const fn here(&self) -> Option<&T> {
        match self {
            Self::Here(here) => Some(here),
            Self::Underway | Self::Failed(_) => None,
        }
    }

    pub fn failed(&self) -> Option<&str> {
        match self {
            Self::Failed(words) => Some(words),
            Self::Underway | Self::Here(_) => None,
        }
    }

    /// An answer came, or it is known that none will.
    pub const fn is_settled(&self) -> bool {
        !matches!(self, Self::Underway)
    }

    /// The `data-state` of the part of the page that shows it.
    pub const fn marker(&self) -> &'static str {
        match self {
            Self::Underway => "loading",
            Self::Here(_) => "ready",
            Self::Failed(_) => "error",
        }
    }

    /// Is a failure with these `words` news? What is here stays when it cannot be
    /// read again, and the same words once more redraw nothing.
    fn is_failure_news(&self, words: &str) -> bool {
        self.here().is_none() && self.failed() != Some(words)
    }
}

impl<T> Read<Vec<T>> {
    /// None while it is not here.
    pub fn rows(&self) -> &[T] {
        self.here().map_or(&[], Vec::as_slice)
    }
}

/// What was read, for the first time or again; gives back why it was not.
pub fn renew<T>(held: RwSignal<Read<T>>, answer: Result<T, ApiError>) -> Result<(), ApiError>
where
    T: PartialEq + Send + Sync + 'static,
{
    match answer {
        Ok(here) => {
            if held.try_with_untracked(|now| now.here() != Some(&here)) == Some(true) {
                held.set(Read::Here(here));
            }
            Ok(())
        }
        Err(err) => {
            not_read(held, &err);
            Err(err)
        }
    }
}

/// It could not be read, for the first time or again.
pub fn not_read<T: Send + Sync + 'static>(held: RwSignal<Read<T>>, err: &ApiError) {
    let words = err.told(NOT_READ);
    if held.try_with_untracked(|now| now.is_failure_news(&words)) == Some(true) {
        held.set(Read::Failed(words));
    }
}

/// Somebody asked for it again: what failed is on its way.
pub fn ask_again<T: Send + Sync + 'static>(held: RwSignal<Read<T>>) {
    if held.with_untracked(|now| now.failed().is_some()) {
        held.set(Read::Underway);
    }
}

/// A thing that the server does not have is an answer too.
pub fn if_there<T>(answer: Result<T, ApiError>) -> Result<Option<T>, ApiError> {
    match answer {
        Ok(there) => Ok(Some(there)),
        Err(err) if err.is_not_found() => Ok(None),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut_off<T>() -> Result<T, ApiError> {
        Err(ApiError::Network(gloo_net::Error::GlooError(
            "Failed to fetch".to_string(),
        )))
    }

    #[test]
    fn a_list_that_was_not_read_has_no_rows_and_is_not_an_empty_one() {
        let failed = Read::<Vec<u8>>::of(cut_off());
        assert_eq!(failed.rows(), [0_u8; 0]);
        assert_eq!(failed.here(), None);
        assert_eq!(
            failed.failed(),
            Some("Nepodarilo sa načítať: server neodpovedá")
        );
        assert_eq!(Read::of(Ok(Vec::<u8>::new())).here(), Some(&Vec::new()));
        assert_eq!(Read::Here(vec![1, 2]).rows(), [1, 2]);
    }

    #[test]
    fn what_is_here_stays_when_it_cannot_be_read_again() {
        assert!(!Read::Here(vec![1]).is_failure_news("nejde to"));
        assert!(Read::<u8>::Underway.is_failure_news("nejde to"));
        let failed = Read::<u8>::Failed("nejde to".to_string());
        assert!(failed.is_failure_news("nejde to inak"));
        assert!(!failed.is_failure_news("nejde to"), "the same once more");
    }

    #[test]
    fn a_thing_the_server_does_not_have_is_no_failure() {
        let gone = Err::<u8, _>(ApiError::Refused(404, "Pieseň už neexistuje".into()));
        assert_eq!(Read::of(if_there(gone)), Read::Here(None));
        assert_eq!(Read::of(if_there(Ok(3))), Read::Here(Some(3)));
        assert!(Read::of(if_there(cut_off::<u8>())).failed().is_some());
    }
}
