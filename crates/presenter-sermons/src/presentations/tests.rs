//! #1150: Presenter's slide editor and the console change a sermon's own text;
//! a plain presentation is changed as it is.

use presenter_api::bible::sermons::SermonEdit;
use presenter_core::bible::NLT;
use presenter_core::missing;
use presenter_core::slide::{BibleSlideMetadata, BibleSlideVerseRef, SlideMetadata};
use presenter_kit::capture::{quoted, Capture};
use presenter_kit::{local_today, Why};
use presenter_persistence::SermonWrite;

use super::*;
use crate::fixture::{passage, preacher, refusal, Site, CUT, KJV};

/// What the operator console sends: Hebrews 11 in `translation`.
fn console_slide(translation: &str, verses: &[(u16, u16)]) -> NewSlide {
    let verses = verses
        .iter()
        .map(|(start, end)| BibleSlideVerseRef::new(*start, *end));
    let metadata = BibleSlideMetadata {
        translation_code: translation.to_string(),
        secondary_translation_code: None,
        book: "Hebrejom".to_string(),
        book_code: Some("HEB".to_string()),
        book_number: Some(58),
        chapter: 11,
        verses: verses.collect(),
        main_reference_label: None,
        translation_reference_label: None,
    };
    NewSlide {
        text: text("text", "Hebrejom 11 (SEB)"),
        metadata: Some(SlideMetadata::new().with_bible(metadata)),
    }
}

fn text(main: &str, reference: &str) -> SlideText {
    SlideText {
        bible_main: main.to_string(),
        bible_main_reference: reference.to_string(),
        ..SlideText::default()
    }
}

fn empty_slide() -> NewSlide {
    NewSlide {
        text: SlideText::default(),
        metadata: None,
    }
}

fn after(slide: BibleSlideId, slides: Vec<NewSlide>) -> NewSlides {
    NewSlides {
        after: Some(slide),
        slides,
    }
}

fn at_the_end(slides: Vec<NewSlide>) -> NewSlides {
    NewSlides {
        after: None,
        slides,
    }
}

fn references(slides: &[BibleSlide]) -> Vec<&str> {
    let slides = slides.iter();
    slides
        .map(|slide| slide.bible_main_reference.as_str())
        .collect()
}

/// Write `main` on the slide as the slide editor does; what it sends besides
/// the main text is not used for a sermon.
async fn write_slide(
    site: &Site,
    at: (BiblePresentationId, BibleSlideId),
    main: &str,
) -> anyhow::Result<BibleSlide> {
    let presentations = &site.preparation.presentations;
    presentations
        .edit_slide(at, text(main, "Niečo 1:1"), preacher())
        .await
}

#[tokio::test]
async fn a_slide_written_in_the_slide_editor_is_the_sermons_text() {
    let site = Site::hebrews().await;
    let id = site
        .written(&format!("{}\n\n{}", passage(1, 1), passage(2, 3)))
        .await
        .id;
    let slides = site.slides(id).await;

    let written = "1. Viera je zárukou toho, v čo dúfame";
    let answered = write_slide(&site, (id, slides[0].id), written).await;
    let answered = answered.expect("a sermon's slide is changed");

    assert_eq!(answered.id, slides[0].id);
    assert_eq!(answered.bible_main_reference, "Hebrejom 11:1a (SEB)");
    let now = site.sermon(id).await;
    assert_eq!(
        now.text,
        format!(
            "Hebrejom 11:1 (SEB)\nViera je zárukou toho, v čo dúfame\n\n{}",
            passage(2, 3)
        )
    );
    assert_eq!(now.revision, 2);
    assert_eq!(site.slides(id).await[1], slides[1]);

    // The page goes on from it, and what was made in the editor stays.
    let more = format!("{}\n\n\nZáver", now.text);
    site.write(id, 2, &more).await.expect("write");
    assert_eq!(site.slides(id).await[0], answered);
}

