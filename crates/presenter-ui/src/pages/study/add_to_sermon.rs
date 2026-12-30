//! Pridať do kázne (spec §7.6): a passage goes to the end of the sermon the
//! preacher picks in the sheet, EVERY time (#936, owner 2026-11-12: "Musí mi
//! vždy dať na výber a ponúknuť vytvoriť novú") — "Nová kázeň" first, then the
//! sermons by the newest service date. `study.activeSermon` only marks the last
//! one used ("naposledy"), it never picks. The page read the sermon just now,
//! so the revision is fresh; another device moving it in between is answered
//! by one more try.

use leptos::prelude::*;
use presenter_api::bible::sermons::{
    AddPassage, AddSermon, ListSermons, NewPassage, NewSermon, ReadSermon, Sermon, SermonPassage,
};
use presenter_core::words::short_date;
use presenter_core::BiblePresentationId;

use super::sermon_state::editor_for;
use super::sheet::Sheet;
use super::{nav, snapshot_translation, Study};
use crate::api::call::call;
use crate::api::ApiError;
use crate::components::icon::{self, icon};
use crate::state::read::NOT_READ;
use crate::state::sermon_edit::TextChange;
use crate::state::sermon_list::add_choices;
use crate::state::session;
use crate::state::study::{verse_reference, StudySheet, KEY_ACTIVE_SERMON};

pub(super) fn set_active(s: Study, id: Option<BiblePresentationId>) {
    match id {
        Some(id) => session::set_persistent(KEY_ACTIVE_SERMON, &id.to_string()),
        None => session::remove_persistent(KEY_ACTIVE_SERMON),
    }
    s.active_sermon.set(id);
}

/// Add `passage`: the sheet always asks which sermon (#936).
pub(super) fn add(s: Study, passage: SermonPassage) {
    if snapshot_translation(&passage.translation).is_none() {
        s.talk
            .bad("Z prekladu NLT sa do kázne pridať nedá — prepni preklad");
        return;
    }
    ask_where(s, passage);
}

/// "Do kázne" of a saved place (#1111): its folder comes back after the add,
/// still being edited, at this row.
pub(super) fn add_bookmark(s: Study, id: i64, passage: SermonPassage) {
    s.bookmark_from.set_value(Some(id));
    add(s, passage);
}

fn ask_where(s: Study, passage: SermonPassage) {
    s.pending_passage.set(Some(passage));
    let open = s.route.with_untracked(|route| route.sheet);
    // The cross-references and a bookmark folder come back after the add: a
    // preacher adds several places from them.
    if matches!(open, Some(StudySheet::CrossRefs | StudySheet::Bookmarks(_))) {
        s.add_return.set_value(open);
    } else if open != Some(StudySheet::AddToSermon) {
        s.add_return.set_value(None);
    }
    let route = nav::sheet_route(s, StudySheet::AddToSermon);
    if open.is_some() {
        nav::replace(s, route);
    } else {
        nav::open_sheet(s, route);
    }
}

/// "1 Samuelova 4:1-11 (SEB)": the passage as its translation names the book.
fn passage_label(s: Study, passage: &SermonPassage) -> String {
    let book = s
        .structures
        .with(|map| {
            map.get(&passage.translation)
                .and_then(|structure| structure.book(&passage.book_code))
                .map(|book| book.name.clone())
        })
        .unwrap_or_else(|| passage.book_code.clone());
    verse_reference(
        &book,
        passage.chapter,
        (passage.verse_start, passage.verse_end),
        &passage.translation,
    )
}

/// The sermon with the passage at its end, and the text it had before.
async fn add_with_retry(
    id: BiblePresentationId,
    passage: &SermonPassage,
) -> Result<(String, Sermon), ApiError> {
    let asked = |held: &Sermon| NewPassage {
        expected_revision: held.revision,
        passage: passage.clone(),
    };
    let before = call(ReadSermon, id, ()).await?;
    match call(AddPassage, id, asked(&before)).await {
        Err(err) if err.is_conflict() => {
            let fresh = call(ReadSermon, id, ()).await?;
            let answer = call(AddPassage, id, asked(&fresh)).await?;
            Ok((fresh.text, answer))
        }
        answer => Ok((before.text, answer?)),
    }
}

/// False while this passage is on its way: a double tap adds it once.
pub(super) fn begin_add(s: Study, passage: &SermonPassage) -> bool {
    if s.adding.with_value(|held| held.as_ref() == Some(passage)) {
        return false;
    }
    s.adding.set_value(Some(passage.clone()));
    true
}

