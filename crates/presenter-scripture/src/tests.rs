//! Which source is read (#826), how a person's names are understood (#850)
//! and the numbering kept against the KJV (#1052). The NLT is a mock API (an
//! external service, the one thing tests may mock).

use std::collections::BTreeSet;
use std::time::Duration;

use presenter_core::bible::{BibleIngestionBatch, BookScope, SearchOrder};
use presenter_core::{
    BiblePassage, BiblePreferences, BiblePreferencesDraft, BibleReference, BibleTranslation,
};
use presenter_kit::capture::{quoted, Capture, Captured};
use presenter_kit::Refusal;
use presenter_persistence::{Repository, RepositoryError, StoredSetting};
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::{NltConfig, RemoteBibleError, Scripture, KJV};
use presenter_core::bible::NLT;

const FIRST_JOHN: &str = include_str!("nlt/fixtures/nlt_1jn_1_1-3.html");
const THIRD_PSALM: &str = include_str!("nlt/fixtures/nlt_ps_3_1-3.html");
const SEB: &str = "slk-seb";

/// (name, code, number, verses per chapter).
type Book = (&'static str, &'static str, u16, &'static [u16]);

const SEB_BOOKS: [Book; 4] = [
    ("1 Ján", "1JN", 62, &[3]),
    ("Hebrejom", "HEB", 58, &[3, 3]),
    ("Joel", "JOL", 29, &[20, 27, 5, 21]),
    ("Žalmy", "PSA", 19, &[6, 12, 9]),
];
/// It calls the book "Psalms"; the canonical English name is "Psalm".
const KJV_BOOKS: [Book; 5] = [
    ("1 John", "1JN", 62, &[3]),
    ("3 John", "3JN", 64, &[14]),
    ("Hebrews", "HEB", 58, &[3, 3]),
    ("Joel", "JOL", 29, &[20, 32, 21]),
    ("Psalms", "PSA", 19, &[6, 12, 8]),
];

async fn seed(repository: &Repository, code: &str, books: &[Book]) {
    let translation = BibleTranslation::new(code, code, "xx");
    let mut passages = Vec::new();
    for (name, book, number, chapters) in books {
        for (chapter, count) in (1..).zip(*chapters) {
            for verse in 1..=*count {
                let at =
                    BibleReference::new_with_code(*name, *book, *number, chapter, verse, verse);
                let text = format!("beginning of {code} {book} {chapter}:{verse}");
                passages.push(BiblePassage::new(at.unwrap(), translation.clone(), text));
            }
        }
    }
    let batch = BibleIngestionBatch::new(translation, passages).unwrap();
    let stored = repository.replace_bible_translation_passages(&batch).await;
    stored.unwrap();
}

/// The SEB and the KJV, and the NLT at a mock that answers `reference` with
/// `page` and nothing else.
struct Church {
    scripture: Scripture,
    repository: Repository,
    nlt: MockServer,
}

impl Church {
    async fn with_nlt(reference: &str, page: ResponseTemplate) -> Self {
        let nlt = MockServer::start().await;
        Mock::given(path("/api/passages"))
            .and(query_param("ref", reference))
            .respond_with(page)
            .mount(&nlt)
            .await;
        let repository = Repository::connect_in_memory().await.unwrap();
        seed(&repository, SEB, &SEB_BOOKS).await;
        seed(&repository, KJV, &KJV_BOOKS).await;
        let config = NltConfig::for_test(&nlt.uri(), Duration::from_secs(5));
        Self {
            scripture: Scripture::new(repository.clone(), config),
            repository,
            nlt,
        }
    }

    async fn new() -> Self {
        Self::with_nlt("never", ResponseTemplate::new(500)).await
    }

    async fn asked_nlt(&self) -> usize {
        self.nlt.received_requests().await.unwrap().len()
    }

    async fn found(&self, translation: &str, at: &BibleReference) -> Vec<String> {
        let verses = self.scripture.verses(translation, at).await.unwrap();
        let of = |verse: BiblePassage| format!("{} {}", verse.reference.book, verse.text);
        verses.into_iter().map(of).collect()
    }
}

fn page(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_string(body)
}

fn verses(book: &str, chapter: u16, first: u16, last: u16) -> BibleReference {
    BibleReference::new(book, chapter, first, last).unwrap()
}

#[tokio::test]
async fn the_nlt_is_listed_last_and_only_with_the_kjv() {
    let church = Church::new().await;
    let codes = |listed: Vec<BibleTranslation>| -> Vec<String> {
        listed.into_iter().map(|one| one.code).collect()
    };
    let listed = codes(church.scripture.translations().await.unwrap());
    assert_eq!(listed, [KJV, SEB, NLT]);

    let alone = Repository::connect_in_memory().await.unwrap();
    seed(&alone, SEB, &SEB_BOOKS).await;
    let config = NltConfig::for_test("http://127.0.0.1:1", Duration::from_secs(1));
    let alone = Scripture::new(alone, config);
    assert_eq!(codes(alone.translations().await.unwrap()), [SEB]);
}

#[tokio::test]
async fn a_translation_is_found_by_its_code_or_its_short_one() {
    let church = Church::new().await;
    for (named, code) in [("KJV", KJV), (" seb ", SEB), ("SLK-SEB", SEB), ("nlt", NLT)] {
        let found = church.scripture.translation(named).await.unwrap();
        assert_eq!(found.code, code, "{named}");
    }
    let missing = church.scripture.translation("nope").await.unwrap_err();
    assert!(matches!(
        missing.downcast_ref(),
        Some(RepositoryError::NotFound(_))
    ));
    assert_eq!(church.scripture.find_translation("").await.unwrap(), None);
}

#[tokio::test]
async fn verses_come_by_the_code_the_own_name_or_a_persons_name() {
    let church = Church::new().await;
    let expected = [
        "Hebrejom beginning of slk-seb HEB 2:1",
        "Hebrejom beginning of slk-seb HEB 2:2",
    ];
    for name in ["Hebrejom", "Židom", "zid", "Hebr", "Hebrews", "HEB"] {
        assert_eq!(
            church.found(SEB, &verses(name, 2, 1, 2)).await,
            expected,
            "{name}"
        );
        let one = verses(name, 2, 1, 1);
        let one = church.scripture.passage(SEB, &one).await.unwrap().unwrap();
        assert_eq!(one.reference.book, "Hebrejom", "{name}");
    }
    let mut coded = verses("whatever", 2, 1, 2);
    coded.book_code = Some(" HEB ".to_string());
    assert_eq!(church.found(SEB, &coded).await, expected);
    coded.book_code = Some(" ".to_string());
    assert!(church.found(SEB, &coded).await.is_empty(), "no such name");
    assert_eq!(church.scripture.passage(SEB, &coded).await.unwrap(), None);
    // Past the end only what there is.
    assert_eq!(
        church.found(SEB, &verses("Hebrejom", 2, 3, 9)).await.len(),
        1
    );
    assert!(church
        .found("nope", &verses("Hebrejom", 2, 1, 1))
        .await
        .is_empty());
}

#[tokio::test]
async fn only_a_name_the_translation_does_not_use_is_logged() {
    let church = Church::new().await;
    let capture = Capture::install();
    church.found(SEB, &verses("Hebrejom", 1, 1, 1)).await;
    church.found(SEB, &verses("qqqqqqqq", 1, 1, 1)).await;
    assert!(capture.events("presenter::bible::name").is_empty());
    church.found(SEB, &verses("zid", 1, 1, 1)).await;
    let lines = capture.events("presenter::bible::name");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].level, tracing::Level::INFO);
    assert_eq!(lines[0].field("name"), Some(quoted("zid").as_str()));
    assert_eq!(lines[0].field("code"), Some(quoted("HEB").as_str()));
    assert!(lines[0].field("match").is_some());
}

