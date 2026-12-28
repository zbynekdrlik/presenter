//! A reading-plan day read aloud (#1067): the day's passage ranges in order,
//! over the SAME chapter recordings as "▶ Počúvať" (#1051). Each range plays
//! as its OWN small file the server cuts from the chapter's recording at frame
//! boundaries (`…/file/<key>.mp3?from=A&to=B`): it starts at 0 (no seek, which
//! is approximate in an MP3 on iOS) and its `ended` is the range's end (no
//! `timeupdate` end detection, ~4 Hz, which let the next verse be heard). A
//! short gain fade in and out (`fade.rs`) softens each cut. Another chapter is
//! the usual `start` first (cached on the server, never paid twice). A range
//! that says its place first (#1171) has it at the start of the same file.

use leptos::prelude::*;
use presenter_api::study::audio::{
    ChapterAudio, PlaceAsk, PlaceAudio, ReadAloud, ReadAloudAsk, Recording,
};

use super::super::{ChapterPlace, Study};
use super::{
    ask_for, element, fade, on_time, play_now, start, unlock, untouch, Track, PREPARING_POLLS,
    PREPARING_POLL_MS, UNLOCK_CLIP,
};
use crate::api::call::call;
use crate::state::reading_plan::PlayItem;
use crate::state::study_audio::{end_of, slice_url, start_of, FileClock, FADE_ARM_SECONDS};

/// The day being read: `key` names it (`<plan>:<day>`), `index` the range.
/// `plan_day` = the reading-plan day it is (a bookmark folder has none): only
/// a plan day may go on with the next one at its end.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::pages::study) struct Playlist {
    pub key: String,
    pub items: Vec<PlayItem>,
    pub index: usize,
    pub plan_day: Option<u16>,
}

fn place_of(item: &PlayItem) -> ChapterPlace {
    ChapterPlace {
        translation: item.translation.clone(),
        book: item.book.clone(),
        chapter: item.chapter,
    }
}

/// "▶ Počúvať deň": inside the tap (the element is unlocked here), from the
/// day's first range. `false` = nothing of the day can be read. Also the next
/// plan day once a day ended (the element is unlocked by then, #1067).
pub(in crate::pages::study) fn play_day(
    s: Study,
    key: String,
    items: Vec<PlayItem>,
    plan_day: Option<u16>,
) -> bool {
    play_from(s, key, items, 0, plan_day)
}

/// A tap on a plan verse (owner 10.12.2026): the day is read from THAT verse
/// on — its range starts there, the ranges after it follow. `false` = the
/// verse is in no range of the day.
pub(in crate::pages::study) fn play_day_from_verse(
    s: Study,
    key: String,
    mut items: Vec<PlayItem>,
    passage: usize,
    chapter: u16,
    verse: u16,
    plan_day: Option<u16>,
) -> bool {
    let Some(index) = items.iter().position(|item| {
        item.passage == passage && item.chapter == chapter && (item.from..=item.to).contains(&verse)
    }) else {
        return false;
    };
    items[index].read_from(verse);
    play_from(s, key, items, index, plan_day)
}

fn play_from(
    s: Study,
    key: String,
    items: Vec<PlayItem>,
    index: usize,
    plan_day: Option<u16>,
) -> bool {
    if items.get(index).is_none() {
        return false;
    }
    if let Some(media) = element(s) {
        unlock(&media);
        fade::install(s, &media);
    }
    // The tap that started the day is no reason to hold the follow.
    untouch(s);
    s.audio.playlist.set(Some(Playlist {
        key,
        items,
        index,
        plan_day,
    }));
    start_item(s, index);
    true
}

/// The list of the `family` (a folder, #1070) was read again and is no longer
/// the list being read (`key`): a bookmark deleted or moved in the sheet. Its
/// reading stops — the older list's passage indices no longer match the page.
pub(in crate::pages::study) fn stop_if_stale(s: Study, family: &str, key: &str) {
    let stale = s.audio.playlist.with_untracked(|list| {
        list.as_ref()
            .is_some_and(|list| list.key != key && list.key.starts_with(family))
    });
    if stale {
        super::close(s);
    }
}

