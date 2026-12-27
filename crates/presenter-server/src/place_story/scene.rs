//! The era SCENE of a chapter (#1089): ONE structured call through the site's
//! AI backend with the chapter's places from our table (ids, Slovak names,
//! coordinates; never Bible text), checked by the core's `parse_scene`, which
//! drops what it cannot trust and counts it.

use presenter_ai::{Ai, Answer};
use presenter_core::bible::canonical_book_by_code;
use presenter_core::bible::place_story::{parse_scene, scene_messages, scene_schema, PlaceScene};

use super::PlaceStories;
use crate::ai::question::{ask, Words};
use crate::state::study_places;

const WORDS: Words = Words {
    failed: "AI mapa obdobia zlyhala — skús znova.",
    unusable: "AI nevrátila použiteľnú mapu obdobia — skús znova.",
};

/// A place of our table for the prompt and the route stops: its Slovak name
/// and coordinates.
pub(crate) fn known_place(id: &str) -> Option<(String, [f64; 2])> {
    let place = study_places::place(id)?;
    Some((place.name.clone(), place.lonlat?))
}

/// Make the scene of `book` `chapter` (KJV numbering). `places` = (id,
/// Slovak name, [lon, lat]) of the chapter and its neighbours; `tapped` =
/// the tapped place's Slovak name.
pub(crate) async fn make_scene(
    stories: &PlaceStories,
    ai: &Ai,
    (book, chapter): (&str, u16),
    places: &[(String, String, [f64; 2])],
    tapped: &str,
) -> Result<PlaceScene, &'static str> {
    let book_name = canonical_book_by_code(book).map_or(book, |b| b.english_name);
    let messages = scene_messages(book_name, book, chapter, places, tapped);
    let question = stories.config.question(&messages, scene_schema());
    let read = |answer: Answer| parse_scene(&answer.text, &known_place);
    let (scene, drops) = ask(ai, question, read)
        .await
        .map_err(|none| none.told(&WORDS))?;
    tracing::info!(
        target: "presenter::study::places",
        scene = %format!("{book}.{chapter}"),
        areas = scene.areas.len(),
        routes = scene.routes.len(),
        points = scene.points.len(),
        dropped_areas = drops.areas,
        dropped_stops = drops.stops,
        dropped_points = drops.points,
        "era scene answered"
    );
    Ok(scene)
}
