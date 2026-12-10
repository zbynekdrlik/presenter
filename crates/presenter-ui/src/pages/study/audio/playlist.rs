//! A reading-plan day read aloud (#1067): the day's passage ranges in order,
//! over the SAME chapter recordings as "▶ Počúvať" (#1051). A range of the
//! chapter already loaded is a seek in its file; another chapter is the usual
//! `start` (cached on the server, never paid twice). A range ends where its
//! last verse's successor starts (or at the file's end).

use leptos::prelude::*;

use super::super::{ChapterPlace, Study};
use super::{element, on_time, start, start_playing, unlock, Track};
use crate::api::study_audio::ChapterAudio;
use crate::state::reading_plan::PlayItem;

/// A range ends this much early: `timeupdate` fires ~4× a second, so the
/// next verse's first syllable is not heard.
const END_EARLY_SECONDS: f64 = 0.1;

/// The day being read: `key` names it (`<plan>:<day>`), `index` the range.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::pages::study) struct Playlist {
    pub key: String,
    pub items: Vec<PlayItem>,
    pub index: usize,
}

fn place_of(item: &PlayItem) -> ChapterPlace {
    ChapterPlace {
        translation: item.translation.clone(),
        book: item.book.clone(),
        chapter: item.chapter,
    }
}

/// "▶ Počúvať deň": inside the tap (the element is unlocked here), from the
/// day's first range. `false` = nothing of the day can be read.
pub(in crate::pages::study) fn play_day(s: Study, key: String, items: Vec<PlayItem>) -> bool {
    if items.is_empty() {
        return false;
    }
    if let Some(media) = element(s) {
        unlock(&media);
    }
    s.audio.playlist.set(Some(Playlist {
        key,
        items,
        index: 0,
    }));
    start_item(s, 0);
    true
}

/// The passage of the day `key` being read, for its heading's mark.
pub(in crate::pages::study) fn reading_passage(s: Study, key: &str) -> Option<usize> {
    s.audio.playlist.with(|list| {
        let list = list.as_ref().filter(|list| list.key == key)?;
        list.items.get(list.index).map(|item| item.passage)
    })
}

fn start_item(s: Study, index: usize) {
    let Some(item) = s.audio.playlist.with_untracked(|list| {
        list.as_ref()
            .and_then(|list| list.items.get(index).cloned())
    }) else {
        return;
    };
    let place = place_of(&item);
    let loaded = s.audio.track.with_untracked(|track| match track {
        Track::Ready(held, audio) if *held == place => {
            Some(super::start_of(&audio.verses, item.from))
        }
        _ => None,
    });
    match (loaded, element(s)) {
        (Some(at), Some(media)) => {
            media.set_current_time(at);
            on_time(s, at);
            start_playing(&media);
        }
        _ => start(s, place, item.from),
    }
}

/// Where the range ending with verse `to` stops in its chapter's file.
fn end_of(audio: &ChapterAudio, to: u16) -> Option<f64> {
    audio
        .verses
        .iter()
        .find(|verse| verse.verse > to)
        .map(|verse| verse.start)
}

/// Every `timeupdate`: past the range's end, the next range (`true`).
pub(super) fn on_time_reached(s: Study, time: f64) -> bool {
    let ended = s.audio.playlist.with_untracked(|list| {
        let item = list.as_ref()?.items.get(list.as_ref()?.index)?.clone();
        s.audio.track.with_untracked(|track| match track {
            Track::Ready(place, audio) if *place == place_of(&item) => {
                end_of(audio, item.to).map(|end| time + END_EARLY_SECONDS >= end)
            }
            _ => None,
        })
    });
    let ended = ended == Some(true);
    if ended {
        advance(s);
    }
    ended
}

/// The file ended: the next range (`true`), or no day is being read.
pub(super) fn on_ended(s: Study) -> bool {
    if s.audio.playlist.with_untracked(Option::is_none) {
        return false;
    }
    advance(s);
    true
}

fn advance(s: Study) {
    let next = s.audio.playlist.with_untracked(|list| {
        list.as_ref()
            .map(|list| list.index + 1)
            .filter(|next| list.as_ref().is_some_and(|list| *next < list.items.len()))
    });
    match next {
        Some(index) => {
            s.audio.playlist.update(|list| {
                if let Some(list) = list {
                    list.index = index;
                }
            });
            start_item(s, index);
        }
        None => {
            // The day is read: stop here, the bar stays for a replay.
            s.audio.playlist.set(None);
            if let Some(media) = element(s) {
                let _ = media.pause();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::study_audio::VerseStart;

    #[test]
    fn a_range_ends_where_the_next_verse_starts_or_at_the_file_end() {
        let audio = ChapterAudio {
            url: "/x.mp3".to_string(),
            voice: "Adrian".to_string(),
            duration: 9.0,
            verses: [(1, 0.0), (2, 3.0), (4, 6.0)]
                .into_iter()
                .map(|(verse, start)| VerseStart { verse, start })
                .collect(),
        };
        assert_eq!(end_of(&audio, 1), Some(3.0));
        // Verse 3 has no recording of its own: the range runs to verse 4.
        assert_eq!(end_of(&audio, 2), Some(6.0));
        assert_eq!(end_of(&audio, 3), Some(6.0));
        assert_eq!(end_of(&audio, 4), None);
    }
}
