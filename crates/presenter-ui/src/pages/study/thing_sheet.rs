//! The sheet of a thing (#1129, owner 25.12.2026): a cedar, bronze or a lion
//! tapped in the text opens what it is, an AI article made at the first tap and
//! stored, photos, videos and every verse naming it by book. The parts are the
//! place sheet's. URL `s=vec-cedar`.

use leptos::prelude::*;
use presenter_api::study::sheets::{ReadThing, Reader, Thing};
use presenter_api::study::stories::StoryState;
use presenter_core::bible::place_story::PlaceArticle;
use presenter_core::bible::text_refs::TextLink;
use wasm_bindgen::JsCast;

use super::photo_viewer::PhotoStrip;
use super::place_article::{ArticleState, ArticleWords, PlaceArticleView, PlaceVideos};
use super::place_texts::slovak_texts;
use super::sheet::Sheet;
use super::sheet_left::{self, open_verse};
use super::sheet_story::{follow, stored_line, Ask, Held};
use super::subject::Subject;
use super::verses_by_book::{books_view, reader_translation, Opened};
use super::{place_sheet, study_error, Study};
use crate::api::call::call;
use crate::components::icon::{self, icon};
use crate::state::study::StudySheet;
use crate::state::study_people::TableId;

const THING: &str = "[data-role=\"bible-thing\"]";

const WORDS: ArticleWords = ArticleWords {
    label: "Informácie",
    gathering: "Zbieram informácie, fotky a videá\u{2026}",
    off: "AI tu nie je zapnutá — zobrazujem len verše.",
};

