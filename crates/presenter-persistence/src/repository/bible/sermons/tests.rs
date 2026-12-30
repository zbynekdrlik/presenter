//! #851 P2a/P2b: sermon persistence (spec §7.1, §7.5, §5.7 / T6).

use super::*;
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::missing;
use presenter_core::{BiblePassage, BibleReference, BibleSlideId, BibleTranslation, SlideText};

async fn repo() -> Repository {
    Repository::connect_in_memory()
        .await
        .expect("in-memory repo")
}

fn date(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("date")
}

fn new_sermon(title: &str, service_date: &str) -> NewSermon {
    NewSermon {
        title: title.to_string(),
        service_date: date(service_date),
        default_translation_code: "slk-seb".to_string(),
        secondary_translation_code: Some("eng-kjv".to_string()),
        author_email: Some("preacher@example.org".to_string()),
    }
}

#[tokio::test]
async fn a_new_sermon_is_a_presentation_with_a_date() {
    let repo = repo().await;
    let created = repo
        .create_sermon(&new_sermon("Kázeň 18. 10. 2026", "2026-10-18"))
        .await
        .expect("create");

    let stored = repo
        .fetch_sermon(created.id)
        .await
        .expect("fetch")
        .expect("sermon exists");
    assert_eq!(stored.title, "Kázeň 18. 10. 2026");
    assert_eq!(stored.service_date, date("2026-10-18"));
    assert_eq!(stored.revision, 0);
    assert_eq!(stored.author_email.as_deref(), Some("preacher@example.org"));
    assert_eq!(stored.text, "");
    assert!(repo.is_sermon(created.id).await.expect("is_sermon"));

    let plain = repo
        .create_bible_presentation("Ad hoc")
        .await
        .expect("plain");
    assert!(!repo.is_sermon(plain.id).await.expect("is_sermon"));
    let summaries = repo
        .list_bible_presentation_summaries()
        .await
        .expect("list");
    let dates: Vec<(String, Option<NaiveDate>)> = summaries
        .into_iter()
        .map(|summary| (summary.name, summary.sermon_date))
        .collect();
    assert_eq!(
        dates,
        [
            ("Ad hoc".to_string(), None),
            ("Kázeň 18. 10. 2026".to_string(), Some(date("2026-10-18"))),
        ]
    );
    let detail = repo
        .fetch_bible_presentation(created.id)
        .await
        .expect("fetch presentation")
        .expect("presentation exists");
    assert_eq!(detail.sermon_date, Some(date("2026-10-18")));
}

#[tokio::test]
async fn deleting_the_presentation_deletes_its_sermon() {
    let repo = repo().await;
    let sermon = repo
        .create_sermon(&new_sermon("Kázeň", "2026-10-18"))
        .await
        .expect("create");

    repo.delete_bible_presentation(sermon.id)
        .await
        .expect("delete");

    assert!(repo.fetch_sermon(sermon.id).await.expect("fetch").is_none());
    assert!(!repo.is_sermon(sermon.id).await.expect("is_sermon"));
}

// ---- #851 P2b: sermon writes ------------------------------------------------

fn slide(text: &str) -> BiblePresentationSlide {
    BiblePresentationSlide {
        id: BibleSlideId::new(),
        order: 0,
        main: SlideText::new(text).expect("slide text"),
        main_reference: "Hebrejom 11:1a (SEB)".to_string(),
        secondary: SlideText::new("").expect("slide text"),
        secondary_reference: String::new(),
        metadata: None,
    }
}

fn write(
    expected_revision: i64,
    title: &str,
    text: &str,
    slides: Vec<BiblePresentationSlide>,
) -> SermonWrite {
    SermonWrite {
        expected_revision,
        title: title.to_string(),
        service_date: date("2026-10-18"),
        secondary_translation_code: None,
        text: text.to_string(),
        slides,
    }
}

fn refusal(err: &anyhow::Error) -> Option<&RepositoryError> {
    err.downcast_ref::<RepositoryError>()
}