async fn add_now(s: Study, id: BiblePresentationId, passage: SermonPassage) {
    match add_with_retry(id, &passage).await {
        Ok((before, sermon)) => {
            let message = format!("Pridané do kázne „{}“", sermon.title);
            let after = sermon.text.clone();
            // The sermon may be open beside the text, or with words not yet stored.
            let e = editor_for(s, id);
            e.apply(sermon);
            e.offer_undo(message, TextChange { before, after });
            let sheet = s.route.with_untracked(|route| route.sheet);
            if sheet == Some(StudySheet::AddToSermon) {
                match s.add_return.try_update_value(Option::take).flatten() {
                    Some(back) => {
                        if matches!(back, StudySheet::Bookmarks(_)) {
                            s.bookmark_back.set_value(s.bookmark_from.get_value());
                        }
                        nav::replace(s, nav::sheet_route(s, back));
                    }
                    None => nav::close_sheet(s),
                }
            }
        }
        // The sermon was deleted elsewhere: this device must choose again, and
        // the sheet reads the list again (`ask_where` sets the passage).
        Err(err) if err.is_not_found() => {
            set_active(s, None);
            s.talk.bad("Kázeň už neexistuje — vyber inú");
            ask_where(s, passage);
        }
        Err(err) => s.talk.failed("Do kázne sa to nepridalo", &err),
    }
}

fn add_to(s: Study, id: BiblePresentationId, passage: SermonPassage) {
    if begin_add(s, &passage) {
        leptos::task::spawn_local(async move {
            add_now(s, id, passage).await;
            s.adding.set_value(None);
        });
    }
}

#[component]
pub(super) fn AddToSermonSheet(s: Study) -> impl IntoView {
    let list = RwSignal::new(None);
    // Read again whenever the sheet asks anew (a sermon gone meanwhile); only
    // the newest answer lands.
    let ticket = StoredValue::new(0_u32);
    Effect::new(move |_| {
        s.pending_passage.track();
        let mine = ticket.get_value().wrapping_add(1);
        ticket.set_value(mine);
        leptos::task::spawn_local(async move {
            let answer = call(ListSermons, (), ()).await;
            if ticket.try_get_value() == Some(mine) {
                list.set(Some(answer.map_err(|err| err.told(NOT_READ))));
            }
        });
    });
    let choose = move |id: BiblePresentationId| {
        if let Some(passage) = s.pending_passage.get_untracked() {
            set_active(s, Some(id));
            add_to(s, id, passage);
        }
    };
    let on_new = move |_| {
        let Some(passage) = s.pending_passage.get_untracked() else {
            return;
        };
        if !begin_add(s, &passage) {
            return;
        }
        leptos::task::spawn_local(async move {
            let sermon = NewSermon {
                default_translation: snapshot_translation(&passage.translation).map(str::to_string),
                ..NewSermon::default()
            };
            match call(AddSermon, (), sermon).await {
                Ok(sermon) => {
                    set_active(s, Some(sermon.id));
                    add_now(s, sermon.id, passage).await;
                }
                Err(err) => s.talk.failed("Kázeň sa nepodarilo vytvoriť", &err),
            }
            s.adding.set_value(None);
        });
    };
    let passage = move || {
        s.pending_passage
            .with(|held| held.as_ref().map(|passage| passage_label(s, passage)))
            .unwrap_or_default()
    };
    let last = move |id: BiblePresentationId| s.active_sermon.get() == Some(id);
    view! {
        <Sheet s=s role="add-to-sermon" title=Signal::derive(|| "Pridať do kázne".to_string())>
            <p class="study-sheet__hint" data-role="add-to-sermon-passage">{passage}</p>
            {move || {
                list.get()
                    .map(|answer| match answer {
                        Ok(answer) => {
                            let choices = add_choices(&answer.sermons, answer.today);
                            let new_label = format!(
                                "Nová kázeň ({})",
                                short_date(answer.default_service_date),
                            );
                            view! {
                                <div class="study-list">
                                    <button
                                        type="button"
                                        class="ws-button ws-main"
                                        data-role="add-to-new-sermon"
                                        on:click=on_new
                                    >
                                        {icon(icon::PLUS)}
                                        <span>{new_label}</span>
                                    </button>
                                    {choices
                                        .into_iter()
                                        .map(|sermon| {
                                            let id = sermon.id;
                                            let detail = if last(id) {
                                                format!("{} · naposledy", short_date(sermon.service_date))
                                            } else {
                                                short_date(sermon.service_date)
                                            };
                                            view! {
                                                <button
                                                    type="button"
                                                    class="ws-row study-row"
                                                    data-role="add-to-sermon-row"
                                                    data-sermon-id=id.to_string()
                                                    on:click=move |_| choose(id)
                                                >
                                                    <span>{sermon.title.clone()}</span>
                                                    <span>{detail}</span>
                                                </button>
                                            }
                                        })
                                        .collect_view()}
                                </div>
                            }
                                .into_any()
                        }
                        Err(message) => {
                            view! {
                                <p class="study-empty" data-role="add-to-sermon-error" role="alert">
                                    {message}
                                </p>
                            }
                                .into_any()
                        }
                    })
            }}
        </Sheet>
    }
}