/// The reading-plan day being read aloud.
pub(in crate::pages::study) fn plan_day(s: Study) -> Option<u16> {
    let playlist = s.audio.playlist;
    playlist.with(|list| list.as_ref().and_then(|list| list.plan_day))
}

/// The passage of the day `key` being read, for its heading's mark.
pub(in crate::pages::study) fn reading_passage(s: Study, key: &str) -> Option<usize> {
    s.audio.playlist.with(|list| {
        let list = list.as_ref().filter(|list| list.key == key)?;
        list.items.get(list.index).map(|item| item.passage)
    })
}

/// The verse of the day `key` being read: (passage, chapter, verse), for the
/// verse's own mark and the follow.
pub(in crate::pages::study) fn reading_verse(s: Study, key: &str) -> Option<(usize, u16, u16)> {
    let (passage, chapter) = s.audio.playlist.with(|list| {
        let list = list.as_ref().filter(|list| list.key == key)?;
        list.items
            .get(list.index)
            .map(|item| (item.passage, item.chapter))
    })?;
    let verse = s.audio.verse.get()?;
    Some((passage, chapter, verse))
}

/// The range being read, when it is one of `place`'s chapter.
fn item_of<T>(s: Study, place: &ChapterPlace, of: impl FnOnce(&PlayItem) -> T) -> Option<T> {
    s.audio.playlist.with_untracked(|list| {
        let list = list.as_ref()?;
        let item = list.items.get(list.index)?;
        (place_of(item) == *place).then(|| of(item))
    })
}

/// The range `place`'s recording is to play as, when the day being read is on
/// a range of that chapter: (from, to).
pub(super) fn range_for(s: Study, place: &ChapterPlace) -> Option<(u16, u16)> {
    item_of(s, place, |item| (item.from, item.to))
}

/// What the voice says before that range.
pub(super) fn place_said(s: Study, place: &ChapterPlace) -> Option<PlaceAsk> {
    item_of(s, place, |item| item.place.clone()).flatten()
}

/// The range of `place` being read goes on from `verse`: another voice, or
/// another try, does not begin it again.
pub(super) fn read_on_from(s: Study, place: &ChapterPlace, verse: u16) {
    s.audio.playlist.update(|list| {
        let item = list
            .as_mut()
            .and_then(|list| list.items.get_mut(list.index));
        let holds = |item: &&mut PlayItem| {
            place_of(item) == *place && (item.from..=item.to).contains(&verse)
        };
        if let Some(item) = item.filter(holds) {
            item.read_from(verse);
        }
    });
}

/// The next range of the day, when only its place is to be recorded: it is of
/// the chapter being read. Another chapter is not asked for ahead: it might be
/// paid and never heard.
fn next_place(s: Study) -> Option<ReadAloudAsk> {
    let (now, next) = s.audio.playlist.with_untracked(|list| {
        let list = list.as_ref()?;
        let next = list.items.get(list.index + 1)?;
        Some((list.items.get(list.index)?.clone(), next.clone()))
    })?;
    let place = place_of(&next);
    let said = next.place.filter(|_| place_of(&now) == place)?;
    Some(ask_for(s, &place, Some(said)))
}

/// While a range is read, the place of the next one is recorded.
fn look_ahead(s: Study) {
    let Some(ask) = next_place(s) else {
        return;
    };
    leptos::task::spawn_local(async move {
        for _ in 0..PREPARING_POLLS {
            match call(ReadAloud, (), ask.clone()).await {
                // Without its place it is asked for again when its turn comes.
                Ok(Recording::Ready(audio)) if audio.place.is_some() => {
                    s.audio.ahead.set_value(Some((ask, audio)));
                    return;
                }
                Ok(Recording::Preparing(_)) => {
                    gloo_timers::future::TimeoutFuture::new(PREPARING_POLL_MS).await;
                }
                Ok(Recording::Ready(_)) | Err(_) => return,
            }
            if next_place(s).as_ref() != Some(&ask) {
                return;
            }
        }
    });
}

/// The recording asked for ahead, if it is what `ask` wants now.
pub(super) fn asked_ahead(s: Study, ask: &ReadAloudAsk) -> Option<ChapterAudio> {
    let ahead = s.audio.ahead.try_update_value(Option::take).flatten();
    ahead
        .filter(|(asked, _)| asked == ask)
        .map(|(_, audio)| audio)
}