#[tokio::test]
async fn the_nlt_is_read_over_the_internet_and_names_its_books_like_the_kjv() {
    let church = Church::with_nlt("Ps.3.1-50", page(THIRD_PSALM)).await;
    for _ in 0..2 {
        let found = church.scripture.verses(NLT, &verses("Žalm", 3, 1, 3)).await;
        let found = found.unwrap();
        assert_eq!(found.len(), 3);
        assert!(found.iter().all(|verse| verse.translation.code == NLT));
        assert!(found.iter().all(|verse| verse.reference.book == "Psalms"));
        assert_eq!(
            found[0].text,
            "O LORD, I have so many enemies; so many are against me."
        );
    }
    assert_eq!(church.asked_nlt().await, 1, "kept");
}

#[tokio::test]
async fn one_verse_of_the_nlt_is_a_passage_and_several_are_none() {
    let church = Church::with_nlt("1Jn.1.1-50", page(FIRST_JOHN)).await;
    let several = church
        .scripture
        .passage(NLT, &verses("1 John", 1, 1, 3))
        .await;
    assert_eq!(several.unwrap(), None);
    assert_eq!(church.asked_nlt().await, 0);
    let one = church
        .scripture
        .passage(NLT, &verses("1 John", 1, 2, 2))
        .await;
    let one = one.unwrap().unwrap();
    assert_eq!(one.reference.book, "1 John");
    assert_eq!(one.reference.book_code.as_deref(), Some("1JN"));
    assert_eq!(one.reference.verse_start, 2);
    assert!(one.text.starts_with("This one who is life itself"));
}

