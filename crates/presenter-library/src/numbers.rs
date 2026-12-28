//! The songs of a library by the number their names begin with: that is how
//! AbleSet names them.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use presenter_core::{extract_song_prefix, PresentationId, PresentationSummary};
use presenter_persistence::Repository;
use tokio::sync::Mutex;

use crate::changes::Changes;

/// The songs of a library that have a number.
#[derive(Debug, Clone, Default)]
pub struct Numbered {
    songs: HashMap<String, PresentationId>,
    /// Their whole names, by the number.
    pub names: HashMap<String, String>,
    pub read_at: DateTime<Utc>,
    /// Why songs will not be found: no such library, no numbers, or two songs
    /// with one number.
    pub problem: Option<String>,
}

impl Numbered {
    #[must_use]
    pub fn song(&self, number: &str) -> Option<PresentationId> {
        let number = number.trim().to_ascii_lowercase();
        self.songs.get(&number).copied()
    }

    /// How many there are.
    #[must_use]
    pub fn count(&self) -> usize {
        self.songs.len()
    }

    fn of(songs: Vec<PresentationSummary>, digits: u8) -> Self {
        let mut numbered = Self::default();
        let mut twice = Vec::new();
        for song in songs {
            let Some(number) = extract_song_prefix(&song.name, digits) else {
                continue;
            };
            let number = number.to_ascii_lowercase();
            numbered.names.insert(number.clone(), song.name);
            if numbered.songs.insert(number.clone(), song.id).is_some() {
                twice.push(number);
            }
        }
        twice.sort();
        twice.dedup();
        numbered.problem = if !twice.is_empty() {
            Some(format!("duplicate song number(s): {}", twice.join(", ")))
        } else if numbered.songs.is_empty() {
            Some("no presentations with valid prefix".to_string())
        } else {
            None
        };
        numbered
    }
}

/// The last reading, and what it was made for.
struct Reading {
    library: String,
    digits: u8,
    /// From before the songs were read: a change during the reading makes it an
    /// old one at once.
    names_version: u64,
    songs: Arc<Numbered>,
}

#[derive(Clone)]
pub struct Numbers {
    repository: Repository,
    changes: Changes,
    /// Held while the songs are read: two notes at the same time read them once.
    last: Arc<Mutex<Option<Reading>>>,
}

impl Numbers {
    pub(crate) fn new(repository: Repository, changes: Changes) -> Self {
        Self {
            repository,
            changes,
            last: Arc::default(),
        }
    }

    /// The songs of `library` as they are named now, by the number of so many
    /// `digits`. Reads them only when a name changed since the last time.
    ///
    /// # Errors
    /// The database.
    pub async fn of(&self, library: &str, digits: u8) -> anyhow::Result<Arc<Numbered>> {
        let mut last = self.last.lock().await;
        let names_version = self.changes.names_version();
        if let Some(reading) = last.as_ref() {
            let same = reading.library.eq_ignore_ascii_case(library) && reading.digits == digits;
            if same && reading.names_version == names_version {
                return Ok(Arc::clone(&reading.songs));
            }
        }
        let songs = Arc::new(self.read(library, digits).await?);
        *last = Some(Reading {
            library: library.to_string(),
            digits,
            names_version,
            songs: Arc::clone(&songs),
        });
        Ok(songs)
    }

