//! The music of an output (#1185): the songs of a Google Drive folder, in a
//! loop, under whatever the page shows.
//!
//! A playback element names the folder and how loud it is, but the PAGE plays
//! it: an element is drawn anew at every change of the output's configuration
//! and with every scene, and the music must not begin anew with it. [`wanted`]
//! says which folders the scenes on the page want to hear; a folder that stays
//! wanted keeps its player, also from one scene to another.
//!
//! A song plays to its end, then the next one in Drive's order. The list is
//! read again every 60 s and interrupts nothing. A song that will not play is
//! passed over after a second, one that stands still without a word after ten to
//! twenty. While nobody shows the page (OBS hides it, #868)
//! the music rests and goes on from there. A browser that refuses sound before
//! the first click plays from that click on; OBS plays at once.
//!
//! The preview in the editor has no music: the page does not mount this there.

use gloo_timers::callback::{Interval, Timeout};
use leptos::html::Audio;
use leptos::prelude::*;
use presenter_api::stream::files::{Folder, ReadPlayback};
use presenter_core::{
    parse_drive_folder_url, PlaybackMusic, PlaybackSong, StreamElementProps, StreamSceneDef,
};
use wasm_bindgen_futures::JsFuture;

use super::codecs;
use super::element_playback::{page_hidden, release};
use super::playback_model::refetch_delay_ms;
use crate::api::call::call;

/// A song that will not play is passed over after this long: a pause instead of
/// a tight loop when no file of the folder is any good.
const SKIP_MS: u32 = 1_000;
/// A song that is at the same place at two looks stands still: its bytes do not
/// come, and the browser tells neither `ended` nor `error`.
const LOOK_MS: u32 = 10_000;

/// A folder of songs and how loud they are.
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    folder_id: String,
    music: PlaybackMusic,
}

/// The folders the scenes want to hear, each once, as loud as the first scene
/// that names it says. A link that is no folder is nobody's wish.
pub fn wanted<'a>(scenes: impl Iterator<Item = &'a StreamSceneDef>) -> Vec<Wanted> {
    let mut all: Vec<Wanted> = Vec::new();
    for element in scenes.flat_map(|scene| &scene.elements) {
        let StreamElementProps::Playback { music, .. } = &element.props else {
            continue;
        };
        let Ok(folder) = parse_drive_folder_url(&music.source_url) else {
            continue;
        };
        if all.iter().all(|other| other.folder_id != folder.id) {
            all.push(Wanted {
                folder_id: folder.id,
                music: music.clone(),
            });
        }
    }
    all
}

/// The song after `now`: the next one of the list, from the end to its
/// beginning, and the first one when `now` left the list.
fn after<'a>(songs: &'a [PlaybackSong], now: Option<&PlaybackSong>) -> Option<&'a PlaybackSong> {
    let here = now.and_then(|now| songs.iter().position(|song| song.file_id == now.file_id));
    let next = here.map_or(0, |here| (here + 1) % songs.len());
    songs.get(next)
}

/// The song that plays. `turn` tells one playing of a song from the next one.
#[derive(Debug, Clone, PartialEq)]
struct Playing {
    turn: u64,
    song: PlaybackSong,
}

#[derive(Clone, Copy)]
struct Player {
    songs: RwSignal<Vec<PlaybackSong>>,
    now: RwSignal<Option<Playing>>,
    audio: NodeRef<Audio>,
}

impl Player {
    /// `false` once the folder is not wanted any more.
    fn is_alive(self) -> bool {
        self.now.try_with_untracked(|_| ()).is_some()
    }

    fn advance(self) {
        let Some(songs) = self.songs.try_get_untracked() else {
            return;
        };
        let _ = self.now.try_update(|now| {
            let next = after(&songs, now.as_ref().map(|now| &now.song));
            *now = next.map(|song| Playing {
                turn: now.as_ref().map_or(0, |now| now.turn + 1),
                song: song.clone(),
            });
        });
    }

