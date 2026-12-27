//! What is prepared at a site with a database in memory.

use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use chrono::NaiveDate;
use presenter_api::bible::console::BibleSlide;
use presenter_api::bible::sermons::{NewSermon, Sermon, SermonText};
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{
    BiblePassage, BiblePreferencesDraft, BiblePresentationId, BibleReference, BibleTranslation,
    LiveEvent,
};
use presenter_kit::{local_today, Env, Refusal};
use presenter_persistence::Repository;
use presenter_scripture::{NltConfig, Scripture};
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::{Preparation, Writer};

/// SEB Heb 11:1 (the mockup's verse) and two made-up verses after it.
pub(crate) const SEB: [&str; 3] = [
    "Viera je zárukou toho, v čo dúfame, a zdôvodnením toho, čo nevidíme,",
    "Pre ňu dostali starší dobré svedectvo.",
    "Vierou poznávame, že svety vznikli Božím slovom.",
];
/// KJV Heb 11:1-3 (public domain), shortened at the end of verse 3.
pub(crate) const KJV: [&str; 3] = [
    "Now faith is the substance of things hoped for, the evidence of things not seen.",
    "For by it the elders obtained a good report.",
    "Through faith we understand that the worlds were framed by the word of God.",
];

/// Hebrews 11:1 as the preacher cut it to `1a`.
pub(crate) const CUT: &str = "#Viera# je zárukou toho, v čo dúfame";

pub(crate) struct Site {
    pub(crate) repository: Repository,
    pub(crate) preparation: Preparation,
    told: Arc<Mutex<Vec<LiveEvent>>>,
}

impl Site {
    /// Nothing is installed and the NLT is off.
    pub(crate) async fn empty() -> Self {
        let repository = Repository::connect_in_memory().await.expect("database");
        Self::over(repository, NltConfig::read(&Env::of(&[])))
    }

    fn over(repository: Repository, nlt: NltConfig) -> Self {
        let scripture = Scripture::new(repository.clone(), nlt);
        let told = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&told);
        let tell = Arc::new(move |event| heard.lock().expect("told").push(event));
        Self {
            preparation: Preparation::new(repository.clone(), scripture, tell),
            repository,
            told,
        }
    }

    /// Hebrews 11:1-3 in SEB and KJV.
    pub(crate) async fn hebrews() -> Self {
        let site = Self::empty().await;
        site.install("slk-seb", "sk", "Hebrejom", &SEB).await;
        site.install("eng-kjv", "en", "Hebrews", &KJV).await;
        site
    }

    /// The same data, the NLT asked at `address`.
    pub(crate) fn with_nlt(self, address: &str) -> Self {
        let nlt = NltConfig::for_test(address, Duration::from_secs(5));
        Self::over(self.repository, nlt)
    }

    /// The same data; the NLT answers nothing usable.
    pub(crate) async fn with_nlt_down(self) -> (Self, MockServer) {
        let server = MockServer::start().await;
        Mock::given(path("/api/passages"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        (self.with_nlt(&server.uri()), server)
    }

    /// Hebrews 11 from its first verse on.
    pub(crate) async fn install(&self, code: &str, language: &str, book: &str, texts: &[&str]) {
        let numbered = texts.iter().zip(1..).map(|(text, verse)| (verse, *text));
        self.install_verses(BibleTranslation::new(code, code, language), book, numbered)
            .await;
    }

    pub(crate) async fn install_verses(
        &self,
        translation: BibleTranslation,
        book: &str,
        numbered: impl Iterator<Item = (u16, &str)>,
    ) {
        let verses = numbered.map(|(verse, text)| {
            let at = BibleReference::new_with_code(book, "HEB", 58, 11, verse, verse);
            BiblePassage::new(
                at.expect("reference"),
                translation.clone(),
                text.to_string(),
            )
        });
        let verses = verses.collect();
        let batch = BibleIngestionBatch::new(translation, verses).expect("batch");
        let stored = self.repository.replace_bible_translation_passages(&batch);
        stored.await.expect("seed");
    }

    pub(crate) async fn prefer(&self, draft: BiblePreferencesDraft) {
        let changed = self.preparation.change_preferences(draft);
        changed.await.expect("preferences");
    }

    pub(crate) async fn set_limit(&self, limit: u32) {
        self.prefer(BiblePreferencesDraft {
            character_limit: Some(limit),
            ..Default::default()
        })
        .await;
    }

    /// The presentations the pages were told to read again since the last ask.
    pub(crate) fn told(&self) -> Vec<String> {
        let told = std::mem::take(&mut *self.told.lock().expect("told"));
        let of_slides = told.into_iter().filter_map(|event| match event {
            LiveEvent::BibleSlidesChanged { presentation_id } => Some(presentation_id),
            _ => None,
        });
        of_slides.collect()
    }

    /// A new SEB sermon for `date` with no second language.
    pub(crate) async fn sermon_dated(&self, date: NaiveDate) -> Sermon {
        let new = NewSermon {
            service_date: Some(date),
            default_translation: Some("slk-seb".to_string()),
            ..NewSermon::default()
        };
        let made = self.preparation.sermons.add(new, date, preacher());
        made.await.expect("create")
    }

    pub(crate) async fn new_sermon(&self) -> Sermon {
        self.sermon_dated(local_today()).await
    }

    pub(crate) async fn write(
        &self,
        id: BiblePresentationId,
        expected_revision: i64,
        text: &str,
    ) -> anyhow::Result<Sermon> {
        let new = SermonText {
            expected_revision,
            text: text.to_string(),
        };
        let written = self.preparation.sermons.write(id, new, preacher());
        written.await
    }

    /// A new sermon with `text` (revision 1).
    pub(crate) async fn written(&self, text: &str) -> Sermon {
        let id = self.new_sermon().await.id;
        self.write(id, 0, text).await.expect("write")
    }

    pub(crate) async fn sermon(&self, id: BiblePresentationId) -> Sermon {
        let found = self.preparation.sermons.find(id).await;
        found.expect("sermon").expect("a sermon")
    }

    /// What the console has of a presentation.
    pub(crate) async fn slides(&self, id: BiblePresentationId) -> Vec<BibleSlide> {
        let found = self.preparation.presentations.find(id).await;
        found.expect("presentation").expect("a presentation").slides
    }
}

/// Hebrews 11 from `first` to `last` as the preacher's page has it.
pub(crate) fn passage(first: u16, last: u16) -> String {
    let words = |verse: u16| SEB[usize::from(verse) - 1];
    if first == last {
        return format!("Hebrejom 11:{first} (SEB)\n{}", words(first));
    }
    let lines: Vec<String> = (first..=last)
        .map(|verse| format!("{verse} {}", words(verse)))
        .collect();
    format!("Hebrejom 11:{first}-{last} (SEB)\n{}", lines.join("\n"))
}

pub(crate) fn preacher() -> &'static Writer {
    static PREACHER: LazyLock<Writer> = LazyLock::new(|| Writer {
        author: Some("preacher@example.org".to_string()),
        client_ip: "203.0.113.9".to_string(),
    });
    &PREACHER
}

pub(crate) fn refusal(err: &anyhow::Error) -> &Refusal {
    err.downcast_ref()
        .unwrap_or_else(|| panic!("not a refusal: {err:#}"))
}