#[tokio::test]
async fn an_empty_slide_is_added_after_a_slide_and_deleted_again() {
    let site = Site::hebrews().await;
    let text = format!("{}\n\n{}", passage(1, 1), passage(2, 3));
    let id = site.written(&text).await.id;
    let slides = site.slides(id).await;
    let presentations = &site.preparation.presentations;

    let gap = after(slides[0].id, vec![empty_slide()]);
    let longer = presentations.add_slides(id, gap, preacher()).await;
    let longer = longer.expect("an empty slide").slides;

    assert_eq!(
        references(&longer),
        ["Hebrejom 11:1 (SEB)", "", "Hebrejom 11:2-3 (SEB)"]
    );
    assert_eq!(longer[1].bible_main, "");
    assert_eq!(
        site.sermon(id).await.text,
        format!("{}\n\n\n{}", passage(1, 1), passage(2, 3))
    );
    let gap = (id, longer[1].id);
    let shorter = presentations.delete_slide(gap, preacher()).await;
    assert_eq!(shorter.expect("delete").slides, slides);
    assert_eq!(site.sermon(id).await.text, text);
}

#[tokio::test]
async fn slides_are_ordered_and_deleted_with_the_preachers_cuts() {
    let site = Site::hebrews().await;
    let text = format!("Hebrejom 11:1 (SEB)\n{CUT}\n\n{}\n\n—\nTéma", passage(2, 3));
    let id = site.written(&text).await.id;
    let slides = site.slides(id).await;
    let presentations = &site.preparation.presentations;

    let turned = [slides[2].id, slides[1].id, slides[0].id];
    let ordered = presentations.order_slides(id, &turned, preacher()).await;
    let ordered = ordered.expect("order").slides;
    let ids: Vec<BibleSlideId> = ordered.iter().map(|slide| slide.id).collect();
    assert_eq!(ids, turned);
    assert_eq!(
        site.sermon(id).await.text,
        format!("Téma\n\n{}\n\nHebrejom 11:1 (SEB)\n{CUT}", passage(2, 3))
    );
    let same = presentations.order_slides(id, &turned, preacher()).await;
    assert_eq!(same.expect("the same order").slides, ordered);
    assert_eq!(site.sermon(id).await.revision, 2, "nothing written");

    let middle = (id, slides[1].id);
    let left = presentations.delete_slide(middle, preacher()).await;
    let left = left.expect("delete").slides;
    assert_eq!(references(&left), ["", "Hebrejom 11:1a (SEB)"]);
    let err = presentations.delete_slide(middle, preacher()).await;
    let err = err.expect_err("it is gone");
    assert_eq!(refusal(&err).why, Why::NotThere);
}

/// A verse over the limit is several slides of one text; one of them changes.
#[tokio::test]
async fn one_part_of_a_long_verse_is_changed() {
    let site = Site::hebrews().await;
    site.set_limit(60).await;
    let id = site.written(&passage(1, 1)).await.id;
    let slides = site.slides(id).await;
    assert_eq!(slides.len(), 2);
    let second = &slides[1].bible_main;
    let shorter = second.trim_end_matches(" čo nevidíme,").to_string();
    assert_ne!(&shorter, second);

    let written = write_slide(&site, (id, slides[1].id), &shorter).await;
    written.expect("write");

    let text = site.sermon(id).await.text;
    assert!(!text.contains("nevidíme"), "{text}");
    assert!(
        text.starts_with("Hebrejom 11:1 (SEB)\nViera je zárukou"),
        "{text}"
    );
}

