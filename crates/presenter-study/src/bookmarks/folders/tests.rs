use presenter_api::study::bookmarks::{BookmarkPlace, NewBookmark};
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};
use presenter_kit::Why;
use presenter_persistence::RepositoryError;

use super::*;
use crate::fixture::{refusal, Site};

async fn site() -> Site {
    let site = Site::empty().await;
    let seb = BibleTranslation::new("slk-seb", "slk-seb", "sk");
    let passages = (1..=3)
        .map(|verse| {
            let reference = BibleReference::new_with_code("Hebrejom", "HEB", 58, 11, verse, verse)
                .expect("reference");
            BiblePassage::new(reference, seb.clone(), format!("verš {verse}"))
        })
        .collect();
    site.install("slk-seb", passages).await;
    site
}

fn named(name: &str, place: &BookmarkPlace) -> NewBookmark {
    NewBookmark {
        name: name.to_string(),
        place: place.clone(),
        folder: None,
        index: None,
    }
}

fn heb(verse: u16) -> BookmarkPlace {
    BookmarkPlace {
        translation: "slk-seb".to_string(),
        book_code: "HEB".to_string(),
        chapter: 11,
        verse,
        verse_end: None,
        edited: None,
    }
}

#[test]
fn a_folder_name_is_trimmed_bounded_and_never_the_default_one() {
    assert_eq!(check_folder_name("  Viera ").as_deref(), Ok("Viera"));
    assert_eq!(
        check_folder_name("   ").map_err(|refused| refused.words),
        Err("Priečinok potrebuje názov".to_string())
    );
    let fits = "ž".repeat(MAX_FOLDER_NAME_CHARS);
    assert_eq!(check_folder_name(&fits).as_deref(), Ok(fits.as_str()));
    let long = "ž".repeat(MAX_FOLDER_NAME_CHARS + 1);
    assert!(check_folder_name(&long).is_err());
    let reserved = check_folder_name(" kde som SKONČIL ").unwrap_err();
    assert!(
        reserved.words.contains("predvolený priečinok"),
        "{}",
        reserved.words
    );
}

#[tokio::test]
async fn folders_hold_their_own_bookmarks_and_a_delete_takes_them() {
    let site = site().await;
    let me = Some("preacher@example.org");
    let viera = site
        .bookmarks
        .add_folder(me, "  Viera ")
        .await
        .expect("folder");
    assert_eq!(viera.name, "Viera");
    site.bookmarks
        .add(me, &named("Hebrejom 11:1", &heb(1)))
        .await
        .expect("default");
    site.bookmarks
        .add(
            me,
            &NewBookmark {
                folder: Some(viera.id),
                ..named("Hebrejom 11:2", &heb(2))
            },
        )
        .await
        .expect("in folder");
    let list = site.bookmarks.list(me, Some(viera.id)).await.expect("list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "Hebrejom 11:2");
    assert_eq!(list[0].text.as_deref(), Some("verš 2"));
    let all = site.bookmarks.folders(me).await.expect("folders");
    assert_eq!(all.default_count, 1);
    assert_eq!(
        all.folders,
        vec![Folder {
            id: viera.id,
            name: "Viera".to_string(),
            count: 1
        }]
    );
    let renamed = site
        .bookmarks
        .rename_folder(me, viera.id, " Viera a nádej ")
        .await
        .expect("rename");
    assert_eq!(renamed.name, "Viera a nádej");
    let gone = site
        .bookmarks
        .delete_folder(me, viera.id)
        .await
        .expect("delete");
    assert_eq!(gone.count, 1);
    assert!(site
        .bookmarks
        .folders(me)
        .await
        .expect("folders")
        .folders
        .is_empty());
    let default = site.bookmarks.list(me, None).await.expect("default");
    assert_eq!(default.len(), 1, "the default folder is untouched");
}

#[tokio::test]
async fn a_name_in_use_is_409_and_the_limit_is_422() {
    let site = site().await;
    site.bookmarks
        .add_folder(None, "Viera")
        .await
        .expect("folder");
    let err = site.bookmarks.add_folder(None, "viera").await.unwrap_err();
    assert!(matches!(
        err.downcast_ref::<RepositoryError>(),
        Some(RepositoryError::Conflict(_))
    ));
    let err = site
        .bookmarks
        .add_folder(None, "Kde som skončil")
        .await
        .unwrap_err();
    assert_eq!(refusal(&err).why, Why::Unfit);
    for index in 1..MAX_FOLDERS {
        site.bookmarks
            .add_folder(None, &format!("T {index}"))
            .await
            .expect("under the limit");
    }
    let err = site.bookmarks.add_folder(None, "Navyše").await.unwrap_err();
    assert_eq!(
        refusal(&err).words,
        format!("Priečinkov môže byť najviac {MAX_FOLDERS} — niektorý zmaž")
    );
}
