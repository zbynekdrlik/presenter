//! `GET /bible/study/places/{id}` (#1048): one Bible place of the study reader,
//! what its sheet shows. The marks themselves ride on `/bible/study/chapter`.
//! `?translation=` numbers the verses as that translation does (#1052): the
//! dataset numbers like the KJV.

use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use presenter_core::bible::places::{
    parse_place_verse, PlaceFact, PlacePhoto, PlaceRecord, PlaceVerse,
};
use serde::{Deserialize, Serialize};
use tracing::{debug, instrument};

use super::super::AppError;
use crate::state::study_places::{self, Numbering};
use crate::state::AppState;

/// What the sheet credits.
pub(crate) const SOURCE: &str = "OpenBible.info (CC BY 4.0)";

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/bible/study/places/{id}", get(place))
        .merge(story::routes())
        .merge(questions::routes())
        .merge(captions::routes())
}

mod captions;
pub(super) mod links;
mod questions;
pub(super) mod story;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlaceDetailDto {
    id: String,
    name: String,
    english: String,
    kind: String,
    facts: Vec<PlaceFact>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lonlat: Option<[f64; 2]>,
    /// `None` = no location at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    sure: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    radius: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    today: Option<String>,
    photos: Vec<PlacePhoto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    wikidata: Option<String>,
    verses: Vec<PlaceVerse>,
    source: &'static str,
}

impl From<&PlaceRecord> for PlaceDetailDto {
    fn from(place: &PlaceRecord) -> Self {
        Self {
            id: place.id.clone(),
            name: place.name.clone(),
            english: place.english.clone(),
            kind: place.kind.clone(),
            facts: place.facts.clone(),
            lonlat: place.lonlat,
            sure: place.lonlat.and(place.sure),
            radius: place.radius,
            today: place.today.clone(),
            photos: place.photos.clone(),
            wikidata: place.wikidata.clone(),
            verses: place
                .verses
                .iter()
                .filter_map(|raw| parse_place_verse(raw))
                .collect(),
            source: SOURCE,
        }
    }
}

#[derive(Debug, Deserialize)]
struct PlaceQuery {
    /// The translation being read; none = the dataset's (KJV) numbers.
    translation: Option<String>,
}

#[instrument(skip(state))]
async fn place(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<PlaceQuery>,
) -> Result<Json<PlaceDetailDto>, AppError> {
    let place = study_places::place(&id).ok_or_else(|| {
        debug!(id = %id, "no such study place");
        AppError::not_found("Miesto neexistuje")
    })?;
    let mut detail = PlaceDetailDto::from(place);
    let numbering = match query.translation.as_deref() {
        Some(translation) => Numbering::load(&state, translation).await?,
        None => None,
    };
    if let Some(numbering) = numbering {
        detail.verses = detail
            .verses
            .into_iter()
            .map(|verse| numbering.renumber(verse))
            .collect();
        debug!(id = %id, translation = ?query.translation, "place verses renumbered");
    }
    Ok(Json(detail))
}

#[cfg(test)]
mod captions_tests;
#[cfg(test)]
pub(super) mod numbering_tests;
#[cfg(test)]
pub(in crate::router) mod story_tests;

#[cfg(test)]
mod tests {
    use axum::body::{to_bytes, Body};
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    use super::*;

    async fn get_json(uri: &str) -> (StatusCode, serde_json::Value) {
        let state = AppState::in_memory().await.expect("state");
        let response = routes()
            .with_state(state)
            .oneshot(Request::get(uri).body(Body::empty()).expect("request"))
            .await
            .expect("response");
        let status = response.status();
        let body = to_bytes(response.into_body(), 1 << 20).await.expect("body");
        let json = serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
        (status, json)
    }

    #[tokio::test]
    async fn a_place_answers_with_its_map_facts_and_verses() {
        let (status, json) = get_json("/bible/study/places/a0a52ec").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json["name"], "Meteg-Amma");
        assert_eq!(json["sure"], false);
        assert_eq!(json["lonlat"][1].as_f64().map(f64::round), Some(32.0));
        assert_eq!(json["verses"][0]["bookCode"], "2SA");
        assert_eq!(json["verses"][0]["verse"], 1);
        assert_eq!(json["source"], "OpenBible.info (CC BY 4.0)");
        assert!(json["photos"][0]["credit"]
            .as_str()
            .is_some_and(|c| !c.is_empty()));
        assert!(
            json.get("sk").is_none(),
            "matching forms stay on the server"
        );
    }

    #[tokio::test]
    async fn an_unknown_place_is_404() {
        let (status, _) = get_json("/bible/study/places/a000000").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
