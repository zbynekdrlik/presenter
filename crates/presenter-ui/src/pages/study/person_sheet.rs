//! The sheet of a person of the Bible (#1102, owner-approved mockup
//! `docs/mockups/study-people-v1.html`): a name tapped in the text opens the
//! years, the family tree, a short AI text made at the first opening and
//! stored, and every verse naming the person by book. A tap on a relative
//! opens their sheet, Back returns; ✕ leaves them all.
//! URL `s=osoba-david-rut-4-17`.

use leptos::prelude::*;
use presenter_api::study::sheets::{Person, ReadPerson, Reader};
use presenter_api::study::stories::{ReadPersonStory, StartPersonStory, StoryAsk, StoryState};
use presenter_core::bible::place_story::PersonStory;
use presenter_core::bible::text_refs::TextLink;
use wasm_bindgen::JsCast;

use super::person_tree::{tree_view, TreeActions};
use super::place_article::paragraphs;
use super::sheet::Sheet;
use super::sheet_left::{self, open_verse};
use super::sheet_story::{follow, stored_line, Ask, Held};
use super::verses_by_book::{books_view, reader_translation, Opened};
use super::{nav, place_sheet, study_error, Study};
use crate::api::call::call;
use crate::api::sermons::is_not_found;
use crate::state::study::StudySheet;
use crate::state::study_people::{years_words, TableId};

const PERSON: &str = "[data-role=\"bible-person\"]";

#[derive(Debug, Clone, PartialEq)]
enum Loaded {
    Loading,
    Ready(Box<Person>),
    Missing,
    Failed(String),
}

impl Loaded {
    fn marker(&self) -> &'static str {
        match self {
            Self::Loading => "loading",
            Self::Ready(_) => "ready",
            Self::Missing => "missing",
            Self::Failed(_) => "error",
        }
    }
}

/// The person an event landed on.
pub(super) fn tapped_person(ev: &web_sys::Event) -> Option<TableId> {
    let target = ev.target()?.dyn_into::<web_sys::Element>().ok()?;
    let person = target.closest(PERSON).ok()??;
    TableId::parse(&person.get_attribute("data-person")?)
}

/// A tap on a person's name in the text.
pub(super) fn open(s: Study, id: TableId) {
    place_sheet::open_tapped(s, StudySheet::Person(id));
}

/// The person sheet open on the route, for the marks' highlight.
pub(super) fn open_person(s: Study) -> Memo<Option<TableId>> {
    Memo::new(move |_| {
        s.route.with(|route| match route.sheet {
            Some(StudySheet::Person(id)) => Some(id),
            _ => None,
        })
    })
}

/// The first lines: when, and who it was.
fn who_view(person: &Person) -> AnyView {
    let when = match &person.years {
        Some(years) => {
            view! { {years_words(years, person.sex)} " " <b>{years.label.clone()}</b> }.into_any()
        }
        None => "Rok nie je známy".into_any(),
    };
    let names = (!person.other_names.is_empty())
        .then(|| format!("iné meno: {}", person.other_names.join(", ")));
    let facts: Vec<String> = [person.role.clone(), person.tribe.clone(), names]
        .into_iter()
        .flatten()
        .collect();
    view! {
        <p class="study-place__when" data-role="person-when">{when}</p>
        {(!facts.is_empty()).then(|| view! {
            <p class="study-place__kind" data-role="person-facts">{facts.join(" · ")}</p>
        })}
    }
    .into_any()
}

fn story_view(story: Held<PersonStory>, ask: Callback<Ask>, open: Callback<TextLink>) -> AnyView {
    let making = || {
        view! {
            <div class="study-place__gathering" data-role="person-story-loading">
                <p class="study-place__busy">
                    <span class="study-place__spin"></span>"Pripravujem text o osobe\u{2026}"
                </p>
                <div class="study-place__skeleton" style="width:92%"></div>
                <div class="study-place__skeleton" style="width:70%"></div>
            </div>
        }
    };
    let failed = move |message: String| {
        view! {
            <div class="study-error" data-role="person-story-error" role="alert">
                <p>{message}</p>
                <button
                    type="button"
                    class="study-button"
                    data-role="person-story-retry"
                    on:click=move |_| ask.run(Ask::Retry)
                >
                    "Skúsiť znova"
                </button>
            </div>
        }
    };
    let body = move || {
        story.with(|held| match held {
            None => making().into_any(),
            Some(Err(message)) => failed(message.clone()).into_any(),
            Some(Ok(view)) => match &view.body {
                Some(told) => {
                    let links = view.links.as_ref().and_then(|links| links.sections.first());
                    let links = links.cloned().unwrap_or_default();
                    let running = view.running();
                    let warning = view.error.clone().filter(|_| !running).map(|reason| {
                        view! {
                            <p class="study-place__warning" data-role="person-story-warning">
                                {reason}
                            </p>
                        }
                    });
                    view! {
                        {paragraphs(&told.text, &links, open)}
                        {warning}
                        <div class="study-place__stored">
                            <span data-role="person-story-note">
                                "\u{2726} Pripravila AI · môže obsahovať chyby"
                                {stored_line(view).map(|line| format!(" · {line}"))}
                            </span>
                            <button
                                type="button"
                                class="study-button study-person__update"
                                data-role="person-story-update"
                                aria-label="Vytvoriť text znova"
                                disabled=running
                                on:click=move |_| ask.run(Ask::Update)
                            >
                                "\u{21bb}"
                            </button>
                        </div>
                    }
                    .into_any()
                }
                None if view.state == StoryState::Off => view! {
                    <p class="study-sheet__hint" data-role="person-story-off">
                        "AI tu nie je zapnutá — zobrazujem rodokmeň a verše."
                    </p>
                }
                .into_any(),
                None if view.running() => making().into_any(),
                None => failed(view.error.clone().unwrap_or_default()).into_any(),
            },
        })
    };
    view! {
        <section class="study-place__section study-place__article" data-role="person-story">
            <h3 class="study-place__label">"O osobe"</h3>
            {body}
        </section>
    }
    .into_any()
}

