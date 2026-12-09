//! The reader's text size (spec §6.1): three steps, kept per device; the ☰
//! menu's A− / A+ step through them (#1058).

/// The reader's three text sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl TextSize {
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    pub fn parse(stored: Option<&str>) -> Self {
        Self::ALL
            .into_iter()
            .find(|size| Some(size.key()) == stored)
            .unwrap_or_default()
    }

    /// The stored value, also `data-text-size` (the CSS keys on it).
    pub fn key(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }

    /// The step below (A− in the ☰ menu, #1058); `None` at the smallest.
    pub fn smaller(self) -> Option<Self> {
        match self {
            Self::Small => None,
            Self::Medium => Some(Self::Small),
            Self::Large => Some(Self::Medium),
        }
    }

    /// The step above (A+); `None` at the largest.
    pub fn larger(self) -> Option<Self> {
        match self {
            Self::Small => Some(Self::Medium),
            Self::Medium => Some(Self::Large),
            Self::Large => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Small => "Menšie",
            Self::Medium => "Stredné",
            Self::Large => "Väčšie",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_size_defaults_to_medium() {
        assert_eq!(TextSize::parse(None), TextSize::Medium);
        assert_eq!(TextSize::parse(Some("huge")), TextSize::Medium);
        for size in TextSize::ALL {
            assert_eq!(TextSize::parse(Some(size.key())), size);
        }
    }

    #[test]
    fn the_menu_steps_the_text_size_one_at_a_time() {
        assert_eq!(TextSize::Small.smaller(), None);
        assert_eq!(TextSize::Medium.smaller(), Some(TextSize::Small));
        assert_eq!(TextSize::Large.smaller(), Some(TextSize::Medium));
        assert_eq!(TextSize::Small.larger(), Some(TextSize::Medium));
        assert_eq!(TextSize::Medium.larger(), Some(TextSize::Large));
        assert_eq!(TextSize::Large.larger(), None);
    }
}
