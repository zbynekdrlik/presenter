//! The music of an output (#1185): the songs of a Google Drive folder, or uploaded
//! ones (#1202), in a loop, under whatever the page shows.
//!
//! A playback element names the songs and how loud they are, but the PAGE plays
//! them: an element is drawn anew at every change of the output's configuration
//! and with every scene, and the music must not begin anew with it. [`wanted`]
//! says what the scenes on the page want to hear; songs that stay wanted keep
//! their player ([`players`]), also from one scene to another, and also when the
//! element gets other uploaded songs.
//!
//! A song plays to its end, then the next one of the list. A folder is read again
//! every 60 s and interrupts nothing; an uploaded song that is taken away stops. A
//! song that will not play is passed over after a second, one that stands still
//! without a word after ten to twenty. While nobody shows the page (OBS hides it, #868)
//! the music rests and goes on from there. A browser that refuses sound before
//! the first click plays from that click on; OBS plays at once.
//!
//! The preview in the editor has no music: the page does not mount this there.

use gloo_timers::callback::{Interval, Timeout};
use leptos::html::Audio;
use leptos::prelude::*;
use presenter_core::{PlaybackSong, StreamElementProps, StreamSceneDef};
use wasm_bindgen_futures::JsFuture;

use super::codecs;
use super::element_playback::{page_hidden, release};
use super::playback_model::{next_position, refetch_delay_ms};
use super::playlist::Playlist;

/// A song that will not play is passed over after this long: a pause instead of
/// a tight loop when no file of the folder is any good.
const SKIP_MS: u32 = 1_000;
/// A song that is at the same place at two looks stands still: its bytes do not
/// come, and the browser tells neither `ended` nor `error`.
const LOOK_MS: u32 = 10_000;

/// The songs of an element and how loud they are.
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    element: i64,
    songs: Playlist,
    volume: f32,
}

/// What the scenes want to hear, each list once, as loud as the first scene that
/// names it says. A link that is no folder is nobody's wish.
pub fn wanted<'a>(scenes: impl Iterator<Item = &'a StreamSceneDef>) -> Vec<Wanted> {
    let mut all: Vec<Wanted> = Vec::new();
    for element in scenes.flat_map(|scene| &scene.elements) {
        let StreamElementProps::Playback { music, .. } = &element.props else {
            continue;
        };
        let Some(songs) = Playlist::of(&music.files) else {
            continue;
        };
        if all.iter().all(|other| !other.songs.is_same(&songs)) {
            all.push(Wanted {
                element: element.id,
                songs,
                volume: music.volume,
            });
        }
    }
    all
}

/// What is heard, and the number of its player.
#[derive(Debug, Clone, PartialEq)]
struct Heard {
    player: u64,
    what: Wanted,
}

/// Who plays what is wanted now: the player that has these songs already, or the
/// one of the element whose uploaded songs were changed. Only the others are new
/// and begin with their first song.
fn players(before: &[Heard], wanted: Vec<Wanted>) -> Vec<Heard> {
    let mut free: Vec<&Heard> = before.iter().collect();
    let mut take = |is_it: &dyn Fn(&Wanted) -> bool| {
        let at = free.iter().position(|heard| is_it(&heard.what))?;
        Some(free.swap_remove(at).player)
    };
    let is_uploaded = |what: &Wanted| matches!(what.songs, Playlist::Uploaded(_));
    // First whoever has the same songs, also in another scene.
    let same: Vec<_> = wanted
        .iter()
        .map(|now| take(&|before| before.songs.is_same(&now.songs)))
        .collect();
    let next = before.iter().map(|heard| heard.player + 1).max();
    let mut new = next.unwrap_or(0)..;
    let found = wanted.into_iter().zip(same).map(|(what, same)| {
        let changed = |before: &Wanted| {
            before.element == what.element && is_uploaded(before) && is_uploaded(&what)
        };
        let player = same.or_else(|| take(&changed)).or_else(|| new.next());
        let player = player.unwrap_or_default();
        Heard { player, what }
    });
    found.collect()
}

/// The song that plays. `turn` tells one playing of a song from the next one.
#[derive(Debug, Clone, PartialEq)]
struct Playing {
    turn: u64,
    /// Its place in the list.
    at: usize,
    song: PlaybackSong,
}

