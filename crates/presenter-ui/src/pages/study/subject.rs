//! What an article is about, and the four requests that make and read it.

use presenter_api::study::sheets::Reader;
use presenter_api::study::stories::{
    ReadPlaceArticle, ReadPlaceCaptions, ReadThingArticle, ReadThingCaptions, StartPlaceArticle,
    StartPlaceCaptions, StartThingArticle, StartThingCaptions, Story, StoryAsk,
};
use presenter_core::bible::place_story::{CaptionTexts, PlaceArticle};

use crate::api::call::call;
use crate::api::ApiError;

/// Whose article and Slovak texts are asked for: a place, or a thing (#1129).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    Place(String),
    Thing(String),
}

impl Subject {
    pub async fn read_article(&self, reader: &str) -> Result<Story<PlaceArticle>, ApiError> {
        let ask = Reader::of(reader);
        match self {
            Self::Place(id) => call(ReadPlaceArticle, id.clone(), ask).await,
            Self::Thing(id) => call(ReadThingArticle, id.clone(), ask).await,
        }
    }

    /// Make (or, `update`, remake) the article; answers at once.
    pub async fn start_article(
        &self,
        reader: &str,
        update: bool,
    ) -> Result<Story<PlaceArticle>, ApiError> {
        let ask = StoryAsk {
            translation: Some(reader.to_string()),
            update,
        };
        match self {
            Self::Place(id) => call(StartPlaceArticle, id.clone(), ask).await,
            Self::Thing(id) => call(StartThingArticle, id.clone(), ask).await,
        }
    }

    pub async fn read_captions(&self) -> Result<CaptionTexts, ApiError> {
        match self {
            Self::Place(id) => call(ReadPlaceCaptions, id.clone(), ()).await,
            Self::Thing(id) => call(ReadThingCaptions, id.clone(), ()).await,
        }
    }

    /// Bring the ones still missing; answers at once.
    pub async fn start_captions(&self) -> Result<CaptionTexts, ApiError> {
        match self {
            Self::Place(id) => call(StartPlaceCaptions, id.clone(), ()).await,
            Self::Thing(id) => call(StartThingCaptions, id.clone(), ()).await,
        }
    }
}
