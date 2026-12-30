//! What a tap on a slide does.

use crate::state::session;

const KEPT_AS: &str = "mode";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Naživo: it puts the slide on the wall.
    #[default]
    Live,
    /// Úprava: it writes in it.
    Edit,
}

impl Mode {
    /// For the styles and the tab's memory.
    pub fn word(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Edit => "edit",
        }
    }

    /// The one this tab had last. Only Úprava has to be named.
    pub fn kept() -> Self {
        let kept = session::get(KEPT_AS);
        match kept.as_deref() == Some(Self::Edit.word()) {
            true => Self::Edit,
            false => Self::Live,
        }
    }

    pub fn keep(self) {
        session::set(KEPT_AS, self.word());
    }
}