/// The song after `now`.
fn after(songs: &[PlaybackSong], now: Option<&Playing>) -> Option<Playing> {
    let here = now.map(|now| (now.at, now.song.file_id.as_str()));
    let at = next_position(here, songs, |song| &song.file_id)?;
    Some(Playing {
        turn: now.map_or(0, |now| now.turn + 1),
        at,
        song: songs.get(at)?.clone(),
    })
}

#[derive(Clone, Copy)]
struct Player {
    songs: RwSignal<Vec<PlaybackSong>>,
    now: RwSignal<Option<Playing>>,
    audio: NodeRef<Audio>,
    /// Counts the lists; what was asked for an older one is dropped.
    list: StoredValue<u64>,
}

impl Player {
    /// `false` once other songs are wanted, or none.
    fn plays_list(self, list: u64) -> bool {
        self.list.try_get_value() == Some(list)
    }

    fn advance(self) {
        let Some(songs) = self.songs.try_get_untracked() else {
            return;
        };
        let _ = self
            .now
            .try_update(|now| *now = after(&songs, now.as_ref()));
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

/// Everything the page wants to hear.
#[component]
pub fn Music(wanted: Memo<Vec<Wanted>>) -> impl IntoView {
    let heard = Memo::new(move |before: Option<&Vec<Heard>>| {
        players(before.map_or(&[], Vec::as_slice), wanted.get())
    });
    let of = move |player: u64| {
        heard.with(|all| {
            let this = all.iter().find(|heard| heard.player == player);
            this.map(|heard| heard.what.clone())
        })
    };
    view! {
        <For
            each=move || heard.get()
            key=|heard| heard.player
            children=move |Heard { player, .. }| {
                let songs = Memo::new(move |_| of(player).map(|what| what.songs));
                let volume = Memo::new(move |_| of(player).map_or(0.0, |what| what.volume));
                view! { <Songs songs=songs volume=volume /> }
            }
        />
    }
}

/// One list of songs, in a loop.
#[component]
fn Songs(songs: Memo<Option<Playlist>>, volume: Memo<f32>) -> impl IntoView {
    let player = Player {
        songs: RwSignal::new(Vec::new()),
        now: RwSignal::new(None),
        audio: NodeRef::new(),
        list: StoredValue::new(0),
    };
    Effect::new(move |_| {
        let list = player.list.try_update_value(|list| {
            *list += 1;
            *list
        });
        if let (Some(songs), Some(list)) = (songs.get(), list) {
            read_songs(player, songs, list);
        }
    });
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

/// Read the list, now and again as long as it is wanted.
fn read_songs(player: Player, songs: Playlist, list: u64) {
    leptos::task::spawn_local(async move {
        let read = songs.read().await;
        if !player.plays_list(list) {
            return;
        }
        let is_read = read.is_ok();
        match read {
            Ok(playlist) => take_songs(player, &songs, playlist.songs),
            Err(err) => leptos::logging::log!("stream music: the songs were not read: {err:?}"),
        }
        // Until then the list before it plays, also a song that was taken away.
        let none = player.songs.try_with_untracked(Vec::is_empty);
        let is_awaited = !is_read || none.unwrap_or(true);
        Timeout::new(refetch_delay_ms(is_awaited), move || {
            if player.plays_list(list) {
                read_songs(player, songs, list);
            }
        })
        .forget();
    });
}

/// The new list counts from the next song on; the first one starts the music.
fn take_songs(player: Player, wanted: &Playlist, songs: Vec<PlaybackSong>) {
    let is_away = |now: &Playing| match wanted {
        Playlist::Uploaded(ids) => !ids.contains(&now.song.file_id),
        Playlist::Folder { .. } => false,
    };
    let ends = |now: &Option<Playing>| now.as_ref().is_none_or(is_away);
    if player.songs.try_set(codecs::songs(songs)).is_some() {
        return; // nobody wants it any more
    }
    if player.now.try_with_untracked(ends) == Some(true) {
        player.advance();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::{
        ContentTransition, Frame, ImageFit, PlaybackFiles, PlaybackMusic, PlaybackSource,
        SceneKind, StreamElementDef,
    };

    fn song(id: &str) -> PlaybackSong {
        PlaybackSong {
            file_id: id.to_string(),
            name: format!("{id}.mp3"),
            url: format!("/{id}"),
            copy: Default::default(),
        }
    }

    #[test]
    fn the_songs_go_round_also_one_that_is_there_twice() {
        let list = ["a", "b", "a", "c"].map(song);
        let mut now = None;
        let mut heard = String::new();
        for turn in 0..6 {
            now = after(&list, now.as_ref());
            let playing = now.as_ref().expect("a song");
            assert_eq!(playing.turn, turn);
            heard += &playing.song.file_id;
        }
        assert_eq!(heard, "abacab");
        // It was taken away: what took its place is next.
        let left = ["a", "a", "c"].map(song);
        assert_eq!(after(&left, now.as_ref()).expect("a song").at, 1);
        assert_eq!(after(&[], now.as_ref()), None);
    }

    fn drive(link: &str) -> PlaybackFiles {
        PlaybackFiles {
            source_url: link.to_string(),
            ..PlaybackFiles::default()
        }
    }

    fn uploaded(ids: &str) -> PlaybackFiles {
        PlaybackFiles {
            source: PlaybackSource::Uploaded,
            uploaded: ids.chars().map(String::from).collect(),
            ..PlaybackFiles::default()
        }
    }

    /// Its elements are `id * 10` and the next ones.
    fn scene(id: i64, music: &[(PlaybackFiles, f32)]) -> StreamSceneDef {
        let element = |(nr, (files, volume)): (usize, &(PlaybackFiles, f32))| StreamElementDef {
            id: id * 10 + nr as i64,
            z_order: 0,
            props: StreamElementProps::Playback {
                files: PlaybackFiles::default(),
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
                    files: files.clone(),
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

    const A: &str = "https://drive.google.com/drive/folders/1AbCdEfGhIjKlMnOpQrStUvWxYz_-012";
    const B: &str = "https://drive.google.com/drive/folders/1BbCdEfGhIjKlMnOpQrStUvWxYz_-012";

    /// Two scenes with one folder, as during a change of the scene: one player.
    #[test]
    fn a_list_is_heard_once_and_a_link_that_is_no_folder_never() {
        let again = format!("{A}?usp=sharing");
        let no_folder = "https://example.com/x";
        let scenes = [
            scene(
                1,
                &[("", 0.5), (A, 0.2), (no_folder, 0.5)].map(|(l, v)| (drive(l), v)),
            ),
            scene(2, &[(drive(&again), 0.9), (drive(B), 0.3)]),
            scene(3, &[(uploaded("ab"), 0.4), (uploaded(""), 0.4)]),
            scene(4, &[(uploaded("ab"), 0.5), (uploaded("ba"), 0.6)]),
        ];
        let heard = |scenes: &[StreamSceneDef]| -> Vec<(i64, f32)> {
            let all = wanted(scenes.iter()).into_iter();
            all.map(|w| (w.element, w.volume)).collect()
        };
        assert_eq!(heard(&scenes), [(11, 0.2), (21, 0.3), (30, 0.4), (41, 0.6)]);
        assert!(heard(&scenes[..0]).is_empty());
    }

    #[test]
    fn a_player_goes_on_while_its_songs_or_its_element_stay() {
        let mut heard = Vec::new();
        let mut now = |scenes: &[StreamSceneDef]| -> Vec<u64> {
            heard = players(&heard, wanted(scenes.iter()));
            heard.iter().map(|heard| heard.player).collect()
        };
        let one = |id: i64, files: PlaybackFiles| scene(id, &[(files, 0.1)]);
        assert_eq!(now(&[one(1, uploaded("ab"))]), [0]);
        // A song more, another order, and all of them others.
        assert_eq!(now(&[one(1, uploaded("abc"))]), [0]);
        assert_eq!(now(&[one(1, uploaded("xy"))]), [0]);
        // Another scene, first over this one, with the same songs.
        assert_eq!(now(&[one(1, uploaded("xy")), one(2, uploaded("xy"))]), [0]);
        assert_eq!(now(&[one(2, uploaded("xy"))]), [0]);
        // Its element has other songs, and a scene that comes has these.
        let both = [one(2, uploaded("z")), one(3, uploaded("xy"))];
        assert_eq!(now(&both), [1, 0]);
        // Another folder, or a folder in the place of uploaded songs, begins.
        assert_eq!(now(&[one(3, drive(A))]), [2]);
        assert_eq!(now(&[one(3, drive(B))]), [3]);
        assert_eq!(now(&[]), [0; 0]);
        assert_eq!(now(&[one(3, drive(B))]), [0]);
    }
}
