//! What the server has of the uploaded files that an element names (#1202). What
//! an id stands for never changes, so each is asked for once; again while its copy
//! is being made, and when it was lost and is sent anew.

use std::collections::{BTreeSet, HashMap};

use gloo_timers::callback::Timeout;
use leptos::prelude::*;
use presenter_api::stream::files::{ReadUploaded, Uploaded};
use presenter_core::words::counted;
use presenter_core::{PlainCopy, PlaybackItemKind, PlaybackPart, PlaybackPlaylist};

use super::playback_status::{poll_delay_ms, songs_text, with_copies, StatusLine};
use crate::api::call::call;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub name: String,
    /// Where its small picture is.
    pub small: Option<String>,
    pub is_film: bool,
    /// Without its copy no browser shows it.
    needs_copy: bool,
    copy: PlainCopy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Known {
    /// Asked for.
    Reading,
    Here(Stored),
    /// The server has no such file.
    Gone,
}

fn by_id(playlist: PlaybackPlaylist) -> HashMap<String, Stored> {
    let seen = playlist.items.into_iter().map(|item| {
        let stored = Stored {
            name: item.name,
            small: item.small,
            is_film: item.kind == PlaybackItemKind::Video,
            needs_copy: item.url.is_empty(),
            copy: item.copy,
        };
        (item.file_id, stored)
    });
    let heard = playlist.songs.into_iter().map(|song| {
        let stored = Stored {
            name: song.name,
            small: None,
            is_film: false,
            needs_copy: song.url.is_empty(),
            copy: song.copy,
        };
        (song.file_id, stored)
    });
    seen.chain(heard).collect()
}

#[derive(Clone, Copy)]
pub struct Library {
    known: RwSignal<HashMap<String, Known>>,
}

impl Library {
    /// Reads whatever `ids` come to name.
    pub fn of(ids: Memo<Vec<String>>) -> Self {
        let library = Self {
            known: RwSignal::new(HashMap::new()),
        };
        Effect::new(move |_| {
            let new: BTreeSet<String> = ids.with(|ids| {
                library.known.with_untracked(|known| {
                    let new = ids.iter().filter(|id| !known.contains_key(*id));
                    new.cloned().collect()
                })
            });
            if !new.is_empty() {
                library.read(new.into_iter().collect(), 0);
            }
        });
        library
    }

    /// Ask for these once more: one of them was just sent, or the server says that
    /// it does not have them.
    pub fn read_again(self, ids: &[String]) {
        let ids: BTreeSet<String> = ids.iter().cloned().collect();
        if !ids.is_empty() {
            self.read(ids.into_iter().collect(), 0);
        }
    }

    /// Tracked.
    pub fn get(self, id: &str) -> Known {
        let known = self.known.with(|known| known.get(id).cloned());
        known.unwrap_or(Known::Reading)
    }

    /// As it is called, or what stands for a name.
    pub fn name(self, id: &str) -> String {
        match self.get(id) {
            Known::Here(stored) => stored.name,
            Known::Reading => "…".to_string(),
            Known::Gone => "Súbor už na serveri nie je".to_string(),
        }
    }

    pub fn line(self, part: PlaybackPart, list: &[String]) -> StatusLine {
        self.known.with(|known| line_of(part, list, known))
    }

    fn read(self, ids: Vec<String>, polls: u32) {
        self.known.update(|known| {
            for id in &ids {
                known.entry(id.clone()).or_insert(Known::Reading);
            }
        });
        leptos::task::spawn_local(async move {
            let again = match call(ReadUploaded, (), Uploaded::of(&ids)).await {
                Ok(playlist) => {
                    let mut here = by_id(playlist);
                    let is_made = |id: &String| {
                        let copy = here.get(id).map(|stored| &stored.copy);
                        copy == Some(&PlainCopy::Making)
                    };
                    let again = ids.iter().filter(|id| is_made(id)).cloned().collect();
                    let _ = self.known.try_update(|known| {
                        for id in ids {
                            let one = here.remove(&id).map_or(Known::Gone, Known::Here);
                            known.insert(id, one);
                        }
                    });
                    again
                }
                Err(err) => {
                    leptos::logging::log!("playback: the uploaded files were not read: {err:?}");
                    ids
                }
            };
            if again.is_empty() {
                return;
            }
            Timeout::new(poll_delay_ms(polls), move || {
                if self.known.try_with_untracked(|_| ()).is_some() {
                    self.read(again, polls.saturating_add(1));
                }
            })
            .forget();
        });
    }
}

