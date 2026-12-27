//! What the AI wrote for a sheet, made once on a tap and stored (#1089).
//!
//! A `Start…` answers at once with the state; the page asks again while it
//! runs. Every one of them is refused with 409 where the site makes no stories
//! and with 429 past the day's cap, except the captions: a sheet without them
//! shows the texts as they are.

use presenter_core::bible::place_story::{
    CaptionTexts, PersonStory, PlaceArticle, PlaceScene, QuestionList,
};
use presenter_core::bible::text_refs::ArticleLinks;
use serde::{Deserialize, Serialize};

use super::sheets::Reader;

crate::endpoints! {
    ReadPlaceArticle = Get "/bible/study/places/{id}/article" (at: String, ask: Reader) => Story<PlaceArticle>;
    StartPlaceArticle = Post "/bible/study/places/{id}/article" (at: String, ask: StoryAsk) => Story<PlaceArticle>;
    ReadThingArticle = Get "/bible/study/things/{id}/article" (at: String, ask: Reader) => Story<PlaceArticle>;
    StartThingArticle = Post "/bible/study/things/{id}/article" (at: String, ask: StoryAsk) => Story<PlaceArticle>;
    ReadPersonStory = Get "/bible/study/people/{id}/story" (at: String, ask: Reader) => Story<PersonStory>;
    StartPersonStory = Post "/bible/study/people/{id}/story" (at: String, ask: StoryAsk) => Story<PersonStory>;
    /// The land in the time of the chapter being read, with the tapped place in it.
    ReadScene = Get "/bible/study/places/{id}/scene" (at: String, ask: SceneAsk) => Story<PlaceScene>;
    StartScene = Post "/bible/study/places/{id}/scene" (at: String, ask: SceneStart) => Story<PlaceScene>;
    /// The photo captions and video titles in Slovak, as stored (#1117).
    ReadPlaceCaptions = Get "/bible/study/places/{id}/captions" (at: String) => CaptionTexts;
    StartPlaceCaptions = Post "/bible/study/places/{id}/captions" (at: String) => CaptionTexts;
    ReadThingCaptions = Get "/bible/study/things/{id}/captions" (at: String) => CaptionTexts;
    StartThingCaptions = Post "/bible/study/things/{id}/captions" (at: String) => CaptionTexts;
    /// A reader's own questions about a place (#1101); each change answers with the new list.
    ReadQuestions = Get "/bible/study/places/{id}/questions" (at: String, ask: Reader) => QuestionList;
    AskQuestion = Post "/bible/study/places/{id}/questions" (at: String, ask: Question) => QuestionList;
    /// Put an answer into the place's information or take it out.
    KeepQuestion = Put "/bible/study/places/{id}/questions/{question}" (at: (String, i32), ask: Keep) => QuestionList;
    /// Drop one that is not part of it.
    DropQuestion = Delete "/bible/study/places/{id}/questions/{question}" (at: (String, i32), ask: Reader) => QuestionList;
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryAsk {
    /// None = the KJV's numbers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
    /// Make it again although one is stored.
    #[serde(default)]
    pub update: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneAsk {
    /// The chapter being read, in its translation's numbers.
    pub book: String,
    pub chapter: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneStart {
    #[serde(flatten)]
    pub scene: SceneAsk,
    /// Make it again although one is stored.
    #[serde(default)]
    pub update: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub question: String,
    /// „Skúsiť znova“: the failed question this one stands for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keep {
    pub kept: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StoryState {
    Missing,
    Running,
    Ready,
    Failed,
    /// This site makes no stories.
    Off,
}

impl StoryState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Running => "running",
            Self::Ready => "ready",
            Self::Failed => "failed",
            Self::Off => "off",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Story<T> {
    pub state: StoryState,
    /// A stored story is being made again; it stays shown meanwhile.
    #[serde(default)]
    pub updating: bool,
    #[serde(default = "Option::default", skip_serializing_if = "Option::is_none")]
    pub body: Option<T>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_version: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_at: Option<String>,
    /// Why the latest try failed; a failed update keeps the body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The Bible references in the text (#1100); a scene has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub links: Option<ArticleLinks>,
}

impl<T> Story<T> {
    /// Nothing is written: not yet, or never here.
    #[must_use]
    pub fn unwritten(state: StoryState) -> Self {
        Self {
            state,
            updating: false,
            body: None,
            model: None,
            prompt_version: None,
            ready_at: None,
            error: None,
            links: None,
        }
    }

    /// It is being made now, for the first time or again.
    #[must_use]
    pub fn running(&self) -> bool {
        self.state == StoryState::Running || self.updating
    }
}