#[derive(Debug, Clone, PartialEq)]
enum Loaded {
    Loading,
    Ready(Thing),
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

/// The thing an event landed on.
pub(super) fn tapped_thing(ev: &web_sys::Event) -> Option<TableId> {
    let target = ev.target()?.dyn_into::<web_sys::Element>().ok()?;
    let thing = target.closest(THING).ok()??;
    TableId::parse(&thing.get_attribute("data-thing")?)
}

/// A tap on a thing's word in the text.
pub(super) fn open(s: Study, id: TableId) {
    place_sheet::open_tapped(s, StudySheet::Thing(id));
}

/// The thing sheet open on the route, for the marks' highlight.
pub(super) fn open_thing(s: Study) -> Memo<Option<TableId>> {
    Memo::new(move |_| {
        s.route.with(|route| match route.sheet {
            Some(StudySheet::Thing(id)) => Some(id),
            _ => None,
        })
    })
}

/// "kov · v Biblii aj meď · spomína sa v 143 veršoch".
fn kind_line(thing: &Thing) -> String {
    let also = (!thing.also.is_empty()).then(|| format!("v Biblii aj {}", thing.also.join(", ")));
    let verses = match thing.verses.len() {
        1 => "spomína sa v 1 verši".to_string(),
        n => format!("spomína sa v {n} veršoch"),
    };
    let parts = [Some(thing.kind_label.clone()), also, Some(verses)];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

fn detail_view(s: Study, id: TableId, thing: &Thing) -> AnyView {
    let opened = Opened::new();
    let article: Held<PlaceArticle> = RwSignal::new(None);
    let ask = Callback::new(move |ask: Ask| {
        let (subject, reader) = (
            Subject::Thing(id.as_str().to_string()),
            reader_translation(s),
        );
        leptos::task::spawn_local(async move {
            let read = || subject.read_article(&reader);
            let start = |update| subject.start_article(&reader, update);
            follow(article, read, start, ask).await;
        });
    });
    ask.run(Ask::Open);
    if let Some(left) = sheet_left::restore(s, move || article.with(Option::is_some)) {
        opened.restore(left);
    }
    let open_ref = Callback::new(move |link: TextLink| {
        let last = link.verse_end.unwrap_or(link.verse);
        let at = (link.chapter, link.verse, last);
        open_verse(s, opened.left(), &link.book_code, at);
    });
    let state = ArticleState::of(article);
    // Memos: a poll bringing the same photos and videos rebuilds nothing.
    let photos = Memo::new(move |_| {
        state.with(|held| held.article().map(|a| a.photos.clone()).unwrap_or_default())
    });
    let videos = Memo::new(move |_| {
        state.with(|held| held.article().map(|a| a.videos.clone()).unwrap_or_default())
    });
    let texts = slovak_texts(Subject::Thing(id.as_str().to_string()), article);
    let updating = move || article.with(|held| matches!(held, Some(Ok(view)) if view.updating));
    let fixed = move || {
        article.with(|held| match held {
            None => true,
            Some(Ok(view)) => view.running() || view.state == StoryState::Off,
            Some(Err(_)) => false,
        })
    };
    let stored = move || {
        article.with(|held| match held {
            Some(Ok(view)) => stored_line(view),
            _ => None,
        })
    };
    view! {
        <p class="study-place__kind" data-role="thing-kind">{kind_line(thing)}</p>
        <Show when=updating>
            <p class="study-place__updating" data-role="thing-updating">
                <span class="study-place__spin"></span>"Aktualizujem\u{2026} zatiaľ vidíš uložený stav"
            </p>
        </Show>
        <PhotoStrip photos=photos texts=texts />
        <PlaceArticleView
            words=WORDS
            state=state
            retry=Callback::new(move |()| ask.run(Ask::Retry))
            open=open_ref
            added=|| ()
        />
        <PlaceVideos videos=videos texts=texts />
        <section class="study-place__section" data-role="thing-verses">
            <h3 class="study-place__label">{format!("V Biblii · {}\u{d7}", thing.verses.len())}</h3>
            {books_view(s, &thing.verses, opened, "thing")}
        </section>
        <footer class="study-place__foot">
            <div class="study-place__stored">
                <span data-role="thing-stored">{stored}</span>
                <button
                    type="button"
                    class="ws-button"
                    data-role="thing-update"
                    disabled=fixed
                    on:click=move |_| ask.run(Ask::Update)
                >
                    {icon(icon::AGAIN)}
                    <span>"Aktualizovať"</span>
                </button>
            </div>
            <Show when=move || !photos.with(Vec::is_empty)>
                <p class="study-place__source" data-role="thing-source">
                    "Fotky: Wikimedia Commons (autori pri fotke)"
                </p>
            </Show>
            <Show when=move || texts.any()>
                <p class="study-place__source" data-role="thing-texts-note">
                    "Popisy fotiek a názvy videí do slovenčiny preložila AI"
                </p>
            </Show>
        </footer>
    }
    .into_any()
}

#[component]
pub(super) fn ThingSheet(s: Study, id: TableId) -> impl IntoView {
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
            let answer = match call(ReadThing, id.as_str().to_string(), Reader::of(&asked)).await {
                Ok(thing) => Loaded::Ready(thing),
                Err(err) if err.is_not_found() => Loaded::Missing,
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
            Loaded::Ready(thing) => thing.name.clone(),
            _ => "Informácie".to_string(),
        })
    });
    let state = Signal::derive(move || loaded.with(Loaded::marker));
    let body = move || {
        loaded.with(|held| match held {
            Loaded::Loading => view! {
                <p class="study-sheet__hint" data-role="thing-loading">"Načítava sa\u{2026}"</p>
            }
            .into_any(),
            Loaded::Missing => view! {
                <p class="study-sheet__hint" data-role="thing-missing">"Toto heslo sa nenašlo."</p>
            }
            .into_any(),
            Loaded::Failed(message) => view! {
                <div class="study-error" data-role="thing-error" role="alert">
                    <p>{message.clone()}</p>
                    <button
                        type="button"
                        class="ws-button"
                        data-role="study-retry"
                        on:click=move |_| s.retry.update(|n| *n = n.wrapping_add(1))
                    >
                        "Skúsiť znova"
                    </button>
                </div>
            }
            .into_any(),
            Loaded::Ready(thing) => detail_view(s, id, thing),
        })
    };
    view! {
        <Sheet s=s role="thing-sheet" title=title modal=true state=state>
            <div class="study-place" data-thing=id.as_str().to_string()>{body}</div>
        </Sheet>
    }
}
