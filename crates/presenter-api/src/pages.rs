//! What a page asks and tells of itself.

use serde::{Deserialize, Serialize};

crate::endpoints! {
    /// The answer says more, to those who watch the service from outside.
    ReadHealth = Get "/healthz" () => Health;
    ReadNetwork = Get "/api/network-mode" () => Network;
    /// Which controls were used (#913), at most [`MAX_USES`] of them; more are
    /// left out, and so is one with a name that is not a name.
    RecordUse = Post "/ui/usage" (ask: Vec<Used>);
}

/// What a page wants to know of the server: which one answers, and whether it
/// plays a camera. The guests' address says only the first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Health {
    pub version: String,
    /// `dev` or `release`.
    pub channel: String,
    #[serde(default)]
    pub ndi_pipelines: Vec<Pipeline>,
    /// The list could not be read now, so an empty one says nothing.
    #[serde(default)]
    pub ndi_pipelines_busy: bool,
}

impl Health {
    #[must_use]
    pub fn label(&self) -> String {
        version_label(&self.version, &self.channel)
    }
}

/// `v1.3.0`, and behind it the channel of a server that is no release.
#[must_use]
pub fn version_label(version: &str, channel: &str) -> String {
    match channel {
        "release" => format!("v{version}"),
        channel => format!("v{version} ({channel})"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Pipeline {
    pub source_id: String,
    pub state: PipelineState,
}

/// The receiver of a camera and the encoder of its picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PipelineState {
    Starting,
    Streaming,
    Stopped,
    Errored,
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
    fn a_page_shows_the_version_and_a_channel_that_is_no_release() {
        let answer = r#"{"status":"ok","version":"1.3.0","channel":"release","ai":{}}"#;
        let mut health: Health = serde_json::from_str(answer).unwrap();
        assert_eq!(health.label(), "v1.3.0");
        health.channel = "dev".to_string();
        assert_eq!(health.label(), "v1.3.0 (dev)");
    }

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
