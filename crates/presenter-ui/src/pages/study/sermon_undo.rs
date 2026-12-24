//! Späť on a toast (spec §7.6), in the sermon's queue: an open editor follows,
//! and a refusal keeps Späť on screen, because the item exists only there.

use leptos::prelude::*;

use super::add_to_sermon::add_with_retry;
use super::sermon_editor::{editor_for, end_turn, take_turn, SAVE_FIRST};
use super::{sermon_error, Study, Undo};
use crate::api::sermons::{self, is_conflict, SermonDetail, SermonItem, SermonPassage};
use crate::api::ApiError;

async fn delete_with_retry(sermon: &str, item: &str) -> Result<SermonDetail, ApiError> {
    let held = sermons::get_sermon(sermon).await?;
    match sermons::delete_item(sermon, item, held.revision).await {
        Err(err) if is_conflict(&err) => {
            let fresh = sermons::get_sermon(sermon).await?;
            sermons::delete_item(sermon, item, fresh.revision).await
        }
        other => other,
    }
}

/// Späť on "Pridané": the added item goes again, in the sermon's queue, so an
/// editor open on it follows. A refusal keeps Späť on screen.
pub(super) fn undo_added(s: Study, sermon: String, item: String) {
    let e = editor_for(s, &sermon);
    leptos::task::spawn_local(async move {
        let offer_again = |message: String, item: String| {
            s.tell_undo(
                message,
                Undo::Added {
                    sermon: e.id(),
                    item,
                },
            );
        };
        if !take_turn(e).await {
            offer_again(SAVE_FIRST.to_string(), item);
            return;
        }
        match delete_with_retry(&e.id(), &item).await {
            Ok(detail) => {
                e.apply(detail);
                s.tell("Odstránené z kázne".to_string());
            }
            Err(err) => offer_again(sermon_error(&err), item),
        }
        end_turn(e);
    });
}

/// Späť on "Vrátený pôvodný text": the preacher's own one again, as if typed.
pub(super) fn undo_original(s: Study, sermon: &str, item: &str, text: String) {
    editor_for(s, sermon).edit(item, |draft| draft.set(Some(text)));
}

/// Späť on "Odstránené", in the sermon's queue: the item at the same position
/// with the preacher's text. A refusal keeps Späť on screen: the item exists
/// only there.
pub(super) fn undo_removed(s: Study, sermon: String, item: SermonItem, position: usize) {
    let e = editor_for(s, &sermon);
    leptos::task::spawn_local(async move {
        let offer_again = |message: String, item: SermonItem| {
            s.tell_undo(
                message,
                Undo::Removed {
                    sermon: e.id(),
                    item: Box::new(item),
                    position,
                },
            );
        };
        if !take_turn(e).await {
            offer_again(SAVE_FIRST.to_string(), item);
            return;
        }
        let passage = SermonPassage {
            translation: item.translation.clone(),
            book_code: item.book_code.clone(),
            chapter: item.chapter,
            verse_start: item.verse_start,
            verse_end: item.verse_end,
            text: item.edited.clone(),
        };
        match add_with_retry(&e.id(), Some(position), &passage).await {
            Ok((detail, _)) => e.apply(detail),
            Err(err) => offer_again(sermon_error(&err), item),
        }
        end_turn(e);
    });
}
