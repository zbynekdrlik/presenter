//! The Bible place sheet, v2 (#1089, owner-approved mockup
//! `docs/mockups/study-places-v2.html`): a place name tapped in the text opens
//! its era map (the AI's scene of the chapter being read: kingdoms and peoples
//! around, the chapter's journey), its photos in an in-app viewer, an AI
//! article gathered with web search (sections, dated news, sources), videos
//! that play inside the app, and the other verses naming it. The AI parts are
//! made at the FIRST tap (the sheet starts them when the server has none),
//! stored, served from storage afterwards, and remade on "Aktualizovať".
//! URL `s=miesto-a0a52ec`, so Back closes it and a link opens it again.

use leptos::prelude::*;
use presenter_api::study::sheets::{Place, ReadPlace, Reader};
use presenter_api::study::stories::{
    ReadScene, SceneAsk, SceneStart, StartScene, Story, StoryState,
};
use presenter_core::bible::chronology::{chapter_years, span, years_label};
use presenter_core::bible::place_story::{ArticlePhoto, PlaceArticle, PlaceScene};
use presenter_core::bible::text_refs::TextLink;
use wasm_bindgen::JsCast;

use super::era_map::{EraMap, EraPlace};
use super::photo_viewer::PhotoStrip;
use super::place_article::{ArticleState, ArticleWords, PlaceArticleView, PlaceVideos};
use super::place_questions::{added_view, PlaceQuestions, Questions};
use super::place_texts::{slovak_texts, SlovakTexts};
use super::sheet::Sheet;
use super::sheet_left::{self, chapter_label, open_verse, verse_label, SheetLeft};
use super::sheet_story::{follow, stored_line, Ask, Held};
use super::subject::Subject;
use super::{nav, reader, study_error, Study};
use crate::api::call::call;
use crate::components::icon::{self, icon};
use crate::state::study::{place_id, place_number, StudySheet};
use crate::state::study_place_story::area_colour;
use crate::state::study_places::{
    hidden_place_verses, place_subtitle, place_verse_spot, FIRST_PLACE_VERSES,
};

const PLACE: &str = "[data-role=\"bible-place\"]";

const WORDS: ArticleWords = ArticleWords {
    label: "O mieste",
    gathering: "Zbieram informácie o mieste\u{2026}",
    off: "AI tu nie je zapnutá — zobrazujem len mapu, fotky a verše.",
};

#[derive(Debug, Clone, PartialEq)]
enum Loaded {
    Loading,
    Ready(Box<Place>),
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

/// The place an event landed on.
pub(super) fn tapped_place(ev: &web_sys::Event) -> Option<u32> {
    let target = ev.target()?.dyn_into::<web_sys::Element>().ok()?;
    let place = target.closest(PLACE).ok()??;
    place_number(&place.get_attribute("data-place")?)
}

/// A tap on a place name.
pub(super) fn open(s: Study, number: u32) {
    open_tapped(s, StudySheet::Place(number));
}

/// The sheet of a name tapped in the text. The sheet in the way goes, or Back
/// would land on it.
pub(super) fn open_tapped(s: Study, sheet: StudySheet) {
    let reading = untrack(|| s.place().is_some());
    if reading && !reader::chapter_settled_untracked(s) {
        return;
    }
    let route = s.route.get_untracked();
    let next = route.clone().with_sheet(Some(sheet));
    if route.sheet.is_some() {
        nav::replace(s, next.with_verses(None));
    } else {
        nav::open_sheet(s, next);
    }
}

/// The place sheet open on the route, for the marks' highlight.
pub(super) fn open_place(s: Study) -> Memo<Option<u32>> {
    Memo::new(move |_| {
        s.route.with(|route| match route.sheet {
            Some(StudySheet::Place(number)) => Some(number),
            _ => None,
        })
    })
}

/// Under this key `opened` says that all the verses were shown.
const ALL_VERSES: &str = "verses";

/// The parts of the open sheet that Back must bring back.
#[derive(Clone, Copy)]
struct SheetParts {
    everything: RwSignal<bool>,
    questions: Questions,
}

impl SheetParts {
    fn left(self) -> SheetLeft {
        let mut left = SheetLeft::here();
        if self.everything.get_untracked() {
            left.opened.insert(ALL_VERSES.to_string());
        }
        left.questions = self.questions.left();
        left
    }

