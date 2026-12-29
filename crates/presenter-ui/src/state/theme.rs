//! The colours of the page, chosen in Nastavenia for this browser. The tones of
//! each theme are wstack's (`wstack-look`); the sheets name them and hold none.

use super::session;

const KEY: &str = "theme";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    #[default]
    Blue,
    Turquoise,
}

impl Theme {
    pub const ALL: [Self; 2] = [Self::Blue, Self::Turquoise];

    /// What wstack calls it, on `<html>`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Turquoise => "turquoise",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Blue => "Modrá",
            Self::Turquoise => "Tyrkysová",
        }
    }

    /// The one this browser chose.
    pub fn chosen() -> Self {
        let stored = session::get_persistent(KEY);
        Self::stored(stored.as_deref())
    }

    fn stored(name: Option<&str>) -> Self {
        let named = Self::ALL
            .into_iter()
            .find(|theme| Some(theme.name()) == name);
        named.unwrap_or_default()
    }

    /// The page has it from now on, also after it is loaded again.
    pub fn choose(self) {
        session::set_persistent(KEY, self.name());
        self.show();
    }

    fn show(self) {
        if let Some(page) = crate::utils::window::document().document_element() {
            let _ = page.set_attribute("data-ws-theme", self.name());
        }
    }
}

/// Before the first picture of a page that has the themes.
pub fn put_on() {
    wstack_look::page::look();
    Theme::chosen().show();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_that_chose_nothing_or_something_unknown_is_blue() {
        assert_eq!(Theme::stored(None), Theme::Blue);
        assert_eq!(Theme::stored(Some("pink")), Theme::Blue);
    }

    #[test]
    fn a_chosen_theme_is_the_same_after_it_is_stored() {
        for theme in Theme::ALL {
            assert_eq!(Theme::stored(Some(theme.name())), theme);
        }
    }
}
