//! #1048: a place's sheet over HTTP.

use axum::http::{Method, StatusCode};

use crate::router::asked::raw;
use crate::state::AppState;

#[tokio::test]
async fn a_place_answers_with_its_map_facts_and_verses() {
    let state = AppState::in_memory().await.expect("state");
    let uri = "/bible/study/places/a0a52ec";
    let (status, json) = raw(&state, Method::GET, uri, None).await;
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
    let state = AppState::in_memory().await.expect("state");
    let uri = "/bible/study/places/a000000";
    let (status, _) = raw(&state, Method::GET, uri, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
