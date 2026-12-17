//! The era SCENE of a chapter (#1089): ONE structured call through the site's
//! AI backend with the chapter's places from our table (ids, Slovak names,
//! coordinates; never Bible text), checked by the core's `parse_scene`, which
//! drops what it cannot trust and counts it.

use presenter_core::bible::canonical_book_by_code;
use presenter_core::bible::place_story::{
    parse_scene, scene_messages, scene_schema, PlaceScene, SceneDrops,
};

use super::PlaceStories;
use crate::ai::client::{call_structured, CallLimits};
use crate::ai::AiSettings;
use crate::state::study_places;

/// Why there is no scene, in the words the sheet shows.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SceneFailure {
    #[error("AI mapa obdobia zlyhala — skús znova.")]
    Model(#[source] anyhow::Error),
    #[error("AI nevrátila použiteľnú mapu obdobia — skús znova.")]
    Answer(String),
}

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
    settings: &AiSettings,
    (book, chapter): (&str, u16),
    places: &[(String, String, [f64; 2])],
    tapped: &str,
) -> Result<(PlaceScene, SceneDrops), SceneFailure> {
    let config = &stories.config;
    let book_name = canonical_book_by_code(book).map_or(book, |b| b.english_name);
    let messages = scene_messages(book_name, book, chapter, places, tapped);
    let limits = CallLimits {
        max_tokens: config.max_tokens,
        timeout: config.model_timeout,
    };
    let started = std::time::Instant::now();
    let response = call_structured(&messages, settings, scene_schema(), limits)
        .await
        .map_err(SceneFailure::Model)?;
    let usage = response.usage.as_ref();
    let choice = response.choices.first();
    let text = choice
        .and_then(|c| c.message.content.as_deref())
        .ok_or_else(|| SceneFailure::Answer("no content".into()))?;
    let (scene, drops) =
        parse_scene(text, &known_place).map_err(|err| SceneFailure::Answer(err.to_string()))?;
    tracing::info!(
        target: "presenter::study::places",
        scene = %format!("{book}.{chapter}"),
        model = %settings.model,
        ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        prompt_tokens = usage.and_then(|u| u.prompt_tokens),
        completion_tokens = usage.and_then(|u| u.completion_tokens),
        cost_usd = usage.and_then(|u| u.cost),
        areas = scene.areas.len(),
        routes = scene.routes.len(),
        points = scene.points.len(),
        dropped_areas = drops.areas,
        dropped_stops = drops.stops,
        dropped_points = drops.points,
        "era scene answered"
    );
    Ok((scene, drops))
}