#[tokio::test]
async fn a_write_replaces_text_and_slides_and_bumps_the_revision() {
    let repo = repo().await;
    let sermon = repo
        .create_sermon(&new_sermon("Kázeň", "2026-10-18"))
        .await
        .expect("create");
    let text = "Hebrejom 11:1 (SEB)\n#Viera# zárukou\n\n\nTri veci";
    let slides = vec![
        slide("1. VIERA zárukou"),
        slide("1. pokračovanie"),
        slide("3. Vierou"),
    ];

    let revision = repo
        .save_sermon_change(sermon.id, &write(0, "Viera", text, slides.clone()))
        .await
        .expect("save");

    assert_eq!(revision, 1);
    let stored = repo
        .fetch_sermon(sermon.id)
        .await
        .expect("fetch")
        .expect("exists");
    assert_eq!(stored.revision, 1);
    assert_eq!(stored.title, "Viera");
    assert_eq!(stored.secondary_translation_code, None);
    assert_eq!(stored.text, text);
    let presentation = repo
        .fetch_bible_presentation(sermon.id)
        .await
        .expect("fetch presentation")
        .expect("exists");
    let stored_slides: Vec<(BibleSlideId, u32)> = presentation
        .slides
        .iter()
        .map(|slide| (slide.id, slide.order))
        .collect();
    let expected_slides: Vec<(BibleSlideId, u32)> = slides
        .iter()
        .zip(0..)
        .map(|(slide, order)| (slide.id, order))
        .collect();
    assert_eq!(stored_slides, expected_slides);
    assert_eq!(presentation.name, "Viera");
}

#[tokio::test]
async fn a_stale_revision_is_a_conflict_and_changes_nothing() {
    let repo = repo().await;
    let sermon = repo
        .create_sermon(&new_sermon("Kázeň", "2026-10-18"))
        .await
        .expect("create");
    repo.save_sermon_change(
        sermon.id,
        &write(0, "Kázeň", "Prvý zápis", vec![slide("1. Prvý")]),
    )
    .await
    .expect("first write");

    let err = repo
        .save_sermon_change(sermon.id, &write(0, "Iný", "Druhý", Vec::new()))
        .await
        .expect_err("stale revision");

    assert!(matches!(
        refusal(&err),
        Some(RepositoryError::Conflict(SERMON_CONFLICT))
    ));
    let stored = repo
        .fetch_sermon(sermon.id)
        .await
        .expect("fetch")
        .expect("exists");
    assert_eq!(stored.revision, 1);
    assert_eq!(stored.title, "Kázeň");
    assert_eq!(stored.text, "Prvý zápis");
    let presentation = repo
        .fetch_bible_presentation(sermon.id)
        .await
        .expect("fetch presentation")
        .expect("exists");
    assert_eq!(presentation.slides.len(), 1);
}

#[tokio::test]
async fn writing_a_missing_sermon_is_not_found() {
    let repo = repo().await;
    let err = repo
        .save_sermon_change(BiblePresentationId::new(), &write(0, "Nič", "", Vec::new()))
        .await
        .expect_err("missing sermon");
    assert!(matches!(
        refusal(&err),
        Some(RepositoryError::NotFound(missing::SERMON))
    ));
}

#[tokio::test]
async fn summaries_and_date_lookups() {
    let repo = repo().await;
    let later = repo
        .create_sermon(&new_sermon("Neskôr", "2026-10-25"))
        .await
        .expect("create");
    let today = repo
        .create_sermon(&new_sermon("Dnes", "2026-10-18"))
        .await
        .expect("create");
    let past = repo
        .create_sermon(&new_sermon("Minule", "2026-10-11"))
        .await
        .expect("create");
    let text = "Ján 3:16\na\n\nJán 3:17\nb";
    let slides = vec![slide("16. a"), slide("17. b"), slide("")];
    repo.save_sermon_change(today.id, &write(0, "Dnes", text, slides))
        .await
        .expect("write");

    let summaries = repo.list_sermon_summaries().await.expect("summaries");
    let rows: Vec<(&str, usize, usize, i64)> = summaries
        .iter()
        .map(|s| (s.title.as_str(), s.place_count, s.slide_count, s.revision))
        .collect();
    assert_eq!(
        rows,
        [("Minule", 0, 0, 0), ("Dnes", 2, 3, 1), ("Neskôr", 0, 0, 0)]
    );
    assert_eq!(
        repo.sermon_ids_on(date("2026-10-18")).await.expect("on"),
        [today.id]
    );
    assert_eq!(
        repo.sermon_ids_from(date("2026-10-18"))
            .await
            .expect("from"),
        [today.id, later.id]
    );
    assert!(!repo
        .sermon_ids_from(date("2026-10-18"))
        .await
        .expect("from")
        .contains(&past.id));
}