#[tokio::test]
async fn an_nlt_that_does_not_answer_is_said_as_such() {
    let log = Capture::install();
    let church = Church::with_nlt("1Jn.1.1-50", ResponseTemplate::new(500)).await;
    let err = church
        .scripture
        .verses(NLT, &verses("1 John", 1, 1, 3))
        .await;
    let err = err.unwrap_err();
    assert!(
        matches!(
            err.downcast_ref(),
            Some(RemoteBibleError::Status { status: 500, .. })
        ),
        "{err:#}"
    );
    let said = log.events("presenter::bible::nlt");
    let failed = |line: &Captured| line.field("message") == Some("NLT API request failed");
    assert!(said.iter().any(failed), "{said:?}");
}

#[tokio::test]
async fn chapters_names_and_words_of_the_nlt_cost_no_request() {
    let church = Church::new().await;
    let scripture = &church.scripture;
    let kjv = scripture.chapters(KJV).await.unwrap();
    let nlt = scripture.chapters(NLT).await.unwrap();
    assert_eq!((kjv.len(), nlt.len()), (10, 10));
    for (kjv, nlt) in kjv.iter().zip(&nlt) {
        let of = |code: &str| nlt.book_code.as_deref() == Some(code);
        let longer = u16::from(of("3JN"));
        let expected = (&kjv.book_code, kjv.chapter, kjv.verse_count + longer);
        assert_eq!((&nlt.book_code, nlt.chapter, nlt.verse_count), expected);
    }
    let joel = scripture.versification(NLT).await.unwrap();
    assert_eq!(joel.book("JOL").unwrap().verse_counts, [20, 32, 21]);
    let psalm = verses("Žalm", 3, 1, 3);
    for (translation, name) in [(NLT, Some("Psalms")), (SEB, Some("Žalmy")), ("nope", None)] {
        let found = scripture.book_name(translation, &psalm).await;
        assert_eq!(found.as_deref(), name, "{translation}");
    }
    let how = (BookScope::All, SearchOrder::Relevance);
    let cases: [(_, &[&str]); 3] = [(Some(NLT), &[]), (Some(SEB), &[SEB]), (None, &[KJV, SEB])];
    for (translation, expected) in cases {
        let found = scripture.search(translation, "beginning", how, 500).await;
        let found = found.unwrap().into_iter().map(|hit| hit.translation.code);
        let found: BTreeSet<String> = found.collect();
        assert!(found.iter().eq(expected), "{translation:?}: {found:?}");
    }
    assert_eq!(church.asked_nlt().await, 0);
}

