//! The sheets over the study reader and their names in its URL (spec §6.2).

use super::study::{place_id, place_number, DEFAULT_FAVOURITES};
use super::study_people::TableId;

/// What shows over the reader. Each sheet has its own URL, so the system Back
/// gesture closes it (spec §6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudySheet {
    /// The selected verses (`v`) and what can be done with them.
    Actions,
    /// The whole back list ("Celá história" in the ☰ menu).
    History,
    /// The ☰ menu (#1058): text size, translations, read-aloud, where you
    /// were, the version. Opened over the current entry, never pushed: the
    /// browser's forward list must survive for its Dopredu.
    Menu,
    /// Which translation sits in this favourite slot (long press on a chip).
    Favourite(usize),
    /// Every installed translation, to read in one now (▾ after the chips, #921).
    Translations,
    /// Which sermon the passage goes to. It exists only for the passage in hand,
    /// so a URL never opens it.
    AddToSermon,
    /// The open sermon's stored slides.
    Preview,
    /// The open sermon's items in their order.
    Reorder,
    /// The cross-references of the first selected verse.
    CrossRefs,
    /// A tagged word (`StudyRoute::word`), over the reader or compare.
    Word,
    /// The named bookmarks (#915), from the header, showing one folder (#952):
    /// `None` = the default "Kde som skončil" (`s=zalozky`), `Some(id)` one of
    /// the reader's own (`s=zalozky<id>`).
    Bookmarks(Option<i64>),
    /// A Bible place tapped in the text (#1048): `s=miesto-a0a52ec`, the
    /// dataset's id held as its number.
    Place(u32),
    /// A person of the Bible tapped in the text or in a family tree (#1102):
    /// `s=osoba-david-rut-4-17`.
    Person(TableId),
    /// A plant, a metal, an animal … tapped in the text (#1129): `s=vec-cedar`.
    Thing(TableId),
    /// The read-aloud's speed, voice and follow-on (#1051).
    Listen,
}

impl StudySheet {
    /// A sheet about the selected verses.
    pub fn needs_verses(self) -> bool {
        matches!(self, Self::Actions | Self::CrossRefs)
    }

    /// `s=`. The word sheet has its own parameters (`w`, `wv`).
    pub(super) fn to_param(self) -> Option<String> {
        Some(match self {
            Self::Actions => "akcie".to_string(),
            Self::History => "historia".to_string(),
            Self::Menu => "menu".to_string(),
            Self::Favourite(slot) => format!("preklad{slot}"),
            Self::Translations => "preklady".to_string(),
            Self::AddToSermon => "pridat".to_string(),
            Self::Preview => "nahlad".to_string(),
            Self::Reorder => "poradie".to_string(),
            Self::CrossRefs => "odkazy".to_string(),
            Self::Bookmarks(None) => "zalozky".to_string(),
            Self::Bookmarks(Some(folder)) => format!("zalozky{folder}"),
            Self::Place(number) => format!("miesto-{}", place_id(number)),
            Self::Person(id) => format!("osoba-{}", id.as_str()),
            Self::Thing(id) => format!("vec-{}", id.as_str()),
            Self::Listen => "citanie".to_string(),
            Self::Word => return None,
        })
    }

    pub(super) fn parse(param: &str) -> Option<Self> {
        match param {
            "akcie" => Some(Self::Actions),
            "historia" => Some(Self::History),
            "menu" => Some(Self::Menu),
            "nahlad" => Some(Self::Preview),
            "poradie" => Some(Self::Reorder),
            "odkazy" => Some(Self::CrossRefs),
            "zalozky" => Some(Self::Bookmarks(None)),
            "preklady" => Some(Self::Translations),
            "citanie" => Some(Self::Listen),
            other if other.starts_with("miesto-") => {
                place_number(other.strip_prefix("miesto-")?).map(Self::Place)
            }
            other if other.starts_with("osoba-") => {
                TableId::parse(other.strip_prefix("osoba-")?).map(Self::Person)
            }
            other if other.starts_with("vec-") => {
                TableId::parse(other.strip_prefix("vec-")?).map(Self::Thing)
            }
            // `pridat` is no sheet of a URL: the passage it adds is gone.
            other if other.starts_with("zalozky") => other
                .strip_prefix("zalozky")?
                .parse()
                .ok()
                .filter(|folder: &i64| *folder > 0)
                .map(|folder| Self::Bookmarks(Some(folder))),
            other => other
                .strip_prefix("preklad")?
                .parse()
                .ok()
                .filter(|slot| *slot < DEFAULT_FAVOURITES.len())
                .map(Self::Favourite),
        }
    }
}