    /// A library that is not there means that every note will miss, so it is
    /// said in the journal (#623).
    async fn read(&self, library: &str, digits: u8) -> anyhow::Result<Numbered> {
        let libraries = self.repository.list_library_summaries(None).await?;
        let found = libraries
            .into_iter()
            .find(|one| one.name.eq_ignore_ascii_case(library));
        let mut numbered = match found {
            Some(found) => Numbered::of(found.presentations, digits),
            None => Numbered {
                problem: Some("library not found".to_string()),
                ..Numbered::default()
            },
        };
        numbered.read_at = Utc::now();
        tracing::info!(
            library,
            digits,
            songs = numbered.count(),
            "the songs were read by their numbers"
        );
        if let Some(problem) = &numbered.problem {
            tracing::warn!(library, digits, problem, "AbleSet will not find every song");
        }
        Ok(numbered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{texts, Site};
    use crate::Edit;

    #[tokio::test]
    async fn a_song_is_found_by_its_number_as_it_is_named_now() {
        let site = Site::empty().await;
        let numbers = &site.songbook.numbers;
        let song = site.song("001 Amazing Grace", &["A"]).await.id;
        site.song("No number", &["A"]).await;
        let read = numbers.of("songs", 3).await.unwrap();
        assert_eq!((read.count(), read.problem.as_deref()), (1, None));
        assert_eq!(read.song(" 001 "), Some(song));
        assert_eq!(read.names["001"], "001 Amazing Grace");

        site.songbook.songs.rename(song, "002 Grace").await.unwrap();
        let read = numbers.of("Songs", 3).await.unwrap();
        assert_eq!((read.song("001"), read.song("002")), (None, Some(song)));
        site.songbook.songs.delete(song).await.unwrap();
        let read = numbers.of("Songs", 3).await.unwrap();
        assert_eq!(read.song("002"), None);
    }

    /// #1142: a word corrected during a service must not make the next note wait
    /// for all the libraries.
    #[tokio::test]
    async fn the_songs_are_read_again_only_for_a_new_name() {
        let site = Site::empty().await;
        let numbers = &site.songbook.numbers;
        let song = site.song("001 Amazing Grace", &["A"]).await.id;
        let first = numbers.of("Songs", 3).await.unwrap();
        let word = Edit::Add {
            at: None,
            texts: texts("B"),
        };
        site.edited(song, word).await.unwrap();
        let again = numbers.of("Songs", 3).await.unwrap();
        assert!(Arc::ptr_eq(&first, &again), "read again for one word");

        site.song("002 Another", &["A"]).await;
        let named = numbers.of("Songs", 3).await.unwrap();
        assert_eq!(named.count(), 2);
        let other = numbers.of("Songs", 2).await.unwrap();
        assert!(!Arc::ptr_eq(&named, &other), "another length of the number");
    }

    /// #655: many notes at once while the names change; what is known at the end
    /// is the last name.
    #[tokio::test]
    async fn readings_during_changes_end_with_the_last_name() {
        let site = Site::empty().await;
        let song = site.song("001 Amazing Grace", &["A"]).await.id;
        let mut running = tokio::task::JoinSet::new();
        for turn in 2..22 {
            let numbers = site.songbook.numbers.clone();
            running.spawn(async move { drop(numbers.of("Songs", 3).await.unwrap()) });
            let songs = site.songbook.songs.clone();
            running.spawn(async move {
                let name = format!("{turn:03} Amazing Grace");
                songs.rename(song, &name).await.unwrap();
            });
        }
        while let Some(done) = running.join_next().await {
            done.unwrap();
        }
        let name = site.songbook.songs.read(song).await.unwrap().unwrap();
        let name = name.presentation.name;
        let read = site.songbook.numbers.of("Songs", 3).await.unwrap();
        assert_eq!(read.song(&name[..3]), Some(song), "{name}");
        assert_eq!(read.count(), 1);
    }

    #[tokio::test]
    async fn what_is_wrong_with_the_numbers_is_said() {
        let site = Site::empty().await;
        let numbers = &site.songbook.numbers;
        let problem = async |library: &str| {
            let read = numbers.of(library, 3).await.unwrap();
            read.problem.clone().unwrap_or_default()
        };
        assert_eq!(problem("Songs").await, "library not found");
        site.song("No number", &["A"]).await;
        assert_eq!(problem("Songs").await, "no presentations with valid prefix");
        for name in ["017 First", "017 Second", "018 Third"] {
            site.song(name, &["A"]).await;
        }
        assert_eq!(problem("Songs").await, "duplicate song number(s): 017");
        let read = numbers.of("Songs", 3).await.unwrap();
        assert_eq!(read.count(), 2);
    }
}
