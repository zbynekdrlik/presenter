use chrono::Utc;
use presenter_core::SongCopy;
use std::collections::HashSet;

use super::*;
use crate::fixture::{ids, slide, texts, words, Site};

const FULL: &str = "main/translation/stage/Chorus";

/// What is done, the edit made of the song's slides, the texts it leaves.
type Case = (
    &'static str,
    fn(&[SlideId]) -> Edit,
    &'static [&'static str],
);

#[tokio::test]
async fn an_edit_changes_what_it_names_and_is_stored() {
    let site = Site::empty().await;
    let edits: [Case; 9] = [
        (
            "add at the start",
            |_| Edit::Add {
                at: Some(0),
                texts: texts("new"),
            },
            &["new", "A", "B", "C"],
        ),
        (
            "add in the middle",
            |_| Edit::Add {
                at: Some(1),
                texts: texts("new"),
            },
            &["A", "new", "B", "C"],
        ),
        (
            "add at the end",
            |_| Edit::Add {
                at: None,
                texts: texts("new"),
            },
            &["A", "B", "C", "new"],
        ),
        (
            "add far behind",
            |_| Edit::Add {
                at: Some(99),
                texts: texts("new"),
            },
            &["A", "B", "C", "new"],
        ),
        (
            "write",
            |id| Edit::Write {
                slide: id[1],
                texts: texts("new"),
            },
            &["A", "new", "C"],
        ),
        (
            "duplicate",
            |id| Edit::Duplicate(id[0]),
            &["A", "A", "B", "C"],
        ),
        ("delete", |id| Edit::Delete(id[1]), &["A", "C"]),
        (
            "order",
            |id| Edit::Order(vec![id[1], id[2], id[0]]),
            &["B", "C", "A"],
        ),
        // In the order of the song, not in the order they were chosen.
        (
            "paste",
            |id| Edit::Paste {
                slides: vec![id[2], id[0]],
                before: Some(id[1]),
            },
            &["A", "A", "C", "B", "C"],
        ),
    ];
    for (name, edit, expected) in edits {
        let song = site.song(name, &["A", "B", "C"]).await;
        let edited = site
            .edited(song.id, edit(&ids(&song.slides)))
            .await
            .unwrap();
        assert_eq!(words(&edited), expected, "{name}");
        let order: Vec<u32> = edited.iter().map(|slide| slide.order).collect();
        assert_eq!(
            order,
            (0..).take(edited.len()).collect::<Vec<_>>(),
            "{name}"
        );
        assert_eq!(site.stored(song.id).await, edited, "{name}");
        let left: HashSet<SlideId> = ids(&edited).into_iter().collect();
        assert_eq!(left.len(), edited.len(), "{name}: a slide is there twice");
    }
}

#[tokio::test]
async fn a_copy_has_everything_the_slide_has() {
    let site = Site::empty().await;
    let song = site.song("Song", &[FULL]).await;
    let slide = song.slides[0].id;
    let layout = Some("fulltext");
    let slides = &site.songbook.slides;
    slides.set_layout(song.id, slide, layout).await.unwrap();

    site.edited(song.id, Edit::Duplicate(slide)).await.unwrap();
    let paste = Edit::Paste {
        slides: vec![slide],
        before: None,
    };
    let edited = site.edited(song.id, paste).await.unwrap();

    assert_eq!(edited.len(), 3);
    let layouts = slides.layouts(song.id).await.unwrap();
    for copy in &edited {
        assert_eq!(copy.content, song.slides[0].content);
        assert_eq!(layouts.get(&copy.id).map(String::as_str), layout);
    }
}

#[tokio::test]
async fn a_song_always_has_a_slide() {
    let site = Site::empty().await;
    let song = site.song("Song", &[FULL]).await;
    let slide = song.slides[0].id;
    let slides = &site.songbook.slides;
    slides
        .set_layout(song.id, slide, Some("fulltext"))
        .await
        .unwrap();

    let edited = site.edited(song.id, Edit::Delete(slide)).await.unwrap();
    assert_eq!(words(&edited), [""]);
    assert_ne!(edited[0].id, slide);
    assert_eq!(
        slides.layout_of(slide).await.unwrap(),
        None,
        "its layout goes with it"
    );
}