/// The last verse of the range playing (a verse after it is never shown).
pub(super) fn range_end(s: Study) -> Option<u16> {
    s.audio.playlist.with_untracked(|list| {
        let list = list.as_ref()?;
        list.items.get(list.index).map(|item| item.to)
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
        Track::Ready(held, audio) if *held == place => Some(audio.clone()),
        _ => None,
    });
    match loaded.filter(|_| item.place.is_none()) {
        Some(audio) => play_range(s, &audio, None, item.from, item.to),
        None => {
            // Another chapter, or a place to say: what plays stops now, not
            // when the next recording is ready.
            if let Some(media) = element(s) {
                let _ = media.pause();
            }
            start(s, place, item.from);
        }
    }
}

/// Plays the range `from..=to` of a loaded chapter recording as its own file
/// from 0, led by its `place`.
pub(super) fn play_range(
    s: Study,
    audio: &ChapterAudio,
    place: Option<&PlaceAudio>,
    from: u16,
    to: u16,
) {
    let Some(media) = element(s) else {
        return;
    };
    s.audio.clock.set_value(FileClock {
        lead: place.map_or(0.0, |place| place.duration),
        start: start_of(&audio.verses, from),
    });
    s.audio.seek_to.set_value(None);
    s.audio.fade_armed.set_value(false);
    fade::silence(s);
    on_time(s, 0.0);
    let place = place.map(|place| place.key.as_str());
    media.set_src(&slice_url(&audio.url, from, to, place));
    media.set_playback_rate(s.audio.speed.get_untracked());
    play_now(s, &media);
    look_ahead(s);
}

/// Every `timeupdate` of a range (`time` = the range file's own clock): close
/// to its end the fade out is scheduled once, to end with the file.
pub(super) fn on_range_time(s: Study, time: f64) {
    if s.audio.fade_armed.get_value() {
        return;
    }
    let Some(media) = element(s) else {
        return;
    };
    let length = media.duration();
    let length = if length.is_finite() && length > 0.0 {
        length
    } else {
        match current_length(s) {
            Some(length) => length,
            None => return,
        }
    };
    let rate = media.playback_rate().max(0.1);
    let wall = (length - time) / rate;
    if wall <= FADE_ARM_SECONDS {
        s.audio.fade_armed.set_value(true);
        fade::fade_out(s, wall.max(0.0));
    }
}

/// The range file's length from the chapter's verse starts (before the
/// element knows its duration).
fn current_length(s: Study) -> Option<f64> {
    let to = range_end(s)?;
    let clock = s.audio.clock.get_value();
    s.audio.track.with_untracked(|track| match track {
        Track::Ready(_, audio) => {
            clock.file_time(end_of(&audio.verses, to).unwrap_or(audio.duration))
        }
        _ => None,
    })
}

/// The file ended. While a day is read this is never the reader's next-chapter
/// continue (`true`); only the end of the range's OWN recording moves on —
/// not the unlock clip's, not the end of a file left while the next one is
/// prepared.
pub(super) fn on_ended(s: Study) -> bool {
    let Some(item) = s.audio.playlist.with_untracked(|list| {
        list.as_ref()
            .and_then(|list| list.items.get(list.index).cloned())
    }) else {
        return false;
    };
    let ours = s.audio.track.with_untracked(|track| match track {
        Track::Ready(place, _) => *place == place_of(&item),
        _ => false,
    });
    let unlock_clip = element(s).is_some_and(|media| media.src() == UNLOCK_CLIP);
    if ours && !unlock_clip {
        advance(s);
    }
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
            // A plan day with "Pokračovať ďalším dňom" on goes on with the
            // next day (owner 10.12.2026); the plan's last day stops.
            let day = s
                .audio
                .playlist
                .with_untracked(|list| list.as_ref().and_then(|list| list.plan_day));
            if day.is_some_and(|day| super::super::plan::continue_after(s, day)) {
                return;
            }
            // The day is read: stop here, the bar stays for a replay.
            s.audio.playlist.set(None);
            if let Some(media) = element(s) {
                let _ = media.pause();
            }
        }
    }
}
