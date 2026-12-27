//! What a page asks and tells of itself.

use serde::{Deserialize, Serialize};

crate::endpoints! {
    ReadNetwork = Get "/api/network-mode" () => Network;
    /// Which controls were used (#913), at most [`MAX_USES`] of them; more are
    /// left out, and so is one with a name that is not a name.
    RecordUse = Post "/ui/usage" (ask: Vec<Used>);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Network {
    pub mode: NetworkMode,
}

/// Whether the page is open in the church or over the internet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkMode {
    Local,
    Remote,
}

pub const MAX_USES: usize = 200;
/// The longest name of a page or a control, in bytes.
pub const MAX_NAME: usize = 80;

/// How many times a control was used, never what was written into it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Used {
    pub page: String,
    pub shell: Shell,
    /// The control's `data-role`.
    pub role: String,
    /// Older pages (before #1061) counted clicks only and do not say it.
    #[serde(default)]
    pub kind: Use,
    pub count: u32,
}

/// The form of the page the control was in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shell {
    Phone,
    Desktop,
}

impl Shell {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Phone => "phone",
            Self::Desktop => "desktop",
        }
    }
}

/// How it was used: the name of the browser's event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Use {
    #[default]
    Click,
    Change,
    Submit,
    Input,
}

impl Use {
    pub const ALL: [Self; 4] = [Self::Click, Self::Change, Self::Submit, Self::Input];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Click => "click",
            Self::Change => "change",
            Self::Submit => "submit",
            Self::Input => "input",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_the_same_word_everywhere() {
        for kind in Use::ALL {
            assert_eq!(serde_json::to_value(kind).unwrap(), kind.as_str());
        }
        for shell in [Shell::Phone, Shell::Desktop] {
            assert_eq!(serde_json::to_value(shell).unwrap(), shell.as_str());
        }
    }
}
