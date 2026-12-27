//! One sermon item (#1111): to read, the place small over its text, a tap opens
//! the Bible there; in the edit mode the text field a bookmark has
//! (`place_text.rs`) with the item's translation under it.

use leptos::prelude::*;
use presenter_api::bible::sermons::{EditItem as SaveItem, ItemEdit, SermonItem};
use presenter_core::bible::sermon::translation_short_code;
use uuid::Uuid;

use super::place_text::{shown_text, EditPlace, EditRoles, EditedPlace, PlaceEdit};
use super::scroll::ScrollPlan;
use super::sermon_editor::{delete_item, end_text_undo, extend_item, save_now, write, Editor};
use super::{nav, Undo};
use crate::api::call::call;
use crate::state::sermon_edit::ItemDraft;
use crate::state::study::StudyRoute;

const CHANGED: &str = "Položka sa medzitým zmenila — skús znova";
/// Asked before the preacher's own text goes with the text it was made from.
const TEXT_GOES: &str = "Tvoj upravený text tejto pasáže sa zruší. Pokračovať?";

const ROLES: EditRoles = EditRoles {
    field: "sermon-text-edit",
    original: "sermon-original",
    delete: "sermon-item-delete",
    before: "sermon-verse-before",
    after: "sermon-verse-after",
};

/// The preacher's text goes only with his yes.
fn text_may_go(e: Editor, id: Uuid) -> bool {
    let edited = e
        .drafts
        .with_untracked(|drafts| drafts.get(&id).is_some_and(|draft| draft.edited.is_some()));
    !edited
        || crate::utils::window::window()
            .confirm_with_message(TEXT_GOES)
            .unwrap_or(false)
}

fn change_translation(e: Editor, id: Uuid, select: web_sys::HtmlSelectElement) {
    let code = select.value();
    let Some(item) = e.item(id) else {
        return;
    };
    if item.translation == code {
        return;
    }
    if text_may_go(e, id) {
        end_text_undo(e, id);
        write(e, CHANGED, move |sermon, expected_revision| {
            let edit = ItemEdit {
                expected_revision,
                translation: Some(code),
                refresh_source: false,
            };
            call(SaveItem, (sermon, id), edit)
        });
    } else {
        select.set_value(&item.translation);
    }
}

fn refresh(e: Editor, id: Uuid) {
    if text_may_go(e, id) {
        end_text_undo(e, id);
        write(e, CHANGED, move |sermon, expected_revision| {
            let edit = ItemEdit {
                expected_revision,
                translation: None,
                refresh_source: true,
            };
            call(SaveItem, (sermon, id), edit)
        });
    }
}

/// What the item shows, one memo each: a save wakes only what changed.
#[derive(Clone, Copy)]
struct Shown {
    item: Memo<Option<SermonItem>>,
    draft: Memo<Option<ItemDraft>>,
    /// `Hebrejom 11:1a (SEB)`, as the slides name it.
    label: Memo<String>,
}

impl Shown {
    fn new(e: Editor, id: Uuid) -> Self {
        let item = Memo::new(move |_| {
            e.detail.with(|detail| {
                detail
                    .as_ref()?
                    .items
                    .iter()
                    .find(|item| item.id == id)
                    .cloned()
            })
        });
        let draft = Memo::new(move |_| e.drafts.with(|drafts| drafts.get(&id).cloned()));
        let label = Memo::new(move |_| {
            item.with(|item| {
                let item = item.as_ref()?;
                draft.with(|draft| {
                    let draft = draft.as_ref()?;
                    Some(draft.label(&item.book, item.chapter, &item.translation))
                })
            })
            .unwrap_or_default()
        });
        Self { item, draft, label }
    }

    fn translation(self) -> Memo<String> {
        let item = self.item;
        Memo::new(move |_| {
            item.with(|item| item.as_ref().map(|item| item.translation.clone()))
                .unwrap_or_default()
        })
    }

    /// The label without the translation, which stands small after it.
    fn place(self) -> Memo<String> {
        let label = self.label;
        Memo::new(move |_| {
            label.with(|label| {
                label
                    .rsplit_once(" (")
                    .map_or(label.as_str(), |(place, _)| place)
                    .to_string()
            })
        })
    }

    fn tag(self) -> Memo<String> {
        let translation = self.translation();
        Memo::new(move |_| translation.with(|code| translation_short_code(code)))
    }
}