/// `19 fotiek a 2 videá`; what there is none of is not said.
fn counts(part: PlaybackPart, here: &[&Stored]) -> String {
    if part == PlaybackPart::Songs {
        return songs_text(here.len());
    }
    let films = here.iter().filter(|stored| stored.is_film).count();
    let photos = here.len() - films;
    let photos_text = counted(photos, "fotka", "fotky", "fotiek");
    let films_text = counted(films, "video", "videá", "videí");
    match (photos, films) {
        (_, 0) => photos_text,
        (0, _) => films_text,
        _ => format!("{photos_text} a {films_text}"),
    }
}

/// How many there are, and what is wrong with them: one thing, the worst.
fn line_of(part: PlaybackPart, list: &[String], known: &HashMap<String, Known>) -> StatusLine {
    let all = || list.iter().map(|id| known.get(id));
    if all().any(|one| matches!(one, None | Some(Known::Reading))) {
        return StatusLine {
            state: "loading",
            text: "Načítavam súbory…".to_string(),
        };
    }
    let here = all().filter_map(|one| match one {
        Some(Known::Here(stored)) => Some(stored),
        _ => None,
    });
    let here: Vec<&Stored> = here.collect();
    let counts = counts(part, &here);

    let gone = list.len() - here.len();
    if gone > 0 {
        let gone = counted(
            gone,
            "súbor už na serveri nie je",
            "súbory už na serveri nie sú",
            "súborov už na serveri nie je",
        );
        return StatusLine {
            state: "gone",
            text: format!("{counts}. {gone}: odober zo zoznamu a nahraj znova."),
        };
    }
    let only_copy = || here.iter().filter(|stored| stored.needs_copy);
    let failed = only_copy().find_map(|stored| match &stored.copy {
        PlainCopy::Failed { reason } => Some((&stored.name, reason)),
        _ => None,
    });
    if let Some((name, reason)) = failed {
        return StatusLine {
            state: "copy-failed",
            text: format!("{counts}. {name} sa nedá prehrať: {reason}."),
        };
    }
    let is_made = |stored: &&&Stored| stored.copy == PlainCopy::Making;
    let made = only_copy().filter(is_made).count();
    if made > 0 {
        let films = counted(
            made,
            "video sa ešte pripravuje",
            "videá sa ešte pripravujú",
            "videí sa ešte pripravuje",
        );
        return StatusLine {
            state: "copying",
            text: format!("{counts}. {films}, hrať začne až potom."),
        };
    }
    let copies = here.iter().map(|one| (one.name.as_str(), &one.copy));
    with_copies(counts, &copies.collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(name: &str, is_film: bool, copy: PlainCopy) -> Known {
        Known::Here(Stored {
            name: name.to_string(),
            small: None,
            is_film,
            needs_copy: false,
            copy,
        })
    }

    fn line(part: PlaybackPart, list: &str, known: &[(&str, Known)]) -> (&'static str, String) {
        let list: Vec<String> = list.chars().map(String::from).collect();
        let known = known.iter().cloned();
        let known = known.map(|(id, one)| (id.to_string(), one)).collect();
        let line = line_of(part, &list, &known);
        (line.state, line.text)
    }

    #[test]
    fn the_line_counts_the_list_and_says_the_worst() {
        use PlaybackPart::{Pictures, Songs};
        let failed = || PlainCopy::Failed {
            reason: "je poškodené".to_string(),
        };
        let only_copy = |name: &str, copy| match stored(name, true, copy) {
            Known::Here(stored) => Known::Here(Stored {
                needs_copy: true,
                ..stored
            }),
            other => other,
        };
        let mut known = vec![
            ("a", stored("a.jpg", false, PlainCopy::NotNeeded)),
            ("f", stored("f.mp4", true, PlainCopy::Making)),
            ("m", only_copy("m.mov", PlainCopy::Making)),
            ("x", only_copy("x.mov", failed())),
            ("g", Known::Gone),
        ];
        let said = |list, known: &[(&str, Known)]| line(Pictures, list, known);
        assert_eq!(said("a", &known), ("synced", "1 fotka".to_string()));
        assert_eq!(said("aaaaa", &known).1, "5 fotiek");
        let (state, text) = said("aff", &known);
        assert_eq!(state, "copying");
        assert!(text.starts_with("1 fotka a 2 videá. 2 súbory sa ešte pripravujú pre iné"));
        let (state, text) = said("amf", &known);
        assert_eq!(state, "copying");
        assert!(text.contains("1 video sa ešte pripravuje, hrať začne až potom"));
        let (state, text) = said("mx", &known);
        assert_eq!(state, "copy-failed");
        assert_eq!(text, "2 videá. x.mov sa nedá prehrať: je poškodené.");
        assert_eq!(said("axg", &known).0, "gone");
        assert_eq!(said("an", &known).0, "loading");
        known.push(("s", stored("s.mp3", false, PlainCopy::NotNeeded)));
        assert_eq!(line(Songs, "ss", &known).1, "2 skladby");
    }
}
