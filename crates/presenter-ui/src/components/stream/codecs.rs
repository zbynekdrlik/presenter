//! Which of a file's two addresses this browser plays (#1188).
//!
//! OBS brings the licensed codecs, a plain Chromium (vswitcher, streamer) does
//! not. The browser says it itself, so nobody sets anything. What it cannot play
//! and what has no copy yet is left out of the list: the next item is better than
//! a black picture, and the list is read again soon.

use leptos::web_sys::HtmlMediaElement;
use presenter_core::{PlainCopy, PlaybackItem, PlaybackSong};
use wasm_bindgen::JsCast;

/// H.264 with AAC, as a film from a camera or a phone.
const FILM: &str = "video/mp4; codecs=\"avc1.640028, mp4a.40.2\"";
/// AAC, as a song from a shop.
const SONG: &str = "audio/mp4; codecs=\"mp4a.40.2\"";

fn plays(what: &str) -> bool {
    leptos::prelude::document()
        .create_element("video")
        .ok()
        .and_then(|video| video.dyn_into::<HtmlMediaElement>().ok())
        .is_some_and(|video| !video.can_play_type(what).is_empty())
}

pub fn films(items: Vec<PlaybackItem>) -> Vec<PlaybackItem> {
    let has_codecs = plays(FILM);
    let here = |item: PlaybackItem| {
        let url = item.copy.address(&item.url, has_codecs)?.to_string();
        Some(PlaybackItem {
            url,
            copy: PlainCopy::NotNeeded,
            ..item
        })
    };
    items.into_iter().filter_map(here).collect()
}

pub fn songs(songs: Vec<PlaybackSong>) -> Vec<PlaybackSong> {
    let has_codecs = plays(SONG);
    let here = |song: PlaybackSong| {
        let url = song.copy.address(&song.url, has_codecs)?.to_string();
        Some(PlaybackSong {
            url,
            copy: PlainCopy::NotNeeded,
            ..song
        })
    };
    songs.into_iter().filter_map(here).collect()
}