#[tokio::test]
async fn a_numbering_maps_both_ways_and_is_kept_until_a_reimport() {
    let church = Church::new().await;
    let imported = |digest: &'static str| church.repository.set_bible_source_digest(SEB, digest);
    imported("one").await.unwrap();
    let seb = || async { church.scripture.numbering(SEB).await.unwrap().unwrap() };
    let numbering = seb().await;
    assert_eq!(numbering.kjv_place("JOL", (4, 8)), (3, 8));
    assert_eq!(numbering.kjv_place("JOL", (3, 1)), (2, 28));
    assert_eq!(
        numbering.kjv_place("PSA", (3, 9)),
        (3, 8),
        "a title counted"
    );
    assert_eq!(numbering.kjv_place("GEN", (1, 1)), (1, 1), "no such book");
    let exact = numbering.exact("JOL", (2, 28)).unwrap();
    assert_eq!((exact.chapter, exact.verse), (3, 1));

    seed(&church.repository, SEB, &KJV_BOOKS).await;
    assert_eq!(seb().await.kjv_place("JOL", (4, 8)), (3, 8), "kept");
    imported("two").await.unwrap();
    assert_eq!(
        seb().await.kjv_place("JOL", (2, 28)),
        (2, 28),
        "built again"
    );
    for none in [KJV, NLT, "", " "] {
        let found = church.scripture.numbering(none).await.unwrap();
        assert!(found.is_none(), "{none:?}");
    }
}

#[tokio::test]
async fn two_changes_of_the_preferences_at_once_are_both_kept() {
    let repository = Repository::connect_in_memory().await.unwrap();
    let scripture = Scripture::new(
        repository,
        NltConfig::for_test("http://127.0.0.1:9", Duration::from_secs(1)),
    );
    let main = BiblePreferencesDraft {
        main_translation: Some(SEB.to_string()),
        ..Default::default()
    };
    let limit = BiblePreferencesDraft {
        character_limit: Some(200),
        ..Default::default()
    };
    let (first, second) = tokio::join!(
        scripture.change_preferences(main),
        scripture.change_preferences(limit),
    );
    let (before, after) = second.unwrap();
    assert_eq!(first.unwrap().1, before);
    assert_eq!((before.character_limit, after.character_limit), (320, 200));
    assert_eq!(after.main_translation.as_deref(), Some(SEB));
    assert_eq!(scripture.preferences().await.unwrap(), after);
}

#[tokio::test]
async fn a_limit_no_slide_can_have_is_not_stored() {
    let repository = Repository::connect_in_memory().await.unwrap();
    let scripture = Scripture::new(
        repository,
        NltConfig::for_test("http://127.0.0.1:9", Duration::from_secs(1)),
    );
    for limit in [0, 4001] {
        let draft = BiblePreferencesDraft {
            main_translation: Some(SEB.to_string()),
            character_limit: Some(limit),
            ..Default::default()
        };
        let refused = scripture.change_preferences(draft).await.unwrap_err();
        let refused = refused.downcast::<Refusal>().unwrap();
        let words = "Slajd môže mať 1 až 4000 znakov";
        assert_eq!(refused, Refusal::unfit(words), "{limit}");
    }
    let kept = scripture.preferences().await.unwrap();
    assert_eq!(kept, BiblePreferences::default());
}

/// Stored by an older version, or by hand, before there were bounds.
#[tokio::test]
async fn a_stored_limit_no_slide_can_have_is_read_as_the_nearest_one() {
    const STORED: StoredSetting<BiblePreferences> = StoredSetting::json("bible-preferences");
    let repository = Repository::connect_in_memory().await.unwrap();
    let nlt = NltConfig::for_test("http://127.0.0.1:9", Duration::from_secs(1));
    let scripture = Scripture::new(repository.clone(), nlt);
    for (stored, read) in [(0, 1), (320, 320), (90_000, 4000)] {
        let preferences = BiblePreferences {
            character_limit: stored,
            ..Default::default()
        };
        repository
            .store_setting(&STORED, &preferences)
            .await
            .unwrap();
        let limit = scripture.preferences().await.unwrap().character_limit;
        assert_eq!(limit, read, "{stored}");
    }
}