    fn restore(self, s: Study, settled: impl Fn() -> bool + 'static) {
        if let Some(left) = sheet_left::restore(s, settled) {
            self.everything.set(left.opened.contains(ALL_VERSES));
            self.questions.restore(left.questions);
        }
    }
}

/// The first lines: about which year the chapter being read happens, and from
/// when to when the Bible names the place (#1100). Our own table, so at once.
fn when_view(s: Study, detail: &Place) -> impl IntoView {
    // Its own closure: the books' names may come after the place, and must not
    // rebuild the whole sheet (its map and stories).
    let chapter = move || {
        reading(s).map(|(book, chapter, translation)| {
            let label = chapter_label(s, &translation, &book, chapter);
            let years = chapter_years(&book, chapter)
                .map_or_else(|| "rok nie je známy".to_string(), years_label);
            view! {
                <p class="study-place__when" data-role="place-when">
                    "Čítaš " {label} " · " <b>{years}</b>
                </p>
            }
        })
    };
    let undated = detail
        .verses
        .iter()
        .any(|verse| chapter_years(&verse.book_code, verse.chapter).is_none());
    let verses = detail.verses.iter();
    let mentioned = span(verses.map(|verse| (verse.book_code.as_str(), verse.chapter)));
    let mentioned = mentioned.map(|years| {
        view! {
            <p class="study-place__kind" data-role="place-mentioned">
                {format!("Miesto sa v Biblii spomína {}", years_label(years))}
                {undated.then_some(" · niektoré zmienky rok nemajú")}
            </p>
        }
    });
    view! { {chapter} {mentioned} }
}

fn verses_view(s: Study, detail: &Place, parts: SheetParts) -> impl IntoView {
    let everything = parts.everything;
    let translation = s
        .route
        .with(|route| route.translation.clone())
        .unwrap_or_default();
    let total = detail.verses.len();
    let verses = detail.verses.clone();
    move || {
        let shown = if everything.get() {
            total
        } else {
            FIRST_PLACE_VERSES
        };
        let hidden = hidden_place_verses(total, shown);
        let chips = verses
            .iter()
            .take(shown)
            .map(|verse| {
                let (book, at) = (verse.book_code.clone(), place_verse_spot(verse));
                let label = verse_label(s, &translation, &book, at);
                view! {
                    <button
                        type="button"
                        class="ws-button"
                        data-role="place-verse"
                        on:click=move |_| open_verse(s, parts.left(), &book, at)
                    >
                        {label}
                    </button>
                }
            })
            .collect_view();
        let more = (hidden > 0).then(|| {
            view! {
                <button
                    type="button"
                    class="ws-button"
                    data-role="place-verses-more"
                    on:click=move |_| everything.set(true)
                >
                    {format!("+ {hidden}")}
                </button>
            }
        });
        view! { {chips} {more} }
    }
}

/// The reader's chapter (book, chapter, translation) the scene belongs to.
fn reading(s: Study) -> Option<(String, u16, String)> {
    s.place()
        .map(|place| (place.book, place.chapter, place.translation))
}

/// Ask for both stories of the sheet.
fn gather(s: Study, id: &str, article: Held<PlaceArticle>, scene: Held<PlaceScene>, ask: Ask) {
    let place = Subject::Place(id.to_string());
    let reader = s
        .route
        .with_untracked(|route| route.translation.clone())
        .unwrap_or_default();
    leptos::task::spawn_local(async move {
        let read = || place.read_article(&reader);
        let start = |update| place.start_article(&reader, update);
        follow(article, read, start, ask).await;
    });
    let Some((book, chapter, translation)) = untrack(|| reading(s)) else {
        // Opened away from the reader (compare, a link): no chapter, so no
        // era scene; the map shows the place alone.
        let _ = scene.try_set(Some(Ok(Story::unwritten(StoryState::Off))));
        return;
    };
    let place = id.to_string();
    leptos::task::spawn_local(async move {
        let ask_for = SceneAsk {
            book,
            chapter,
            translation: Some(translation),
        };
        let read = || call(ReadScene, place.clone(), ask_for.clone());
        let start = |update| {
            let scene = ask_for.clone();
            call(StartScene, place.clone(), SceneStart { scene, update })
        };
        follow(scene, read, start, ask).await;
    });
}

fn table_photos(detail: &Place) -> Vec<ArticlePhoto> {
    detail
        .photos
        .iter()
        .map(|photo| ArticlePhoto {
            thumb: photo.url.clone(),
            full: if photo.full.is_empty() {
                photo.url.clone()
            } else {
                photo.full.clone()
            },
            page: photo.page.clone(),
            credit: photo.credit.clone(),
            licence: photo.licence.clone(),
            caption: photo.caption.clone(),
        })
        .collect()
}

type SceneSignal = Held<PlaceScene>;

/// The map block: the era map, its era chip, full screen, the legend.
fn map_block(s: Study, detail: &Place, scene: SceneSignal) -> impl IntoView {
    let full = RwSignal::new(false);
    let legend = RwSignal::new(false);
    // A Memo: a poll bringing the same scene redraws nothing and never flies
    // the map back from where the reader panned it.
    let stored = Memo::new(move |_| {
        scene.with(|held| {
            held.as_ref()
                .and_then(|r| r.as_ref().ok())
                .and_then(|v| v.body.clone())
        })
    });
    let scene_state = move || {
        scene.with(|held| match held {
            None => "loading",
            Some(Err(_)) => "failed",
            Some(Ok(view)) if view.body.is_some() => "ready",
            Some(Ok(view)) => view.state.as_str(),
        })
    };
    let making = move || {
        scene.with(|held| held.is_none() || matches!(held, Some(Ok(view)) if view.running()))
    };
    let place = EraPlace {
        name: detail.name.clone(),
        lonlat: detail.lonlat,
    };
    // The same years as the sheet's first line; the model's own where the
    // Bible gives no hold.
    let years = move || {
        reading(s)
            .and_then(|(book, chapter, _)| chapter_years(&book, chapter))
            .map(years_label)
    };
    let era = move || {
        stored.get().map(|scene| {
            let years = years().unwrap_or(scene.era.years);
            view! {
                <div class="study-era-map__era" data-role="place-era">
                    <b>{scene.era.title.clone()} " · " <span>{years}</span></b>
                </div>
            }
        })
    };
    let rows = move || {
        stored.get().map(|scene| {
            let areas = scene
                .areas
                .iter()
                .map(|area| {
                    let swatch = format!("background:{}", area_colour(area.colour));
                    let ruler = area
                        .ruler
                        .clone()
                        .map(|r| format!(" · {r}"))
                        .unwrap_or_default();
                    view! { <div><i style=swatch></i>{area.name.clone()}{ruler}</div> }
                })
                .collect_view();
            let routes = scene
                .routes
                .iter()
                .map(|route| view! { <div>"– – " {route.name.clone()}</div> })
                .collect_view();
            view! { {areas} {routes} }
        })
    };
    view! {
        <div
            class="study-era-map"
            class:study-era-map--full=move || full.get()
            data-role="place-map"
            data-scene-state=scene_state
        >
            <EraMap place=place scene=stored full=full />
            {era}
            <button
                type="button"
                class="ws-button ws-icon study-era-map__button study-era-map__button--full"
                data-role="place-map-full"
                aria-label="Mapa na celú obrazovku"
                on:click=move |_| full.update(|f| *f = !*f)
            >
                {move || icon(if full.get() { icon::CROSS } else { icon::WHOLE })}
            </button>
            <Show when=move || stored.with(Option::is_some)>
                <button
                    type="button"
                    class="ws-button ws-icon study-era-map__button study-era-map__button--legend"
                    data-role="place-map-legend"
                    aria-label="Legenda"
                    on:click=move |_| legend.update(|l| *l = !*l)
                >
                    {icon(icon::ABOUT)}
                </button>
            </Show>
            <Show when=move || legend.get()>
                <div class="study-era-map__legend" data-role="place-map-legend-panel">{rows}</div>
            </Show>
            <Show when=making>
                <p class="study-era-map__making" data-role="place-map-making">
                    <span class="study-place__spin"></span>"Pripravujem mapu obdobia\u{2026}"
                </p>
            </Show>
        </div>
        {move || stored.get().map(|scene| view! {
            <p class="study-place__era-summary" data-role="place-era-summary">{scene.era.summary.clone()}</p>
        })}
    }
}

/// When and with what the article was made, the update and the credits.
fn foot_view(
    source: String,
    article: Held<PlaceArticle>,
    texts: SlovakTexts,
    update: AnyView,
) -> impl IntoView {
    let stored = move || {
        article.with(|held| match held {
            Some(Ok(view)) => stored_line(view),
            _ => None,
        })
    };
    view! {
        <footer class="study-place__foot">
            <div class="study-place__stored">
                <span data-role="place-stored">
                    {move || stored().unwrap_or_else(|| "Prvé otvorenie — zbiera sa, potom sa uloží".to_string())}
                </span>
                {update}
            </div>
            <p class="study-place__source" data-role="place-source">
                {format!("Poloha: {} · Mapa: © OpenStreetMap, OpenFreeMap · Terén: AWS Terrain Tiles · Fotky: Wikimedia Commons (autori pri fotke)", source)}
            </p>
            <Show when=move || texts.any()>
                <p class="study-place__source" data-role="place-texts-note">
                    "Popisy fotiek a názvy videí do slovenčiny preložila AI"
                </p>
            </Show>
        </footer>
    }
}

fn detail_view(s: Study, id: String, detail: &Place) -> impl IntoView {
    let everything = RwSignal::new(false);
    let article: Held<PlaceArticle> = RwSignal::new(None);
    let scene: SceneSignal = RwSignal::new(None);
    gather(s, &id, article, scene, Ask::Open);
    let reader = s
        .route
        .with_untracked(|route| route.translation.clone())
        .unwrap_or_default();
    let questions = Questions::open(&id, &reader);
    let parts = SheetParts {
        everything,
        questions,
    };
    parts.restore(s, move || {
        article.with(Option::is_some) && scene.with(Option::is_some) && questions.settled()
    });
    let open = Callback::new(move |link: TextLink| {
        let at = (
            link.chapter,
            link.verse,
            link.verse_end.unwrap_or(link.verse),
        );
        open_verse(s, parts.left(), &link.book_code, at);
    });
    let state = ArticleState::of(article);
    let own_photos = table_photos(detail);
    // Memos: a poll bringing the same photos and videos rebuilds nothing (a
    // reader swiping in the viewer stays on the photo).
    let photos = Memo::new(move |_| {
        state
            .with(|held| held.article().map(|a| a.photos.clone()))
            .filter(|photos| !photos.is_empty())
            .unwrap_or_else(|| own_photos.clone())
    });
    let videos = Memo::new(move |_| {
        state.with(|held| held.article().map(|a| a.videos.clone()).unwrap_or_default())
    });
    let texts = slovak_texts(Subject::Place(id.clone()), article);
    let retry = {
        let id = id.clone();
        Callback::new(move |()| gather(s, &id, article, scene, Ask::Retry))
    };
    let busy = move || {
        let article_busy =
            article.with(|held| held.is_none() || matches!(held, Some(Ok(v)) if v.running()));
        let scene_busy = scene.with(|held| matches!(held, Some(Ok(v)) if v.running()));
        article_busy || scene_busy
    };
    let off =
        move || article.with(|held| matches!(held, Some(Ok(v)) if v.state == StoryState::Off));
    let update = {
        let id = id.clone();
        move |_| gather(s, &id, article, scene, Ask::Update)
    };
    let updating = move || {
        article.with(|held| matches!(held, Some(Ok(v)) if v.updating))
            || scene.with(|held| matches!(held, Some(Ok(v)) if v.updating))
    };
    let update_button = view! {
        <button
            type="button"
            class="ws-button"
            data-role="place-update"
            disabled=move || busy() || off()
            on:click=update
        >
            {icon(icon::AGAIN)}
            <span>"Aktualizovať"</span>
        </button>
    }
    .into_any();
    view! {
        {when_view(s, detail)}
        <p class="study-place__kind" data-role="place-kind">
            {place_subtitle(&detail.kind, detail.verses.len())}
        </p>
        <Show when=updating>
            <p class="study-place__updating" data-role="place-updating">
                <span class="study-place__spin"></span>"Aktualizujem\u{2026} zatiaľ vidíš uložený stav"
            </p>
        </Show>
        {map_block(s, detail, scene)}
        {detail.lonlat.is_none().then(|| view! {
            <p class="study-sheet__hint" data-role="place-unknown">"Poloha miesta nie je známa."</p>
        })}
        <PhotoStrip photos=photos texts=texts />
        <PlaceArticleView words=WORDS state=state retry=retry open=open added=move || added_view(questions, open) />
        <PlaceQuestions questions=questions open=open />
        <PlaceVideos videos=videos texts=texts />
        <section class="study-place__section">
            <h3 class="study-place__label">"Vo Biblii"</h3>
            <div class="study-place__verses" data-role="place-verses">
                {verses_view(s, detail, parts)}
            </div>
        </section>
        {foot_view(detail.source.clone(), article, texts, update_button)}
    }
}

#[component]
pub(super) fn PlaceSheet(s: Study, number: u32) -> impl IntoView {
    let loaded = RwSignal::new(Loaded::Loading);
    let id = place_id(number);
    // The verses come numbered as the translation being read does (#1052):
    // another translation asks again, another verse does not.
    let translation = Memo::new(move |_| {
        s.route
            .with(|route| route.translation.clone())
            .unwrap_or_default()
    });
    Effect::new({
        let id = id.clone();
        move |_| {
            s.retry.track();
            let asked = translation.get();
            loaded.set(Loaded::Loading);
            let id = id.clone();
            leptos::task::spawn_local(async move {
                let answer = match call(ReadPlace, id, Reader::of(&asked)).await {
                    Ok(detail) => Loaded::Ready(Box::new(detail)),
                    Err(err) if err.is_not_found() => Loaded::Missing,
                    Err(err) => Loaded::Failed(study_error(&err)),
                };
                // The sheet may be gone (Back during the read), and only the
                // translation still read may land.
                if translation.try_get_untracked().as_deref() == Some(asked.as_str()) {
                    let _ = loaded.try_set(answer);
                }
            });
        }
    });
    let title = Signal::derive(move || {
        loaded.with(|held| match held {
            Loaded::Ready(detail) => detail.name.clone(),
            _ => "Miesto".to_string(),
        })
    });
    let state = Signal::derive(move || loaded.with(Loaded::marker));
    let body = {
        let id = id.clone();
        move || {
            loaded.with(|held| match held {
                Loaded::Loading => view! {
                    <p class="study-sheet__hint" data-role="place-loading">"Načítava sa\u{2026}"</p>
                }
                .into_any(),
                Loaded::Missing => view! {
                    <p class="study-sheet__hint" data-role="place-missing">"Toto miesto sa nenašlo."</p>
                }
                .into_any(),
                Loaded::Failed(message) => {
                    let message = message.clone();
                    view! {
                        <div class="study-error" data-role="place-error" role="alert">
                            <p>{message}</p>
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
                    .into_any()
                }
                Loaded::Ready(detail) => detail_view(s, id.clone(), detail).into_any(),
            })
        }
    };
    view! {
        <Sheet s=s role="place-sheet" title=title modal=true state=state>
            <div class="study-place" data-place=id.clone()>{body}</div>
        </Sheet>
    }
}