/// To read: a tap opens the Bible at the place.
#[component]
fn ReadItem(e: Editor, shown: Shown) -> impl IntoView {
    let (place, tag) = (shown.place(), shown.tag());
    let on_open = move |_| {
        if let Some(item) = shown.item.get_untracked() {
            let route = StudyRoute::reader(&item.translation, &item.book_code, item.chapter)
                .with_verses(Some((item.verse_start, item.verse_end)));
            nav::go(e.s, route, ScrollPlan::Verse(item.verse_start));
        }
    };
    let text = move || {
        shown.draft.try_with(|draft| {
            draft
                .as_ref()
                .map(|draft| shown_text(&draft.shown(), draft.verses()))
        })
    };
    let empty = Memo::new(move |_| {
        shown
            .draft
            .with(|draft| draft.as_ref().is_some_and(ItemDraft::is_empty))
    });
    view! {
        <button type="button" class="saved-place__open" data-role="sermon-item-open" on:click=on_open>
            <span class="saved-place__place">
                <span class="saved-place__label">{move || place.try_get()}</span>
                <span class="saved-place__tag">{move || tag.try_get()}</span>
            </span>
            <span class="saved-place__text" data-role="sermon-item-text">{text}</span>
            {move || {
                empty
                    .try_get()
                    .unwrap_or(false)
                    .then(|| {
                        view! {
                            <span class="sermon-item__warning" data-role="sermon-item-empty">
                                "Text je prázdny, na stene sa nezobrazí"
                            </span>
                        }
                    })
            }}
        </button>
    }
}

/// The item's translation, and "Obnoviť text" when the Bible's text changed.
#[component]
fn ItemSource(e: Editor, id: Uuid, shown: Shown) -> impl IntoView {
    let translation = shown.translation();
    let changed = Memo::new(move |_| {
        shown
            .item
            .with(|item| item.as_ref().is_some_and(|item| item.source_changed))
    });
    let options = Memo::new(move |_| {
        let held = translation.get();
        e.s.translations.with(|all| {
            all.iter()
                .filter(|t| t.code != crate::pages::study::REMOTE_TRANSLATION)
                .map(|t| (t.code.clone(), t.name.clone(), t.code == held))
                .collect::<Vec<_>>()
        })
    });
    let select = NodeRef::<leptos::html::Select>::new();
    // A refused change leaves the memo as it was: the list goes back by hand.
    Effect::new(move |_| {
        e.detail.track();
        if let (Some(select), Some(held)) = (select.get(), translation.try_get_untracked()) {
            select.set_value(&held);
        }
    });
    view! {
        <select
            class="sermon-item__translation"
            data-role="sermon-item-translation"
            aria-label="Preklad pasáže"
            node_ref=select
            on:change=move |ev| {
                change_translation(e, id, event_target::<web_sys::HtmlSelectElement>(&ev));
            }
        >
            {move || {
                options
                    .try_get()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(code, name, held)| {
                        view! {
                            <option value=code prop:selected=held>
                                {name}
                            </option>
                        }
                    })
                    .collect_view()
            }}
        </select>
        {move || {
            changed
                .try_get()
                .unwrap_or(false)
                .then(|| {
                    view! {
                        <button
                            type="button"
                            class="saved-place__link"
                            data-role="sermon-item-refresh"
                            on:click=move |_| refresh(e, id)
                        >
                            "Obnoviť text"
                        </button>
                    }
                })
        }}
    }
}

#[component]
fn EditItem(e: Editor, id: Uuid, shown: Shown) -> impl IntoView {
    let place = EditedPlace {
        label: shown.place(),
        tag: shown.tag(),
        text: Memo::new(move |_| {
            shown
                .draft
                .with(|draft| draft.as_ref().map(ItemDraft::shown))
                .unwrap_or_default()
        }),
        rewritten: Memo::new(move |_| {
            shown
                .draft
                .with(|draft| draft.as_ref().is_some_and(|draft| draft.edited.is_some()))
        }),
        around: Memo::new(move |_| {
            shown
                .item
                .with(|item| {
                    item.as_ref()
                        .map(|item| (item.verse_before, item.verse_after))
                })
                .unwrap_or_default()
        }),
        busy: RwSignal::new(false),
    };
    let act = move |edit| match edit {
        PlaceEdit::Typed(typed) => e.edit(id, |draft| draft.type_text(&typed)),
        PlaceEdit::Original => {
            let mine = shown
                .draft
                .with_untracked(|draft| draft.as_ref().and_then(|draft| draft.edited.clone()));
            if let Some(text) = mine {
                e.edit(id, |draft| draft.set(None));
                e.s.tell_undo(
                    "Vrátený pôvodný text".to_string(),
                    Undo::SermonText {
                        sermon: e.id(),
                        item: id,
                        text,
                    },
                );
            }
        }
        PlaceEdit::Delete => {
            if let Some(item) = e.item(id) {
                delete_item(e, item);
            }
        }
        PlaceEdit::Grow(side) => extend_item(e, id, side, place.busy),
    };
    view! {
        <EditPlace
            roles=ROLES
            place=place
            act=Callback::new(act)
            left=move || save_now(e)
            more=move || view! { <ItemSource e=e id=id shown=shown /> }
        />
    }
}

#[component]
pub(super) fn SermonItemCard(e: Editor, id: Uuid) -> impl IntoView {
    let shown = Shown::new(e, id);
    let translation = shown.translation();
    view! {
        <article
            class="sermon-item"
            data-role="sermon-item"
            data-item-id=id.to_string()
            data-label=move || shown.label.try_get()
            data-translation=move || translation.try_get()
        >
            {move || {
                if e.editing.get() {
                    view! { <EditItem e=e id=id shown=shown /> }.into_any()
                } else {
                    view! { <ReadItem e=e shown=shown /> }.into_any()
                }
            }}
        </article>
    }
}
