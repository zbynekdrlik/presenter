//! Späť on a toast (spec §7.6), in the sermon's queue: an open editor follows,
//! and a refusal keeps Späť on screen, because the item exists only there.

use leptos::prelude::*;
use presenter_api::bible::sermons::{
    DeleteItem, ReadSermon, Seen, Sermon, SermonItem, SermonPassage,
};
use presenter_core::BiblePresentationId;
use uuid::Uuid;

use super::add_to_sermon::add_with_retry;
use super::sermon_editor::{editor_for, end_turn, take_turn, SAVE_FIRST};
use super::{sermon_error, Study, Undo};
use crate::api::call::call;
use crate::api::ApiError;

async fn delete_with_retry(sermon: BiblePresentationId, item: Uuid) -> Result<Sermon, ApiError> {
    let seen = |held: Sermon| Seen {
        expected_revision: held.revision,
    };
    let held = call(ReadSermon, sermon, ()).await?;
    match call(DeleteItem, (sermon, item), seen(held)).await {
        Err(err) if err.is_conflict() => {
            let fresh = call(ReadSermon, sermon, ()).await?;
            call(DeleteItem, (sermon, item), seen(fresh)).await
        }
        other => other,
    }
}

/// Späť on "Pridané": the added item goes again, in the sermon's queue, so an
/// editor open on it follows. A refusal keeps Späť on screen.
pub(super) fn undo_added(s: Study, sermon: BiblePresentationId, item: Uuid) {
    let e = editor_for(s, sermon);
    leptos::task::spawn_local(async move {
        let offer_again = |message: String| {
            s.tell_undo(message, Undo::Added { sermon, item });
        };
        if !take_turn(e).await {
            offer_again(SAVE_FIRST.to_string());
            return;
        }
        match delete_with_retry(sermon, item).await {
            Ok(detail) => {
                e.apply(detail);
                s.tell("Odstránené z kázne".to_string());
            }
            Err(err) => offer_again(sermon_error(&err)),
        }
        end_turn(e);
    });
}

/// Späť on "Vrátený pôvodný text": the preacher's own one again, as if typed.
pub(super) fn undo_original(s: Study, sermon: BiblePresentationId, item: Uuid, text: String) {
    editor_for(s, sermon).edit(item, |draft| draft.set(Some(text)));
}

/// Späť on "Odstránené", in the sermon's queue: the item at the same position
/// with the preacher's text. A refusal keeps Späť on screen: the item exists
/// only there.
pub(super) fn undo_removed(
    s: Study,
    sermon: BiblePresentationId,
    item: SermonItem,
    position: usize,
) {
    let e = editor_for(s, sermon);
    leptos::task::spawn_local(async move {
        let offer_again = |message: String, item: SermonItem| {
            s.tell_undo(
                message,
                Undo::Removed {
                    sermon,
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
        match add_with_retry(sermon, Some(position), &passage).await {
            Ok((detail, _)) => e.apply(detail),
            Err(err) => offer_again(sermon_error(&err), item),
        }
        end_turn(e);
    });
}