    /// The next song a while after `turn` failed, unless it is over already.
    fn skip_later(self) {
        let turn = move || {
            let now = self.now.try_get_untracked().flatten();
            now.map(|now| now.turn)
        };
        let failed = turn();
        Timeout::new(SKIP_MS, move || {
            if failed.is_some() && turn() == failed {
                self.advance();
            }
        })
        .forget();
    }

    /// Which playing it is and how far, while the song should be heard.
    fn place(self) -> Option<(u64, f64)> {
        let now = self.now.try_get_untracked().flatten()?;
        let audio = self.audio.try_get_untracked().flatten()?;
        let is_heard = !audio.paused() && !page_hidden();
        is_heard.then(|| (now.turn, audio.current_time()))
    }

    /// Play on, unless nobody shows the page.
    fn play(self) {
        let audio = self.audio.try_get_untracked().flatten();
        let Some(audio) = audio.filter(|_| !page_hidden()) else {
            return;
        };
        let Ok(started) = audio.play() else {
            return;
        };
        leptos::task::spawn_local(async move {
            // Refused before the first click, or overtaken by the next song.
            if let Err(err) = JsFuture::from(started).await {
                leptos::logging::log!("stream music: not started: {err:?}");
            }
        });
    }

    fn pause(self) {
        if let Some(audio) = self.audio.try_get_untracked().flatten() {
            let _ = audio.pause();
        }
    }
}

/// Every folder the page wants to hear.
#[component]
pub fn Music(wanted: Memo<Vec<Wanted>>) -> impl IntoView {
    let volume_of = move |folder_id: &str| {
        wanted.with(|all| {
            let this = all.iter().find(|wanted| wanted.folder_id == folder_id);
            this.map_or(0.0, |wanted| wanted.music.volume)
        })
    };
    view! {
        <For
            each=move || wanted.get()
            key=|wanted| wanted.folder_id.clone()
            children=move |Wanted { folder_id, music }| {
                let volume = Memo::new(move |_| volume_of(&folder_id));
                view! { <FolderMusic source_url=music.source_url volume=volume /> }
            }
        />
    }
}

#[component]
fn FolderMusic(source_url: String, volume: Memo<f32>) -> impl IntoView {
    let player = Player {
        songs: RwSignal::new(Vec::new()),
        now: RwSignal::new(None),
        audio: NodeRef::new(),
    };
    read_songs(player, source_url);
    Effect::new(move |_| {
        if let Some(audio) = player.audio.get() {
            audio.set_volume(f64::from(volume.get().clamp(0.0, 1.0)));
        }
    });
    Effect::new(move |_| {
        let Some(audio) = player.audio.get() else {
            return;
        };
        match player.now.get() {
            // The same song again begins anew too: `src` set is a new load.
            Some(now) => {
                audio.set_src(&now.song.url);
                player.play();
            }
            None => release(&audio),
        }
    });
    let mut last = None;
    let looks = Interval::new(LOOK_MS, move || {
        let place = player.place();
        if place.is_some() && place == last {
            leptos::logging::log!("stream music: a song stands still, the next one plays");
            player.advance();
        }
        last = place;
    });
    let looks = StoredValue::new_local(Some(looks));
    let shown = window_event_listener_untyped("visibilitychange", move |_| {
        if page_hidden() {
            player.pause();
        } else {
            player.play();
        }
    });
    let clicked = window_event_listener_untyped("pointerdown", move |_| {
        let audio = player.audio.try_get_untracked().flatten();
        if audio.is_some_and(|audio| audio.paused()) {
            player.play();
        }
    });
    on_cleanup(move || {
        shown.remove();
        clicked.remove();
        let _ = looks.try_update_value(Option::take);
        if let Some(audio) = player.audio.try_get_untracked().flatten() {
            release(&audio);
        }
    });
    let song = move || {
        let now = player.now.get();
        now.map(|now| now.song.file_id)
    };
    view! {
        <audio
            node_ref=player.audio
            data-role="stream-music"
            data-song=song
            preload="auto"
            on:ended=move |_| player.advance()
            on:error=move |_| player.skip_later()
        />
    }
}

