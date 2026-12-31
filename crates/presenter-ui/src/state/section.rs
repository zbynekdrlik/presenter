//! The sections of the operator's page (#850) and how one becomes the shown one.

use leptos::prelude::*;

use crate::state::session;

const KEPT_AS: &str = "view";
const SONGS_ADDRESS: &str = "/ui/operator";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    Songs,
    Bible,
    Timers,
    Assistant,
    Nameplates,
    Settings,
}

impl Section {
    /// In the order they are listed.
    pub const ALL: [Self; 6] = [
        Self::Songs,
        Self::Bible,
        Self::Timers,
        Self::Assistant,
        Self::Nameplates,
        Self::Settings,
    ];

    /// What stands one beside the other, in the bar of a computer and of a phone.
    /// Nastavenia have a place of their own.
    pub fn in_a_row() -> impl Iterator<Item = Self> {
        let sections = Self::ALL.into_iter();
        sections.filter(|section| *section != Self::Settings)
    }

    /// For the address, the styles and the tab's memory.
    pub fn word(self) -> &'static str {
        match self {
            Self::Songs => "worship",
            Self::Bible => "bible",
            Self::Timers => "timers",
            Self::Assistant => "ai",
            Self::Nameplates => "menovky",
            Self::Settings => "settings",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Songs => "Piesne",
            Self::Bible => "Biblia",
            Self::Timers => "Časovače",
            Self::Assistant => "AI",
            Self::Nameplates => "Menovky",
            Self::Settings => "Nastavenia",
        }
    }

    /// A word nobody knows means the songs: it is from an older version, or
    /// mistyped.
    fn of(word: &str) -> Self {
        let known = Self::ALL.into_iter().find(|section| section.word() == word);
        known.unwrap_or_default()
    }

    /// The one this tab showed last.
    pub fn kept() -> Self {
        session::get(KEPT_AS).map_or(Self::default(), |word| Self::of(&word))
    }

    pub fn keep(self) {
        session::set(KEPT_AS, self.word());
    }

    /// The songs are at the operator's own address.
    pub fn address(self) -> String {
        match self {
            Self::Songs => SONGS_ADDRESS.to_string(),
            other => format!("{SONGS_ADDRESS}/{}", other.word()),
        }
    }

    /// What `address` names; the operator's own address names none.
    pub fn named_by(address: &str) -> Option<Self> {
        let word = address.strip_prefix(SONGS_ADDRESS)?.trim_matches('/');
        (!word.is_empty()).then(|| Self::of(word))
    }

    /// The other direction of [`Section::address`], for the browser's Back.
    pub fn at(address: &str) -> Self {
        Self::named_by(address).unwrap_or_default()
    }

    /// Show this one. Back returns to the one before (`state::page_history`
    /// follows the signal).
    pub fn show_in(self, shown: RwSignal<Self>) {
        if shown.get_untracked() != self {
            shown.set(self);
            self.keep();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_sections_but_the_settings_stand_in_a_row() {
        let names: Vec<_> = Section::in_a_row().map(Section::label).collect();
        assert_eq!(names, ["Piesne", "Biblia", "Časovače", "AI", "Menovky"]);
    }

    #[test]
    fn an_address_leads_back_to_its_section() {
        for section in Section::ALL {
            assert_eq!(Section::at(&section.address()), section);
        }
        assert_eq!(Section::at("/ui/operator/bible/"), Section::Bible);
    }

    #[test]
    fn the_operators_own_address_leaves_the_section_to_the_tab() {
        for address in ["/ui/operator", "/ui/operator/"] {
            assert_eq!(Section::named_by(address), None, "{address}");
            assert_eq!(Section::at(address), Section::Songs, "{address}");
        }
    }

    #[test]
    fn a_section_nobody_knows_is_the_songs() {
        let unknown = Section::named_by("/ui/operator/nic-take");
        assert_eq!(unknown, Some(Section::Songs));
    }
}