/// T6 / spec §5.7: a re-import (PARSER_VERSION bump) deletes and re-inserts
/// the translation; saved presentations and sermons must come out identical.
#[tokio::test]
async fn a_reimport_leaves_slides_and_sermons_byte_identical() {
    let repo = repo().await;
    let seb = BibleTranslation::new("slk-seb", "Slovenský ekumenický preklad", "sk");
    let passage = |text: &str| {
        let reference =
            BibleReference::new_with_code("Hebrejom", "HEB", 58, 11, 1, 1).expect("reference");
        BiblePassage::new(reference, seb.clone(), text.to_string())
    };
    let first =
        BibleIngestionBatch::new(seb.clone(), vec![passage("Viera je zárukou")]).expect("batch");
    repo.replace_bible_translation_passages(&first)
        .await
        .expect("first import");
    let plain = repo
        .create_bible_presentation("Ad hoc")
        .await
        .expect("plain");
    repo.replace_bible_presentation_slides(plain.id, &[slide("1. Viera")])
        .await
        .expect("plain slides");
    let sermon = repo
        .create_sermon(&new_sermon("Kázeň", "2026-10-18"))
        .await
        .expect("create");
    repo.save_sermon_change(
        sermon.id,
        &write(
            0,
            "Kázeň",
            "Hebrejom 11:1\n#Viera#",
            vec![slide("1. VIERA")],
        ),
    )
    .await
    .expect("sermon write");
    let db = repo.connection();
    let slides_before = bible_slide::Entity::find().all(db).await.expect("slides");
    let sermons_before = bible_sermon::Entity::find().all(db).await.expect("sermons");

    let second =
        BibleIngestionBatch::new(seb.clone(), vec![passage("Viera je istota")]).expect("batch");
    repo.replace_bible_translation_passages(&second)
        .await
        .expect("re-import");

    assert_eq!(
        bible_slide::Entity::find().all(db).await.expect("slides"),
        slides_before
    );
    assert_eq!(
        bible_sermon::Entity::find().all(db).await.expect("sermons"),
        sermons_before
    );
    assert_eq!(slides_before.len(), 2);
}

#[tokio::test]
async fn a_rename_makes_a_write_loaded_before_it_stale() {
    let repo = repo().await;
    let sermon = repo
        .create_sermon(&new_sermon("Kázeň", "2026-10-18"))
        .await
        .expect("create");

    repo.rename_bible_presentation(sermon.id, "Viera")
        .await
        .expect("rename");

    let err = repo
        .save_sermon_change(sermon.id, &write(0, "Kázeň", "", Vec::new()))
        .await
        .expect_err("loaded before the rename");
    assert!(matches!(
        refusal(&err),
        Some(RepositoryError::Conflict(SERMON_CONFLICT))
    ));
    let stored = repo
        .fetch_sermon(sermon.id)
        .await
        .expect("fetch")
        .expect("exists");
    assert_eq!(stored.title, "Viera");
    assert_eq!(stored.revision, 1);
}

#[tokio::test]
async fn an_archived_sermon_is_not_handed_off_for_its_day() {
    // #874: the verse console and the tablet must not offer an archived sermon.
    let repo = repo().await;
    let kept = repo
        .create_sermon(&new_sermon("Ostáva", "2026-11-08"))
        .await
        .expect("create");
    let archived = repo
        .create_sermon(&new_sermon("Archivovaná", "2026-11-08"))
        .await
        .expect("create");
    repo.archive_bible_presentation(archived.id)
        .await
        .expect("archive");
    assert_eq!(
        repo.sermon_ids_on(date("2026-11-08")).await.expect("on"),
        vec![kept.id]
    );
    repo.restore_bible_presentation(archived.id)
        .await
        .expect("restore");
    assert_eq!(
        repo.sermon_ids_on(date("2026-11-08")).await.expect("on"),
        vec![kept.id, archived.id]
    );
}

#[tokio::test]
async fn an_archived_sermon_leaves_the_summaries() {
    // #940: the study's list and its „Pridať do kázne“ choice read the
    // summaries; an archived sermon (by hand or after a month) must leave them.
    let repo = repo().await;
    let kept = repo
        .create_sermon(&new_sermon("Ostáva", "2026-11-08"))
        .await
        .expect("create");
    let archived = repo
        .create_sermon(&new_sermon("Archív", "2026-11-08"))
        .await
        .expect("create");
    repo.archive_bible_presentation(archived.id)
        .await
        .expect("archive");

    let titles: Vec<String> = repo
        .list_sermon_summaries()
        .await
        .expect("summaries")
        .into_iter()
        .map(|summary| summary.title)
        .collect();
    assert_eq!(titles, ["Ostáva"]);

    repo.restore_bible_presentation(archived.id)
        .await
        .expect("restore");
    let restored: Vec<String> = repo
        .list_sermon_summaries()
        .await
        .expect("summaries")
        .into_iter()
        .map(|summary| summary.title)
        .collect();
    assert_eq!(restored, ["Ostáva", "Archív"]);
    assert!(repo.fetch_sermon(kept.id).await.expect("fetch").is_some());
}