/// Read the folder's songs, now and again as long as somebody wants them.
fn read_songs(player: Player, source_url: String) {
    leptos::task::spawn_local(async move {
        let folder = Folder {
            url: source_url.clone(),
        };
        match call(ReadPlayback, (), folder).await {
            Ok(playlist) => take_songs(player, codecs::songs(playlist.songs)),
            Err(err) => leptos::logging::log!("stream music: the songs were not read: {err:?}"),
        }
        let none = player.songs.try_with_untracked(Vec::is_empty);
        Timeout::new(refetch_delay_ms(none.unwrap_or(true)), move || {
            if player.is_alive() {
                read_songs(player, source_url);
            }
        })
        .forget();
    });
}

/// The new list counts from the next song on; the first one starts the music.
fn take_songs(player: Player, songs: Vec<PlaybackSong>) {
    if player.songs.try_set(songs).is_some() {
        return; // nobody wants it any more
    }
    if player.now.try_with_untracked(Option::is_none) == Some(true) {
        player.advance();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::{ContentTransition, Frame, ImageFit, SceneKind, StreamElementDef};

    fn song(id: &str) -> PlaybackSong {
        PlaybackSong {
            file_id: id.to_string(),
            name: format!("{id}.mp3"),
            url: format!("/{id}"),
            copy: Default::default(),
        }
    }

    #[test]
    fn the_songs_go_round_and_a_lost_one_leads_to_the_beginning() {
        let list = [song("a"), song("b")];
        let next = |now: Option<&str>| {
            let now = now.map(song);
            after(&list, now.as_ref()).map(|song| song.file_id.as_str())
        };
        assert_eq!(next(None), Some("a"));
        assert_eq!(next(Some("a")), Some("b"));
        assert_eq!(next(Some("b")), Some("a"));
        assert_eq!(next(Some("gone")), Some("a"));
        assert_eq!(after(&list[..1], Some(&song("a"))), Some(&list[0]));
        assert_eq!(after(&[], Some(&song("a"))), None);
    }

    fn scene(id: i64, music: &[(&str, f32)]) -> StreamSceneDef {
        let element = |(nr, (link, volume)): (usize, &(&str, f32))| StreamElementDef {
            id: id * 10 + nr as i64,
            z_order: 0,
            props: StreamElementProps::Playback {
                source_url: String::new(),
                fit: ImageFit::Contain,
                frame: Frame {
                    x_pct: 0.0,
                    y_pct: 0.0,
                    w_pct: 100.0,
                    h_pct: 100.0,
                },
                opacity: 1.0,
                image_seconds: 5,
                muted: true,
                content_transition: ContentTransition::default(),
                music: PlaybackMusic {
                    source_url: link.to_string(),
                    volume: *volume,
                },
            },
        };
        StreamSceneDef {
            id,
            name: "Scéna".to_string(),
            kind: SceneKind::Base,
            position: 0,
            is_active: true,
            transition_ms: None,
            elements: music.iter().enumerate().map(element).collect(),
            shared_from: None,
            forked_from_scene_id: None,
            shared_with: Vec::new(),
        }
    }

    /// Two scenes with one folder, as during a change of the scene: one player.
    #[test]
    fn a_folder_is_heard_once_and_a_link_that_is_no_folder_never() {
        const A: &str = "https://drive.google.com/drive/folders/1AbCdEfGhIjKlMnOpQrStUvWxYz_-012";
        const B: &str = "https://drive.google.com/drive/folders/1BbCdEfGhIjKlMnOpQrStUvWxYz_-012";
        let again = format!("{A}?usp=sharing");
        let scenes = [
            scene(1, &[("", 0.5), (A, 0.2), ("https://example.com/x", 0.5)]),
            scene(2, &[(&again, 0.9), (B, 0.3)]),
        ];
        let heard = |scenes: &[StreamSceneDef]| -> Vec<(String, f32)> {
            let all = wanted(scenes.iter()).into_iter();
            all.map(|w| (w.music.source_url, w.music.volume)).collect()
        };
        assert_eq!(heard(&scenes), [(A.to_string(), 0.2), (B.to_string(), 0.3)]);
        assert!(heard(&scenes[..0]).is_empty());
    }
}
