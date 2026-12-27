//! The Bible read aloud (#1051). A chapter's recording is made on the first
//! ask, which can outlast one request (#1067): the page asks again until it is
//! there. The recording itself is a file, not a request of this contract.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

crate::endpoints! {
    /// Whether this server reads aloud, with which voices, and how much is left this month.
    ReadAudio = Get "/bible/study/audio" () => Audio;
    /// The recording of a chapter, or that it is being made (202).
    ReadAloud = Post "/bible/study/audio/chapter" (ask: ReadAloudAsk) => Recording;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Audio {
    pub enabled: bool,
    /// Why not, in Slovak.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// By the language of a translation (`sk`, `en`).
    pub voices: BTreeMap<String, Vec<Voice>>,
    pub used_characters: u64,
    pub monthly_characters: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Voice {
    /// `Adrian`, what the server is asked for.
    pub name: String,
    /// What the page shows (today the same name).
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadAloudAsk {
    pub translation: String,
    pub book_code: String,
    pub chapter: u16,
    /// None = the language's first voice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Recording {
    Ready(ChapterAudio),
    Preparing(Preparing),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChapterAudio {
    pub url: String,
    pub voice: String,
    /// Seconds.
    pub duration: f64,
    pub cached: bool,
    pub verses: Vec<VerseStart>,
}

/// Where a verse starts in the recording.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VerseStart {
    pub verse: u16,
    /// Seconds.
    pub start: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preparing {
    pub preparing: bool,
    pub message: String,
}