/// A text is stored as its card is left, and the tap that leaves it is often
/// the next change ("+ Prázdna", ✕): neither may refuse the other.
#[tokio::test]
async fn changes_of_a_sermons_slides_made_at_once_are_all_kept() {
    let site = Site::hebrews().await;
    let text = format!("{}\n\n{}\n\n—\nTéma", passage(1, 1), passage(2, 3));
    let id = site.written(&text).await.id;
    let slides = site.slides(id).await;
    let presentations = &site.preparation.presentations;

    let gap = after(slides[0].id, vec![empty_slide()]);
    let (shorter, gap, gone) = tokio::join!(
        write_slide(&site, (id, slides[0].id), "1. Viera je zárukou"),
        presentations.add_slides(id, gap, preacher()),
        presentations.delete_slide((id, slides[2].id), preacher()),
    );

    shorter.expect("the text");
    gap.expect("the empty slide");
    gone.expect("the deleted slide");
    let now = site.sermon(id).await;
    assert_eq!(
        now.text,
        format!(
            "Hebrejom 11:1 (SEB)\nViera je zárukou\n\n\n{}",
            passage(2, 3)
        )
    );
}

#[tokio::test]
async fn a_slide_emptied_before_an_empty_one_is_stored_and_answered() {
    let site = Site::hebrews().await;
    let text = format!("{}\n\n{}\n\n\nTéma", passage(1, 1), passage(2, 3));
    let id = site.written(&text).await.id;
    let slides = site.slides(id).await;

    let emptied = write_slide(&site, (id, slides[1].id), "").await;

    assert_eq!(emptied.expect("stored").bible_main, "");
    assert_eq!(
        references(&site.slides(id).await),
        ["Hebrejom 11:1 (SEB)", "", "", ""],
        "two empty slides and the topic"
    );
}

/// One word left of a verse whose translation needs two slides: the second one
/// shows `…`, and the sermon can still be changed slide by slide.
#[tokio::test]
async fn a_verse_shorter_than_its_translation_can_be_changed() {
    let site = Site::hebrews().await;
    site.set_limit(60).await;
    let first = site.written("Hebrejom 11:1 (SEB)\nViera\n\n—\nTéma").await;
    let id = first.id;
    let edit = SermonEdit {
        expected_revision: first.revision,
        title: None,
        service_date: None,
        secondary_translation: Some(Some("eng-kjv".to_string())),
    };
    let both = site.preparation.sermons.edit(id, edit, preacher()).await;
    both.expect("second language");
    let slides = site.slides(id).await;
    let mains: Vec<&str> = slides
        .iter()
        .map(|slide| slide.bible_main.as_str())
        .collect();
    assert_eq!(mains, ["1a. Viera", "1b. …", "Téma"]);

    let other = write_slide(&site, (id, slides[2].id), "Iná téma").await;
    other.expect("another slide is changed");

    assert_eq!(
        site.sermon(id).await.text,
        "Hebrejom 11:1 (SEB)\nViera\n\n—\nIná téma"
    );
}

#[tokio::test]
async fn console_verses_join_a_sermon_as_passages() {
    let site = Site::hebrews().await;
    let id = site.written(&passage(1, 1)).await.id;
    let presentations = &site.preparation.presentations;

    // One passage split over two slides (2, then 3) + a verse in KJV.
    let sent = at_the_end(vec![
        console_slide("slk-seb", &[(2, 2)]),
        console_slide("slk-seb", &[(3, 3)]),
        console_slide("eng-kjv", &[(1, 1)]),
    ]);
    let longer = presentations.add_slides(id, sent, preacher()).await;
    let longer = longer.expect("a sermon takes verses from the console");

    let now = site.sermon(id).await;
    assert_eq!(
        now.text,
        format!(
            "{}\n\n{}\n\nHebrews 11:1 (KJV)\n{}",
            passage(1, 1),
            passage(2, 3),
            KJV[0]
        )
    );
    assert_eq!(now.revision, 2);
    assert_eq!(longer.slides, site.slides(id).await);
    let nlt = at_the_end(vec![console_slide(NLT, &[(1, 1)])]);
    let err = presentations.add_slides(id, nlt, preacher()).await;
    let err = err.expect_err("the NLT is not stored");
    assert_eq!(refusal(&err).why, Why::Unfit);
}

