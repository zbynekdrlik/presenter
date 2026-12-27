//! One Bible place of the study reader (#1048), what its sheet shows. The marks
//! in the text come with the chapter. The dataset numbers its verses like the
//! KJV; they are answered in the numbers of the translation being read (#1052).

use axum::extract::State;
use axum::Router;
use presenter_api::study::sheets::{Place, ReadPlace};
use presenter_core::bible::places::{parse_place_verse, PlaceRecord};
use tracing::{debug, instrument};

use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::AppState;

/// What the sheet credits.
pub(crate) const SOURCE: &str = "OpenBible.info (CC BY 4.0)";

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadPlace, place)
        .merge(story::routes())
        .merge(questions::routes())
        .merge(captions::routes())
}

mod captions;
pub(super) mod links;
mod questions;
pub(super) mod story;

fn sheet(place: &PlaceRecord) -> Place {
    let verses = place.verses.iter();
    Place {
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
        verses: verses.filter_map(|raw| parse_place_verse(raw)).collect(),
        source: SOURCE.to_string(),
    }
}

#[instrument(skip(state))]
async fn place(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<ReadPlace>,
) -> Result<Place, AppError> {
    let mut sheet = sheet(story::place(&id)?);
    if let Some(numbering) = story::numbering(&state, ask.translation.as_deref()).await? {
        sheet.verses = numbering.renumber_all(sheet.verses);
        debug!(%id, translation = ?ask.translation, "place verses renumbered");
    }
    Ok(sheet)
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