#[tokio::test]
async fn a_group_is_a_name_or_nothing() {
    let site = Site::empty().await;
    let song = site.song("Song", &[FULL]).await;
    let slide = song.slides[0].id;
    for (sent, stored) in [(" Bridge ", Some("Bridge")), ("  ", None)] {
        let texts = SlideTexts {
            group: Some(sent.to_string()),
            ..texts("A")
        };
        site.edited(song.id, Edit::Write { slide, texts })
            .await
            .unwrap();
        let slides = site.stored(song.id).await;
        let group = slides[0].content.group.as_ref().map(SlideGroup::name);
        assert_eq!(group, stored);
    }
}

#[tokio::test]
async fn an_edit_that_cannot_be_done_changes_nothing() {
    let site = Site::empty().await;
    let song = site.song("Song", &["A", "B", "C"]).await;
    let id = ids(&song.slides);
    let gone = SlideId::new();
    let long = || texts(&"a".repeat(4001));
    let too_long = "slide text exceeds 4000 characters";
    let refused = [
        (
            Edit::Write {
                slide: gone,
                texts: texts("new"),
            },
            Why::NotThere,
            "slide not found",
        ),
        (Edit::Duplicate(gone), Why::NotThere, "slide not found"),
        (Edit::Delete(gone), Why::NotThere, "slide not found"),
        (
            Edit::Write {
                slide: id[0],
                texts: long(),
            },
            Why::Unfit,
            too_long,
        ),
        (
            Edit::Add {
                at: None,
                texts: long(),
            },
            Why::Unfit,
            too_long,
        ),
        // Nothing may be lost when the page did not know of a slide.
        (
            Edit::Order(vec![id[1], id[0]]),
            Why::Stale,
            "slide order length mismatch",
        ),
        (
            Edit::Order(vec![id[0], id[1], gone]),
            Why::Unfit,
            "unknown slide in reorder request",
        ),
        (
            Edit::Order(vec![id[0], id[0], id[1]]),
            Why::Unfit,
            "unknown slide in reorder request",
        ),
        (
            Edit::Paste {
                slides: vec![id[0], gone],
                before: None,
            },
            Why::Unfit,
            "one or more slides no longer exist",
        ),
        (
            Edit::Paste {
                slides: Vec::new(),
                before: None,
            },
            Why::Unfit,
            "one or more slides no longer exist",
        ),
        (
            Edit::Paste {
                slides: vec![id[0]],
                before: Some(gone),
            },
            Why::Stale,
            "the paste position no longer exists — refresh and try again",
        ),
    ];
    for (edit, why, expected) in refused {
        let asked = format!("{edit:.60?}");
        let refusal = site.edited(song.id, edit).await.unwrap_err();
        assert_eq!(refusal, Refusal::new(why, expected), "{asked}");
        assert_eq!(site.stored(song.id).await, song.slides, "{asked}");
    }

    let nowhere = site
        .edited(PresentationId::new(), Edit::Delete(id[0]))
        .await;
    assert_eq!(
        nowhere.unwrap_err(),
        Refusal::not_there("presentation not found")
    );
}

/// #558: a number would point at another gap when somebody deleted a slide.
#[tokio::test]
async fn slides_are_pasted_before_the_slide_and_not_at_its_old_place() {
    let site = Site::empty().await;
    let song = site.song("Song", &["A", "B", "C"]).await;
    let id = ids(&song.slides);
    site.edited(song.id, Edit::Delete(id[1])).await.unwrap();
    let paste = Edit::Paste {
        slides: vec![id[0]],
        before: Some(id[2]),
    };
    let edited = site.edited(song.id, paste).await.unwrap();
    assert_eq!(words(&edited), ["A", "A", "C"]);
}

