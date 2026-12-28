//! A site with songs in a database in memory.

use std::sync::{Arc, Mutex};

use presenter_api::library::slides::SlideTexts;
use presenter_core::{
    LiveEvent, Presentation, PresentationId, Slide, SlideContent, SlideGroup, SlideId, SlideText,
};
use presenter_kit::Refusal;
use presenter_persistence::Repository;

use crate::{Edit, Edited, Songbook};

pub(crate) struct Site {
    pub(crate) repository: Repository,
    pub(crate) songbook: Songbook,
    told: Arc<Mutex<Vec<LiveEvent>>>,
}

impl Site {
    pub(crate) async fn empty() -> Self {
        let repository = Repository::connect_in_memory().await.expect("database");
        let told = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&told);
        let tell = Arc::new(move |event| heard.lock().expect("told").push(event));
        Self {
            songbook: Songbook::new(repository.clone(), tell),
            repository,
            told,
        }
    }

    /// The songs the open pages were told to read again, since the last time.
    pub(crate) fn told(&self) -> Vec<String> {
        let told = std::mem::take(&mut *self.told.lock().expect("told"));
        let songs = told.into_iter().map(|event| match event {
            LiveEvent::BibleSlidesChanged { presentation_id } => presentation_id,
            other => panic!("not about songs: {other:?}"),
        });
        songs.collect()
    }

    /// `name` in the library "Songs", one slide for each of `words`.
    pub(crate) async fn song(&self, name: &str, words: &[&str]) -> Presentation {
        let libraries = self.songbook.libraries.list(None).await.expect("libraries");
        let library = match libraries.first() {
            Some(library) => library.id,
            None => {
                let library = self.songbook.libraries.add("Songs").await;
                library.expect("a library").id
            }
        };
        let slides = (0..).zip(words).map(|(order, words)| slide(order, words));
        let added = self
            .songbook
            .songs
            .add(library, name, Some(slides.collect()))
            .await;
        added.expect("a song").presentation
    }

    /// The slides as the database has them.
    pub(crate) async fn stored(&self, song: PresentationId) -> Vec<Slide> {
        let song = self.songbook.songs.read(song).await.expect("a read");
        song.expect("the song").presentation.slides
    }

    /// The song after the edit, shown at once.
    pub(crate) async fn edited(
        &self,
        song: PresentationId,
        edit: Edit,
    ) -> Result<Vec<Slide>, Refusal> {
        let edited = self.songbook.slides.edit(song, edit).await;
        let edited = edited.map(Edited::shown);
        edited.map_err(|err| err.downcast().expect("a refusal"))
    }
}

/// `words` = the main text, the translation, the text for the stage and the
/// group with `/` between them; only the first is needed.
pub(crate) fn slide(order: u32, words: &str) -> Slide {
    let mut parts = words.split('/');
    let mut text = || SlideText::new(parts.next().unwrap_or_default()).expect("a text");
    let (main, translation, stage) = (text(), text(), text());
    let group = parts.next().map(SlideGroup::new);
    Slide::new(order, SlideContent::new(main, translation, stage, group))
}

pub(crate) fn ids(slides: &[Slide]) -> Vec<SlideId> {
    slides.iter().map(|slide| slide.id).collect()
}

/// The main texts.
pub(crate) fn words(slides: &[Slide]) -> Vec<&str> {
    let main = slides.iter().map(|slide| slide.content.main.value());
    main.collect()
}

pub(crate) fn texts(main: &str) -> SlideTexts {
    SlideTexts {
        main: main.to_string(),
        ..SlideTexts::default()
    }
}