fn detail_view(s: Study, id: TableId, person: &Person) -> AnyView {
    let opened = Opened::new();
    let story: Held<PersonStory> = RwSignal::new(None);
    let ask = Callback::new(move |ask: Ask| {
        let translation = reader_translation(s);
        leptos::task::spawn_local(async move {
            let (person, reader) = (id.as_str().to_string(), translation);
            let read = || call(ReadPersonStory, person.clone(), Reader::of(&reader));
            let start = |update| {
                let translation = Some(reader.clone());
                let ask = StoryAsk {
                    translation,
                    update,
                };
                call(StartPersonStory, person.clone(), ask)
            };
            follow(story, read, start, ask).await;
        });
    });
    let total = person.verses.len();
    // Somebody known by a relative only has no verse and no text.
    let named = total > 0;
    if named {
        ask.run(Ask::Open);
    }
    if let Some(left) = sheet_left::restore(s, move || !named || story.with(Option::is_some)) {
        opened.restore(left);
    }
    let open_ref = Callback::new(move |link: TextLink| {
        let last = link.verse_end.unwrap_or(link.verse);
        let at = (link.chapter, link.verse, last);
        open_verse(s, opened.left(), &link.book_code, at);
    });
    let open_relative = Callback::new(move |other: String| {
        if let Some(other) = TableId::parse(&other) {
            nav::go_to_person(s, other, opened.left());
        }
    });
    let actions = TreeActions {
        open: open_relative,
        unfolded: Callback::new(move |key: String| opened.has(&key)),
        toggle: Callback::new(move |key: String| opened.toggle(key)),
    };
    let books = books_view(s, &person.verses, opened, "person");
    let descendant = person.family.descendant.clone().map(|jesus| {
        view! {
            <section class="study-place__section">
                <h3 class="study-place__label">"Známy potomok"</h3>
                <div class="study-tree__chips">
                    <button
                        type="button"
                        class="study-tree__chip"
                        data-role="person-descendant"
                        on:click=move |_| open_relative.run(jesus.id.clone())
                    >
                        {format!("{} \u{2192}", jesus.name)}
                    </button>
                </div>
            </section>
        }
    });
    view! {
        {who_view(person)}
        {tree_view(person, actions)}
        {named.then(|| view! {
            {story_view(story, ask, open_ref)}
            <section class="study-place__section" data-role="person-verses">
                <h3 class="study-place__label">{format!("V Biblii · {total}\u{d7}")}</h3>
                {books}
            </section>
        })}
        {descendant}
        <p class="study-place__source" data-role="person-source">
            {format!("Rodokmeň a verše: {}", person.source)}
        </p>
    }
    .into_any()
}

#[component]
pub(super) fn PersonSheet(s: Study, id: TableId) -> impl IntoView {
    let loaded = RwSignal::new(Loaded::Loading);
    // The verses come numbered as the translation being read does.
    let translation = Memo::new(move |_| {
        s.route
            .with(|route| route.translation.clone())
            .unwrap_or_default()
    });
    Effect::new(move |_| {
        s.retry.track();
        let asked = translation.get();
        loaded.set(Loaded::Loading);
        leptos::task::spawn_local(async move {
            let answer = match call(ReadPerson, id.as_str().to_string(), Reader::of(&asked)).await {
                Ok(person) => Loaded::Ready(Box::new(person)),
                Err(err) if is_not_found(&err) => Loaded::Missing,
                Err(err) => Loaded::Failed(study_error(&err)),
            };
            // The sheet may be gone, or another translation read by now.
            if translation.try_get_untracked().as_deref() == Some(asked.as_str()) {
                let _ = loaded.try_set(answer);
            }
        });
    });
    let title = Signal::derive(move || {
        loaded.with(|held| match held {
            Loaded::Ready(person) => person.name.clone(),
            _ => "Osoba".to_string(),
        })
    });
    let state = Signal::derive(move || loaded.with(Loaded::marker));
    let body = move || {
        loaded.with(|held| match held {
            Loaded::Loading => view! {
                <p class="study-sheet__hint" data-role="person-loading">"Načítava sa\u{2026}"</p>
            }
            .into_any(),
            Loaded::Missing => view! {
                <p class="study-sheet__hint" data-role="person-missing">"Táto osoba sa nenašla."</p>
            }
            .into_any(),
            Loaded::Failed(message) => view! {
                <div class="study-error" data-role="person-error" role="alert">
                    <p>{message.clone()}</p>
                    <button
                        type="button"
                        class="study-button"
                        data-role="study-retry"
                        on:click=move |_| s.retry.update(|n| *n = n.wrapping_add(1))
                    >
                        "Skúsiť znova"
                    </button>
                </div>
            }
            .into_any(),
            Loaded::Ready(person) => detail_view(s, id, person),
        })
    };
    view! {
        <Sheet s=s role="person-sheet" title=title modal=true state=state>
            <div class="study-place" data-person=id.as_str().to_string()>{body}</div>
        </Sheet>
    }
}