#[tokio::test]
async fn edits_made_at_once_are_all_there() {
    let site = Site::empty().await;
    let song = site.song("Song", &["A"]).await.id;
    let edits: Vec<_> = (0..10)
        .map(|number| {
            let slides = site.songbook.slides.clone();
            let texts = texts(&number.to_string());
            tokio::spawn(async move {
                let edited = slides.edit(song, Edit::Add { at: None, texts }).await;
                edited.map(|edited| edited.slides.len())
            })
        })
        .collect();
    let mut lengths = Vec::new();
    for edit in edits {
        lengths.push(edit.await.unwrap().unwrap());
    }
    lengths.sort_unstable();
    assert_eq!(
        lengths,
        (2..=11).collect::<Vec<_>>(),
        "each saw those before it"
    );
    assert_eq!(site.stored(song).await.len(), 11);
}

/// Otherwise the stage could get the older of two edits as the last one.
#[tokio::test]
async fn the_next_edit_waits_until_the_last_one_is_shown() {
    let site = Site::empty().await;
    let song = site.song("Song", &["A"]).await.id;
    let slides = &site.songbook.slides;
    let add = || Edit::Add {
        at: None,
        texts: texts("B"),
    };
    let shown = slides.edit(song, add()).await.unwrap();
    let mut next = Box::pin(slides.edit(song, add()));
    tokio::select! {
        biased;
        _ = &mut next => panic!("it did not wait"),
        () = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
    }
    assert_eq!(site.stored(song).await.len(), 2);
    assert_eq!(site.told(), [song.to_string()], "only the new song");
    assert_eq!(shown.shown().len(), 2);
    assert_eq!(site.told(), [song.to_string()], "told once it is shown");
    assert_eq!(next.await.unwrap().slides.len(), 3);
}

/// #558: an edit once built on a copy kept in memory and overwrote the song
/// that had come from the other hall.
#[tokio::test]
async fn an_edit_builds_on_what_came_from_the_other_hall() {
    let site = Site::empty().await;
    let song = site.song("Song", &["Original"]).await;
    let ours = site.songbook.exchange.songs().await.unwrap();
    let sync_id = ours
        .into_iter()
        .find(|mark| mark.name == "Song")
        .unwrap()
        .sync_id;
    let newer = SongCopy {
        sync_id,
        library_sync_id: None,
        library_name: "Songs".to_string(),
        name: "Song".to_string(),
        updated_at: Utc::now(),
        deleted_at: None,
        slides: vec![slide(0, "PeerA"), slide(1, "PeerB")],
    };
    let theirs = HashSet::new();
    let stored = site.repository.apply_sync_presentation(&newer, &theirs);
    assert!(stored.await.unwrap().0.wrote());

    let add = Edit::Add {
        at: None,
        texts: SlideTexts::default(),
    };
    let edited = site.edited(song.id, add).await.unwrap();
    assert_eq!(words(&edited), ["PeerA", "PeerB", ""]);
}

#[tokio::test]
async fn a_slide_gets_a_layout_that_can_be_chosen() {
    let site = Site::empty().await;
    let song = site.song("Song", &["A", "B"]).await;
    let (id, slide) = (song.id, song.slides[0].id);
    let slides = &site.songbook.slides;
    slides
        .set_layout(id, slide, Some("fulltext"))
        .await
        .unwrap();
    slides.set_layout(id, slide, Some("timer")).await.unwrap();
    let layouts = slides.layouts(id).await.unwrap();
    assert_eq!(layouts, HashMap::from([(slide, "timer".to_string())]));

    let refused = [
        (
            slide,
            Some("camera-crew"),
            "'camera-crew' is not an operator-selectable",
        ),
        (
            slide,
            Some("no-such-layout"),
            "unknown stage layout: no-such-layout",
        ),
        (SlideId::new(), Some("fulltext"), "slide not found"),
        (SlideId::new(), None, "slide not found"),
    ];
    for (slide, code, words) in refused {
        let refused = slides.set_layout(id, slide, code).await.unwrap_err();
        assert!(refused.to_string().starts_with(words), "{refused}");
    }
    assert_eq!(slides.layouts(id).await.unwrap(), layouts);

    slides.set_layout(id, slide, None).await.unwrap();
    assert_eq!(slides.layouts(id).await.unwrap(), HashMap::new());
    let nowhere = slides.layouts(PresentationId::new()).await.unwrap_err();
    assert_eq!(nowhere.to_string(), "presentation not found");
}