/// Slides made by older rules of the text: the change is refused, they are
/// made again, and the next one goes through.
#[tokio::test]
async fn slides_of_older_rules_are_made_again_before_a_change() {
    let site = Site::hebrews().await;
    let id = site.written(&passage(1, 1)).await.id;
    let mut old = console_slide("slk-seb", &[(1, 1)]);
    old.text.bible_main = "1. Iné slová".to_string();
    let old = stored(old).expect("a slide");
    let gone = (id, old.id);
    let write = SermonWrite {
        expected_revision: 1,
        title: "Kázeň".to_string(),
        service_date: local_today(),
        secondary_translation_code: None,
        text: passage(1, 1),
        slides: vec![old],
    };
    let written = site.repository.save_sermon_change(id, &write).await;
    written.expect("old slides");
    assert_eq!(site.sermon(id).await.slides[0].place, None);
    let presentations = &site.preparation.presentations;

    let err = presentations.delete_slide(gone, preacher()).await;
    let err = err.expect_err("made again first");

    assert_eq!(refusal(&err).why, Why::Stale);
    let slide = site.slides(id).await.remove(0);
    assert!(slide.bible_main.starts_with("1. Viera je zárukou"));
    let left = presentations.delete_slide((id, slide.id), preacher()).await;
    assert!(left.expect("now it goes").slides.is_empty());
}

/// #939: the AI replaces every slide of what it made; a sermon's text would be
/// lost. The title may change.
#[tokio::test]
async fn a_sermons_slides_are_not_replaced_all_at_once() {
    let site = Site::hebrews().await;
    let id = site.written(&passage(1, 3)).await.id;
    let before = site.slides(id).await;
    let presentations = &site.preparation.presentations;

    let err = presentations
        .replace_slides(id, Vec::new(), preacher())
        .await;
    let err = err.expect_err("refused");

    let words = "Toto je kázeň: mení sa jej text alebo jednotlivé slajdy, nie všetky naraz";
    assert_eq!(refusal(&err), &Refusal::unfit(words));
    let renamed = presentations.rename(id, "Nový názov", preacher()).await;
    renamed.expect("rename stays allowed");
    assert_eq!(site.sermon(id).await.title, "Nový názov");
    assert_eq!(site.slides(id).await, before);
}

/// A plain presentation with a slide for each of `texts`.
async fn plain(site: &Site, texts: &[&str]) -> Prepared {
    let presentations = &site.preparation.presentations;
    let slides = texts.iter().map(|main| NewSlide {
        text: text(main, "Hebrejom 11 (SEB)"),
        ..console_slide("slk-seb", &[(1, 1)])
    });
    let added = presentations.add("Ad hoc", slides.collect(), preacher());
    added.await.expect("add")
}

fn mains(slides: &[BibleSlide]) -> Vec<(u32, &str)> {
    let slides = slides.iter();
    slides
        .map(|slide| (slide.order, slide.bible_main.as_str()))
        .collect()
}

#[tokio::test]
async fn a_plain_presentation_keeps_what_was_written_and_its_order() {
    let site = Site::hebrews().await;
    let first = plain(&site, &["a", "b"]).await;
    let (id, slides) = (first.id, first.slides);
    let presentations = &site.preparation.presentations;

    let gap = after(slides[0].id, vec![empty_slide()]);
    let longer = presentations.add_slides(id, gap, preacher()).await;
    let longer = longer.expect("an empty slide").slides;
    assert_eq!(mains(&longer), [(0, "a"), (1, ""), (2, "b")]);

    let edited = write_slide(&site, (id, slides[1].id), "iné").await;
    let edited = edited.expect("edit");
    assert_eq!(edited.bible_main_reference, "Niečo 1:1");
    assert_eq!(edited.metadata, slides[1].metadata, "its verses stay");

    // The one it does not name was added meanwhile, an unknown one is ignored.
    let named = [slides[1].id, BibleSlideId::new(), slides[0].id];
    let ordered = presentations.order_slides(id, &named, preacher()).await;
    let ordered = ordered.expect("order").slides;
    assert_eq!(mains(&ordered), [(0, "iné"), (1, "a"), (2, "")]);
    assert_eq!(site.slides(id).await, ordered);

    let left = presentations.delete_slide((id, slides[0].id), preacher());
    let left = left.await.expect("delete").slides;
    assert_eq!(mains(&left), [(0, "iné"), (1, "")]);
    assert_eq!(site.slides(id).await, left);
}

