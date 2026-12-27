//! The sockets: where a page listens and what it says of itself when it opens
//! one. The parts of the server tell each other the same messages, so those stand
//! in `presenter-core`; a new kind of message is one a page may not know yet and
//! leaves unread.

use presenter_core::listen::guest::GuestWsMessage;
use presenter_core::listen::ws::ListenWsMessage;
use presenter_core::LiveEvent;
use serde::{Deserialize, Serialize};

crate::endpoints! {
    /// Everything that happens on the screens. A stage display also talks back
    /// (`presenter_core::InboundMessage`).
    HearEvents = Get "/live/ws" (ask: Listener) => LiveEvent;
    /// What is said into the microphones, for the interpreter.
    HearTranscript = Get "/listen/ws" () => ListenWsMessage;
    /// The translation for a guest; the speech itself comes in binary messages.
    HearTranslation = Get "/listen/guest/ws" (ask: GuestLanguage) => GuestWsMessage;
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listener {
    /// The page, for the log (#471).
    pub surface: Option<String>,
    /// `1`: a small picture of a display inside another page. It hears everything
    /// and is not counted among the displays (#460).
    pub preview: Option<u8>,
}

/// One the server does not translate into is refused in its first message.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestLanguage {
    #[serde(default)]
    pub lang: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address;

    #[test]
    fn a_page_says_who_it_is_and_only_a_preview_that_it_is_one() {
        let listener = |preview| Listener {
            surface: Some("stage".to_string()),
            preview,
        };
        let of = |ask| address::<HearEvents>(&(), &ask).unwrap();
        assert_eq!(of(listener(None)), "/live/ws?surface=stage");
        assert_eq!(of(listener(Some(1))), "/live/ws?preview=1&surface=stage");
    }
}
