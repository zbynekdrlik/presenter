//! Songs and AbleSet's songs for the tests of what needs no database.

use std::collections::HashMap;
use std::sync::Arc;

use presenter_core::{
    resolve_sequence, PresentationId, Slide, SlideContent, SlideGroup, SlideId, SlideText,
};

use crate::playing::{NowPlaying, PlayedSong, Reading};
use crate::song::{OnStage, Song};

/// "Verse 1: Amazing grace" is a slide with its group, "Amazing grace" one
/// without.
pub(crate) fn slide(order: u32, words: &str) -> Slide {
    let (group, words) = match words.split_once(": ") {
        Some((group, words)) => (Some(SlideGroup::new(group)), words),
        None => (None, words),
    };
    let text = |text: &str| SlideText::new(text).expect("a text");
    Slide::new(
        order,
        SlideContent::new(text(words), text(""), text(""), group),
    )
}

pub(crate) fn slides(words: &[&str]) -> Vec<Slide> {
    let slides = (0..).zip(words).map(|(order, words)| slide(order, words));
    slides.collect()
}

pub(crate) fn song(name: &str, words: &[&str]) -> Arc<Song> {
    Arc::new(Song {
        id: PresentationId::new(),
        name: name.to_string(),
        library: "Hymns".to_string(),
        slides: resolve_sequence(&slides(words)),
        colors: HashMap::from([("Verse 1".to_string(), "#2040E0".to_string())]),
        version: 1,
    })
}

impl Song {
    pub(crate) fn slide(&self, at: usize) -> SlideId {
        self.slides[at].id
    }
}

/// `song` with its slide `at` on the stage.
pub(crate) fn on_stage(song: &Arc<Song>, at: usize) -> OnStage {
    OnStage {
        slide: Some(song.slide(at)),
        ..OnStage::without_a_slide(Some(Arc::clone(song)))
    }
}

/// AbleSet plays `name`, which is `ours` when Presenter has it.
pub(crate) fn plays(name: &str, ours: Option<&Arc<Song>>) -> Arc<Reading> {
    Arc::new(Reading {
        now: now_plays(name),
        ours: ours.cloned(),
        version: 1,
    })
}

/// A song's id in AbleSet is its name here.
pub(crate) fn now_plays(name: &str) -> NowPlaying {
    NowPlaying {
        song_id: Some(name.to_string()),
        song: name.get(..3).map(|number| PlayedSong {
            name: name.to_string(),
            number: number.to_string(),
            next_name: None,
        }),
        library: "Hymns".to_string(),
        digits: 3,
    }
}