/// Two devices edit two slides at once: both texts are kept.
#[tokio::test]
async fn changes_of_a_plain_presentation_made_at_once_are_all_kept() {
    let site = Site::hebrews().await;
    let first = plain(&site, &["a", "b"]).await;
    let (id, slides) = (first.id, first.slides);

    let (one, two) = tokio::join!(
        write_slide(&site, (id, slides[0].id), "A"),
        write_slide(&site, (id, slides[1].id), "B"),
    );

    one.expect("first");
    two.expect("second");
    assert_eq!(mains(&site.slides(id).await), [(0, "A"), (1, "B")]);
}

#[tokio::test]
async fn what_a_plain_presentation_does_not_do_is_said() {
    let site = Site::hebrews().await;
    let first = plain(&site, &["a"]).await;
    let (id, slide) = (first.id, first.slides[0].id);

    let long = write_slide(&site, (id, slide), &"a".repeat(4_001)).await;
    let long = long.expect_err("too long");
    let long = refusal(&long);
    assert_eq!(
        (long.why, long.words.as_ref()),
        (Why::Unfit, "Jeden slajd môže mať najviac 4000 znakov")
    );
    let gone = write_slide(&site, (id, BibleSlideId::new()), "a").await;
    let gone = gone.expect_err("no such slide");
    assert_eq!(refusal(&gone).words, missing::SLIDE);
    let nowhere = (BiblePresentationId::new(), slide);
    let nowhere = write_slide(&site, nowhere, "a").await;
    let nowhere = nowhere.expect_err("no such presentation");
    assert!(is_gone(&nowhere), "{nowhere:#}");
    assert_eq!(mains(&site.slides(id).await), [(0, "a")]);
}

#[tokio::test]
async fn nothing_is_divided_to_a_limit_no_slide_can_have() {
    let site = Site::hebrews().await;
    let id = plain(&site, &["a b"]).await.id;
    let presentations = &site.preparation.presentations;

    let refused = presentations.divide_again(0, preacher()).await;

    let refused = refused.expect_err("no such slide");
    assert_eq!(refusal(&refused).why, Why::Unfit);
    assert_eq!(mains(&site.slides(id).await), [(0, "a b")]);
}

/// The pages read again and the journal names who it was, once for each write.
#[tokio::test]
async fn a_change_is_told_and_logged_with_its_writer() {
    let site = Site::hebrews().await;
    let first = plain(&site, &["a"]).await;
    let (id, slide) = (first.id, first.slides[0].id);
    site.told();
    let capture = Capture::install();

    write_slide(&site, (id, slide), "b").await.expect("edit");
    write_slide(&site, (id, slide), "b").await.expect("same");

    assert_eq!(site.told(), [id.to_string()], "the same text is no write");
    let lines = capture.events(LOG_TARGET);
    assert_eq!(lines.len(), 1, "{lines:?}");
    let field = |name| lines[0].field(name).map(str::to_string);
    assert_eq!(field("op"), Some(quoted("write_slide")));
    assert_eq!(field("presentation_id"), Some(quoted(&id.to_string())));
    assert_eq!(field("author"), Some(quoted("preacher@example.org")));
    assert_eq!(field("client_ip"), Some(quoted("203.0.113.9")));
}
