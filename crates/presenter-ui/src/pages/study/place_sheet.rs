//! The Bible place sheet, v2 (#1089, owner-approved mockup
//! `docs/mockups/study-places-v2.html`): a place name tapped in the text opens
//! its era map (the AI's scene of the chapter being read: kingdoms and peoples
//! around, the chapter's journey), its photos in an in-app viewer, an AI
//! article gathered with web search (sections, dated news, sources), videos
//! that play inside the app, and the other verses naming it. The AI parts are
//! made at the FIRST tap (the sheet starts them when the server has none),
//! stored, served from storage afterwards, and remade on "Aktualizovať".
//! URL `s=miesto-a0a52ec`, so Back closes it and a link opens it again.

use std::future::Future;

use leptos::prelude::*;
use presenter_core::bible::chronology::{chapter_years, span, years_label};
use presenter_core::bible::place_story::{ArticlePhoto, PlaceArticle, PlaceScene};
use presenter_core::bible::text_refs::{ArticleLinks, TextLink};
use wasm_bindgen::{JsCast, JsValue};

use super::era_map::{EraMap, EraPlace};
use super::photo_viewer::PhotoStrip;
use super::place_article::{ArticleState, PlaceArticleView, PlaceVideos};
use super::place_questions::{added_view, PlaceQuestions, Questions};
use super::scroll::ScrollPlan;
use super::sheet::Sheet;
use super::{nav, reader, study_error, Study};
use crate::api::sermons::is_not_found;
use crate::api::study::{
    load_article, load_place, load_scene, start_article, start_scene, PlaceDetail, StoryView,
};
use crate::api::ApiError;
use crate::state::study::{place_id, place_number, StudyRoute, StudySheet};
use crate::state::study_history::StudyHistory;
use crate::state::study_place_story::{area_colour, poll_delay_ms, stored_label, MAX_POLLS};
use crate::state::study_places::{
    hidden_place_verses, place_subtitle, place_verse_spot, spot_label, Spot, FIRST_PLACE_VERSES,
};

const PLACE: &str = "[data-role=\"bible-place\"]";

