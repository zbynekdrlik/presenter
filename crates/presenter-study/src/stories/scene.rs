//! The land in the time of a chapter (#1089): one structured call with the
//! chapter's places from our table (ids, Slovak names, coordinates), checked by
//! the core's `parse_scene`, which drops what it cannot trust and counts it.

use presenter_ai::told::Words;
use presenter_ai::{Ai, Answer};
use presenter_api::study::stories::SceneAsk;
use presenter_core::bible::canonical_book_by_code;
use presenter_core::bible::place_story::{parse_scene, scene_messages, scene_schema, PlaceScene};
use presenter_core::bible::places::PlaceRecord;
use presenter_kit::Refusal;

use super::{Stories, LOG_TARGET};
use crate::reader::numbering;
use crate::tables;

/// At most this many places go into the prompt.
const MAX_PLACES: usize = 40;

const WORDS: Words = Words {
    failed: "AI mapa obdobia zlyhala — skús znova.",
    unusable: "AI nevrátila použiteľnú mapu obdobia — skús znova.",
};

/// Which scene is made: `chapter` as the KJV numbers it.
#[derive(Debug, Clone)]
pub(super) struct SceneOf {
    pub(super) book: String,
    pub(super) chapter: u16,
    pub(super) tapped: &'static PlaceRecord,
}

impl SceneOf {
    /// The chapter's places, its neighbours' and the tapped one: id, Slovak
    /// name, `[lon, lat]`.
    fn places(&self) -> Vec<(String, String, [f64; 2])> {
        let mut places = tables::places().chapter_places(&self.book, self.chapter, MAX_PLACES);
        if !places.iter().any(|place| place.id == self.tapped.id) {
            places.push(self.tapped);
        }
        places
            .into_iter()
            .filter_map(|place| Some((place.id.clone(), place.name.clone(), place.lonlat?)))
            .collect()
    }
}

/// A place of our table for the route's stops: its Slovak name and coordinates.
fn known_place(id: &str) -> Option<(String, [f64; 2])> {
    let place = tables::place(id).ok()?;
    Some((place.name.clone(), place.lonlat?))
}

pub(super) async fn make_scene(
    stories: &Stories,
    ai: &Ai,
    scene: &SceneOf,
) -> Result<PlaceScene, &'static str> {
    let (book, chapter) = (scene.book.as_str(), scene.chapter);
    let book_name = canonical_book_by_code(book).map_or(book, |b| b.english_name);
    let messages = scene_messages(
        book_name,
        book,
        chapter,
        &scene.places(),
        &scene.tapped.name,
    );
    let question = stories.config.question(&messages, scene_schema());
    let read = |answer: Answer| parse_scene(&answer.text, &known_place);
    let (scene, drops) = ai
        .ask(question, read)
        .await
        .map_err(|err| WORDS.told(&err))?;
    tracing::info!(
        target: LOG_TARGET,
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

impl Stories {
    /// The scene's chapter in the KJV's numbering.
    pub(super) async fn kjv_chapter(&self, ask: &SceneAsk) -> anyhow::Result<(String, u16)> {
        let book = canonical_book_by_code(&ask.book)
            .ok_or_else(|| Refusal::not_there("Kniha neexistuje"))?
            .code;
        if ask.chapter == 0 {
            return Err(Refusal::not_there("Kapitola neexistuje").into());
        }
        let numbering = numbering(&self.scripture, ask.translation.as_deref()).await?;
        let chapter = numbering.map_or(ask.chapter, |numbering| {
            numbering.kjv_place(book, (ask.chapter, 1)).0
        });
        Ok((book.to_string(), chapter))
    }
}