#[derive(Debug, Clone, PartialEq)]
enum Loaded {
    Loading,
    Ready(Box<PlaceDetail>),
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

/// A tap on a place name. The sheet in the way goes, or Back would land on it.
pub(super) fn open(s: Study, number: u32) {
    let reading = untrack(|| s.place().is_some());
    if reading && !reader::chapter_settled_untracked(s) {
        return;
    }
    let route = s.route.get_untracked();
    let next = route.clone().with_sheet(Some(StudySheet::Place(number)));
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

/// "2 Samuelova 8:1", as the reader's translation names the book (#1052).
fn verse_label(s: Study, translation: &str, book: &str, at: Spot) -> String {
    format!("{} {}", book_label(s, translation, book), spot_label(at))
}

fn chapter_label(s: Study, translation: &str, book: &str, chapter: u16) -> String {
    format!("{} {chapter}", book_label(s, translation, book))
}

fn book_label(s: Study, translation: &str, book: &str) -> String {
    s.structures
        .with(|map| {
            map.get(translation)
                .and_then(|structure| structure.book(book))
                .map(|found| found.name.clone())
        })
        .unwrap_or_else(|| book.to_string())
}

/// How a sheet was left for a passage, so Back shows it as it was (#1100).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SheetLeft {
    offset: i32,
    /// "+ N": all the verses were shown.
    everything: bool,
    /// The unsent question and whether the older ones were open (#1101).
    questions: (String, bool),
}

/// The parts of the open sheet that Back must bring back.
#[derive(Clone, Copy)]
struct SheetParts {
    everything: RwSignal<bool>,
    questions: Questions,
}

fn sheet_body() -> Option<web_sys::Element> {
    document()
        .query_selector("[data-role=\"place-sheet\"] .study-sheet__body")
        .ok()
        .flatten()
}

/// A passage named in the sheet, for reading; Back returns to the sheet.
fn open_verse(s: Study, parts: SheetParts, book: &str, (chapter, first, last): Spot) {
    let translation = s
        .route
        .with_untracked(|route| route.translation.clone())
        .unwrap_or_default();
    let left = SheetLeft {
        offset: sheet_body().map_or(0, |body| body.scroll_top()),
        everything: parts.everything.get_untracked(),
        questions: parts.questions.left(),
    };
    nav::go_from_sheet(
        s,
        StudyRoute::reader(&translation, book, chapter).with_verses(Some((first, last))),
        ScrollPlan::Verse(first),
        left,
    );
}

/// The sheet Back returned to: its verses as they were, and its offset once
/// the stored article gave it its height.
fn restore_sheet(s: Study, parts: SheetParts, settled: impl Fn() -> bool + 'static) {
    let at = s.history.with_untracked(StudyHistory::position);
    // Kept, not taken: Forward and Back again returns here once more.
    let left = s.sheets_left.with_value(|sheets| sheets.get(&at).cloned());
    let Some(left) = left else {
        return;
    };
    parts.everything.set(left.everything);
    parts.questions.restore(left.questions);
    let offset = left.offset;
    Effect::new(move |done: Option<bool>| {
        if done == Some(true) || !settled() {
            return done.unwrap_or(false);
        }
        request_animation_frame(move || {
            if let Some(body) = sheet_body() {
                body.set_scroll_top(offset);
            }
        });
        true
    });
}

/// The first lines: about which year the chapter being read happens, and from
/// when to when the Bible names the place (#1100). Our own table, so at once.
fn when_view(s: Study, detail: &PlaceDetail) -> impl IntoView {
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

fn verses_view(s: Study, detail: &PlaceDetail, parts: SheetParts) -> impl IntoView {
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
                        class="study-place__verse"
                        data-role="place-verse"
                        on:click=move |_| open_verse(s, parts, &book, at)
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
                    class="study-place__verse"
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

/// Why the sheet asks for its stories.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    /// The sheet opened: make one only when the server has none (the first tap).
    Open,
    /// "Skúsiť znova": also make one when the stored attempt failed with nothing kept.
    Retry,
    /// "Aktualizovať": remake it; the stored one stays shown meanwhile.
    Update,
}

type Held<T> = RwSignal<Option<Result<StoryView<T>, String>>>;

/// A refusal (the daily cap, a network blip) never wipes a stored story off
/// the sheet: it is kept with the reason; only a sheet with nothing to show
/// gets the error alone.
fn refused<T: Clone + Send + Sync + 'static>(target: Held<T>, message: String) {
    let kept = target
        .try_with_untracked(|held| match held {
            Some(Ok(view)) if view.body.is_some() => Some(view.clone()),
            _ => None,
        })
        .flatten();
    let shown = match kept {
        Some(mut view) => {
            view.updating = false;
            view.error = Some(message);
            Ok(view)
        }
        None => Err(message),
    };
    let _ = target.try_set(Some(shown));
}

/// Read a story, start it as `ask` says, then read it again while a job makes
/// it. Ends when the sheet is gone (a signal write fails) or after
/// `MAX_POLLS` reads.
async fn follow<T, R, RF, S, SF>(target: Held<T>, read: R, start: S, ask: Ask)
where
    T: Clone + Send + Sync + 'static,
    R: Fn() -> RF,
    RF: Future<Output = Result<StoryView<T>, ApiError>>,
    S: Fn(bool) -> SF,
    SF: Future<Output = Result<StoryView<T>, ApiError>>,
{
    let first = match ask {
        Ask::Update => start(true).await,
        Ask::Open | Ask::Retry => match read().await {
            Ok(view) if view.state == "missing" => start(false).await,
            Ok(view) if ask == Ask::Retry && view.state == "failed" && view.body.is_none() => {
                start(false).await
            }
            other => other,
        },
    };
    let mut view = match first {
        Ok(view) => view,
        Err(err) => {
            refused(target, study_error(&err));
            return;
        }
    };
    let mut attempt = 0;
    loop {
        let running = view.running();
        if target.try_set(Some(Ok(view))).is_some() || !running || attempt >= MAX_POLLS {
            return;
        }
        gloo_timers::future::TimeoutFuture::new(poll_delay_ms(attempt)).await;
        attempt += 1;
        view = match read().await {
            Ok(view) => view,
            // A blip: keep what is shown, ask again.
            Err(_) => match target.try_with_untracked(|held| held.clone()).flatten() {
                Some(Ok(shown)) => shown,
                _ => return,
            },
        };
    }
}

/// The reader's chapter (book, chapter, translation) the scene belongs to.
fn reading(s: Study) -> Option<(String, u16, String)> {
    s.place()
        .map(|place| (place.book, place.chapter, place.translation))
}

/// Ask for both stories of the sheet.
fn gather(s: Study, id: &str, article: Held<PlaceArticle>, scene: Held<PlaceScene>, ask: Ask) {
    let place = id.to_string();
    let reader = s
        .route
        .with_untracked(|route| route.translation.clone())
        .unwrap_or_default();
    leptos::task::spawn_local(async move {
        let read = || load_article(&place, &reader);
        let start = |update| start_article(&place, &reader, update);
        follow(article, read, start, ask).await;
    });
    let Some((book, chapter, translation)) = untrack(|| reading(s)) else {
        // Opened away from the reader (compare, a link): no chapter, so no
        // era scene; the map shows the place alone.
        let _ = scene.try_set(Some(Ok(StoryView {
            state: "none".to_string(),
            updating: false,
            body: None,
            model: None,
            ready_at: None,
            error: None,
            links: ArticleLinks::default(),
        })));
        return;
    };
    let place = id.to_string();
    leptos::task::spawn_local(async move {
        let read = || load_scene(&place, &book, chapter, &translation);
        let start = |update| start_scene(&place, &book, chapter, &translation, update);
        follow(scene, read, start, ask).await;
    });
}

/// "Uložené 17. 12. 2026 · model …", the device's own date.
fn stored_line(view: &StoryView<PlaceArticle>) -> Option<String> {
    let ready_at = view.ready_at.as_deref()?;
    let date = js_sys::Date::new(&JsValue::from_str(ready_at));
    if date.get_time().is_nan() {
        return None;
    }
    Some(stored_label(
        date.get_date(),
        date.get_month() + 1,
        date.get_full_year() as i32,
        view.model.as_deref(),
    ))
}

fn table_photos(detail: &PlaceDetail) -> Vec<ArticlePhoto> {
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
fn map_block(s: Study, detail: &PlaceDetail, scene: SceneSignal) -> impl IntoView {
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
            None => "loading".to_string(),
            Some(Err(_)) => "failed".to_string(),
            Some(Ok(view)) if view.body.is_some() => "ready".to_string(),
            Some(Ok(view)) => view.state.clone(),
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
                class="study-era-map__button study-era-map__button--full"
                data-role="place-map-full"
                aria-label="Mapa na celú obrazovku"
                on:click=move |_| full.update(|f| *f = !*f)
            >
                {move || if full.get() { "\u{2715}" } else { "\u{2922}" }}
            </button>
            <Show when=move || stored.with(Option::is_some)>
                <button
                    type="button"
                    class="study-era-map__button study-era-map__button--legend"
                    data-role="place-map-legend"
                    aria-label="Legenda"
                    on:click=move |_| legend.update(|l| *l = !*l)
                >
                    "\u{24d8}"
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

fn detail_view(s: Study, id: String, detail: &PlaceDetail) -> impl IntoView {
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
    restore_sheet(s, parts, move || {
        article.with(Option::is_some) && scene.with(Option::is_some) && questions.settled()
    });
    let open = Callback::new(move |link: TextLink| {
        let at = (
            link.chapter,
            link.verse,
            link.verse_end.unwrap_or(link.verse),
        );
        open_verse(s, parts, &link.book_code, at);
    });
    let state = Signal::derive(move || {
        article.with(|held| match held {
            None => ArticleState::Asking,
            Some(Ok(view)) => ArticleState::View(view.clone()),
            Some(Err(message)) => ArticleState::Failed(message.clone()),
        })
    });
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
    let off = move || article.with(|held| matches!(held, Some(Ok(v)) if v.state == "off"));
    let update = {
        let id = id.clone();
        move |_| gather(s, &id, article, scene, Ask::Update)
    };
    let updating = move || {
        article.with(|held| matches!(held, Some(Ok(v)) if v.updating))
            || scene.with(|held| matches!(held, Some(Ok(v)) if v.updating))
    };
    let stored = move || {
        article.with(|held| match held {
            Some(Ok(view)) => stored_line(view),
            _ => None,
        })
    };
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
        <PhotoStrip photos=photos />
        <PlaceArticleView state=state retry=retry open=open added=move || added_view(questions, open) />
        <PlaceQuestions questions=questions open=open />
        <PlaceVideos videos=videos />
        <section class="study-place__section">
            <h3 class="study-place__label">"Vo Biblii"</h3>
            <div class="study-place__verses" data-role="place-verses">
                {verses_view(s, detail, parts)}
            </div>
        </section>
        <footer class="study-place__foot">
            <div class="study-place__stored">
                <span data-role="place-stored">
                    {move || stored().unwrap_or_else(|| "Prvé otvorenie — zbiera sa, potom sa uloží".to_string())}
                </span>
                <button
                    type="button"
                    class="study-button study-place__update"
                    data-role="place-update"
                    disabled=move || busy() || off()
                    on:click=update
                >
                    "\u{21bb} Aktualizovať"
                </button>
            </div>
            <p class="study-place__source" data-role="place-source">
                {format!("Poloha: {} · Mapa: © OpenStreetMap, OpenFreeMap · Terén: AWS Terrain Tiles · Fotky: Wikimedia Commons (autori pri fotke)", detail.source)}
            </p>
        </footer>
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
                let answer = match load_place(&id, &asked).await {
                    Ok(detail) => Loaded::Ready(Box::new(detail)),
                    Err(err) if is_not_found(&err) => Loaded::Missing,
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
                                class="study-button"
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
