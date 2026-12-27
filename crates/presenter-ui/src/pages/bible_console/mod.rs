//! The verse console (#850 B2a, spec §7): one field that understands any way
//! of writing a reference (the core resolver runs on every keystroke, in the
//! browser), a preview that loads while typing, and ZOBRAZIŤ — the only
//! control that sends to the wall. Phone and desktop share it: it is the
//! whole Live tab (the old book / chapter / verse inputs and the header
//! verse search went in B2c), and the only full-text verse search. Since
//! #1025 four selectors under the field (`selectors.rs`) adjust the previewed
//! or just-shown passage without retyping it.

mod actions;
mod field;
mod on_air;
mod prepared;
mod preview;
mod results;
mod selectors;
mod shown_today;
mod stepping;
mod suggested;
mod text_search;
mod translation_bar;

use std::cell::RefCell;
use std::rc::Rc;

use gloo_timers::callback::Timeout;
use leptos::prelude::*;
use presenter_api::bible::console::{BibleSlide, ResolvePassage};
use presenter_api::bible::wall::{ShowPreparedSlide, ShowSlide, ShownPrepared, SlideAsk, TapAsk};
use presenter_core::bible::resolver::{lookup, Resolution, Versification};
use presenter_core::{BiblePresentationId, BibleSlideId, BibleSlideOutput};

use crate::api::call::call;
use crate::api::ApiError;
use crate::state::bible::BibleState;
use crate::state::bible_console::{
    console_view, preview_key, resolve_request, trigger_request, versification, ConsoleView,
    PreviewTarget,
};
use crate::state::bible_console_prepared::{PreparedPick, PreparedSermon};
use crate::state::bible_console_step::rebase;
use crate::state::AppContext;

use actions::ConsoleActions;
use field::ConsoleField;
pub use on_air::refresh as refresh_on_air;
use on_air::OnAirStrip;
use prepared::PreparedSection;
use preview::ConsolePreview;
use results::ConsoleResults;
use selectors::PassageSelectors;
use shown_today::ShownTodaySection;
use suggested::SuggestedSection;
use text_search::TextSearch;
use translation_bar::TranslationBar;

/// The wait after the last keystroke before the preview request (spec §7.2).
const PREVIEW_DELAY_MS: u32 = 150;

/// The loaded passage. Every state carries the preview key it was started
/// for; an answer for an older key is dropped, never shown.
#[derive(Debug, Clone)]
enum Preview {
    Empty,
    Loading {
        key: String,
    },
    Ready {
        key: String,
        slides: Vec<BibleSlide>,
        index: usize,
        warning: Option<String>,
    },
    Failed {
        key: String,
        message: String,
    },
}

impl Preview {
    fn key(&self) -> Option<&str> {
        match self {
            Self::Empty => None,
            Self::Loading { key } | Self::Ready { key, .. } | Self::Failed { key, .. } => Some(key),
        }
    }

    /// The slide ZOBRAZIŤ would send, while the preview is ready.
    fn slide(&self) -> Option<&BibleSlide> {
        match self {
            Self::Ready { slides, index, .. } => slides.get(*index),
            _ => None,
        }
    }

    fn failed_for(&self, wanted: &str) -> bool {
        matches!(self, Self::Failed { key, .. } if key == wanted)
    }

    fn state(&self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Loading { .. } => "loading",
            Self::Ready { .. } => "ready",
            Self::Failed { .. } => "error",
        }
    }
}

/// A row, chip or step: valid for the input it was made in, never after that
/// changed. `main` is the translation of `target`; another one rebases it.
#[derive(Debug, Clone, PartialEq)]
struct Picked {
    input: String,
    main: Option<String>,
    target: PreviewTarget,
}

/// The console's signals; `Copy`, so every child takes it by value.
#[derive(Clone, Copy)]
struct Console {
    input: RwSignal<String>,
    field: NodeRef<leptos::html::Input>,
    picked: RwSignal<Option<Picked>>,
    /// The field read against the main translation's structure.
    resolution: Memo<Resolution>,
    view: Memo<ConsoleView>,
    target: Memo<Option<PreviewTarget>>,
    /// `preview_key` of `target` in the current translations; `None` = nothing
    /// to preview.
    target_key: Memo<Option<String>>,
    preview: RwSignal<Preview>,
    /// The preview shows the current target (the E2E settle signal).
    ready: Memo<bool>,
    /// Bumped by Enter: a failed preview is requested again.
    retry: RwSignal<u32>,
    /// The main translation the books (and so the rows) come from.
    main: Memo<Option<String>>,
    showing: RwSignal<bool>,
    show_error: RwSignal<Option<String>>,
    field_focused: RwSignal<bool>,
    /// Desktop Enter: move focus to ZOBRAZIŤ once it is enabled (#819 rule).
    focus_show: RwSignal<bool>,
    /// ZOBRAZIŤ is enabled: the preview is ready and no show is in flight.
    can_show: Memo<bool>,
    /// The main translation's structure (rows and stepping).
    structure: Memo<Versification>,
    /// The typed passage's segments; ◀ / ▶ walk them before the verses.
    walk: RwSignal<Vec<PreviewTarget>>,
    /// The last show came from here: the primary button reads "ĎALŠÍ: …".
    after_show: RwSignal<bool>,
    /// The last verse of the book was shown; there is no next one to offer.
    at_end: RwSignal<bool>,
    /// Today's sermons (#851 H1); the section hides while empty.
    sermons: RwSignal<Vec<PreparedSermon>>,
    /// A prepared item is the preview: it replaces `target` until typing.
    prepared: RwSignal<Option<PreparedPick>>,
    /// The phone shell: requests say `device: "touch"`, else `"desktop"`.
    phone: RwSignal<bool>,
}

impl Console {
    fn new(bs: &BibleState, phone: RwSignal<bool>) -> Self {
        let books = bs.books;
        let books_translation = bs.books_translation;
        let secondary = bs.secondary_translation;
        let limit = bs.character_limit;
        let input = RwSignal::new(String::new());
        let picked = RwSignal::new(None::<Picked>);
        let structure: Memo<Versification> = Memo::new(move |_| books.with(|b| versification(b)));
        let main = Memo::new(move |_| books_translation.get());
        let resolution = Memo::new(move |_| input.with(|text| structure.with(|s| lookup(text, s))));
        let view = Memo::new(move |_| {
            let translation = main.get().unwrap_or_default();
            resolution.with(|r| console_view(r, &translation))
        });
        // A pick outlives a translation switch, in the new translation's words
        // (spec §7.1 1b: the preview re-resolves); a translation without that
        // verse falls back to the rows.
        let target = Memo::new(move |_| {
            picked
                .get()
                .filter(|p| input.with(|text| *text == p.input))
                .and_then(|p| {
                    if main.get() == p.main {
                        Some(p.target)
                    } else {
                        structure.with(|s| rebase(&p.target, s))
                    }
                })
                .or_else(|| view.with(|v| v.default_target().cloned()))
        });
        let prepared = RwSignal::new(None::<PreparedPick>);
        // The revision, never the slide: a step inside a sermon only moves the
        // preview's index.
        let prepared_key = Memo::new(move |_| prepared.with(|p| p.as_ref().map(PreparedPick::key)));
        let target_key = Memo::new(move |_| {
            if let Some(key) = prepared_key.get() {
                return Some(key);
            }
            let target = target.get()?;
            let main = main.get()?;
            Some(preview_key(
                &target,
                &main,
                secondary.get().as_deref(),
                limit.get(),
            ))
        });
        let preview = RwSignal::new(Preview::Empty);
        let ready = Memo::new(move |_| {
            let key = target_key.get();
            preview.with(|p| matches!(p, Preview::Ready { .. }) && p.key() == key.as_deref())
        });
        let showing = RwSignal::new(false);
        let at_end = RwSignal::new(false);
        let can_show = Memo::new(move |_| ready.get() && !showing.get() && !at_end.get());
        Self {
            input,
            field: NodeRef::new(),
            picked,
            resolution,
            view,
            target,
            target_key,
            preview,
            ready,
            retry: RwSignal::new(0),
            main,
            showing,
            show_error: RwSignal::new(None),
            field_focused: RwSignal::new(false),
            focus_show: RwSignal::new(false),
            can_show,
            structure,
            walk: RwSignal::new(Vec::new()),
            after_show: RwSignal::new(false),
            at_end,
            sermons: RwSignal::new(Vec::new()),
            prepared,
            phone,
        }
    }
}

#[component]
pub fn BibleConsole() -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let console = Console::new(&bs, ctx.phone_shell);
    setup_auto_preview(console, &bs);
    stepping::setup_walk(console);
    prepared::setup_prepared(console);
    on_air::setup_on_air_sync(ctx.active_bible_slide);
    let c = console;

    view! {
        <section
            class="console"
            data-role="bible-console"
            data-preview-state=move || c.preview.with(Preview::state)
            data-preview-ready=move || if c.ready.get() { "true" } else { "false" }
            data-preview-reference=move || {
                c.preview.with(|p| p.slide().map(|s| s.bible_main_reference.clone()))
            }
            data-books-translation=move || bs.books_translation.get().unwrap_or_default()
        >
            <OnAirStrip />
            <TranslationBar />
            <ConsoleField console=console />
            <PassageSelectors console=console />
            <ConsoleResults console=console />
            <TextSearch console=console />
            <PreparedSection console=console />
            <ConsolePreview console=console />
            <SuggestedSection console=console />
            <ShownTodaySection console=console />
            <ConsoleActions console=console />
        </section>
    }
}

/// Request the current target 150 ms after it last changed; a newer target
/// cancels the timer and an answer for an older key is dropped (a slow church
/// Wi-Fi must never put a stale verse in front of the operator). The slides go
/// to the grid too, which only ever holds the current target: it empties when
/// the target changes, or a card tap would send the older verse.
fn setup_auto_preview(c: Console, bs: &BibleState) {
    let secondary = bs.secondary_translation;
    let limit = bs.character_limit;
    let grid = bs.slides;
    let grid_selection = bs.selected_slide_ids;
    let ctx = use_ctx!(AppContext);
    let pending: Rc<RefCell<Option<Timeout>>> = Rc::new(RefCell::new(None));
    let clear_grid = move || {
        if grid.with_untracked(|slides| !slides.is_empty()) {
            grid.set(Vec::new());
        }
        if grid_selection.with_untracked(|ids| !ids.is_empty()) {
            grid_selection.set(Default::default());
        }
    };

    setup_resets(c);

    Effect::new(move |_| {
        let key = c.target_key.get();
        c.retry.track();
        let Some(key) = key else {
            pending.borrow_mut().take();
            c.preview.set(Preview::Empty);
            c.show_error.set(None);
            clear_grid();
            return;
        };
        let current = c.preview.with_untracked(|p| {
            !matches!(p, Preview::Failed { .. }) && p.key() == Some(key.as_str())
        });
        if current {
            return;
        }
        if let Some(pick) = c.prepared.get_untracked() {
            // Stored slides: no request, the preview IS what the wall gets.
            pending.borrow_mut().take();
            c.show_error.set(None);
            clear_grid();
            c.preview.set(Preview::Ready {
                key,
                slides: pick.sermon.slides,
                index: pick.index,
                warning: None,
            });
            return;
        }
        let (Some(target), Some(main)) = (c.target.get_untracked(), c.main.get_untracked()) else {
            return;
        };
        let mut request = resolve_request(
            &target,
            &main,
            secondary.get_untracked().as_deref(),
            limit.get_untracked(),
        );
        request.query = Some(c.input.get_untracked()).filter(|text| !text.trim().is_empty());
        request.device = Some(device(c));
        c.preview.set(Preview::Loading { key: key.clone() });
        clear_grid();
        c.show_error.set(None);
        let timer = Timeout::new(PREVIEW_DELAY_MS, move || {
            leptos::task::spawn_local(async move {
                let answer = call(ResolvePassage, (), request).await;
                if c.target_key.get_untracked().as_deref() != Some(key.as_str()) {
                    return;
                }
                c.preview.set(match answer {
                    Ok(resp) if !resp.slides.is_empty() => {
                        // #826: loaded without the secondary text (its remote
                        // source is down): always say so, also on a desktop,
                        // which draws no preview card.
                        if let Some(warning) = resp.warning.as_deref() {
                            ctx.show_toast(warning, "error");
                        }
                        grid.set(resp.slides.clone());
                        grid_selection.set(Default::default());
                        Preview::Ready {
                            key,
                            slides: resp.slides,
                            index: 0,
                            warning: resp.warning,
                        }
                    }
                    Ok(_) => failed(&ctx, key, "Pre tento odkaz preklad nemá text".to_string()),
                    Err(e) => failed(&ctx, key, format!("Náhľad sa nenačítal: {e}")),
                });
            });
        });
        *pending.borrow_mut() = Some(timer);
    });
}

/// What an edited field or a new translation takes back from the console.
fn setup_resets(c: Console) {
    // What was tapped or asked for belongs to the input it was done in, also
    // when the same text is typed again later. A show pins the next part for
    // the field it just emptied, that one stays. A translation switch keeps
    // it too, but cancels a waiting Enter.
    Effect::new(move |_| {
        let input = c.input.get();
        c.main.track();
        let pinned = c
            .picked
            .with_untracked(|p| p.as_ref().is_some_and(|p| p.input == input));
        if !pinned {
            c.picked.set(None);
        }
        if !input.is_empty() {
            c.prepared.set(None);
        }
        c.focus_show.set(false);
    });

    // The book's end belongs to the translation: another one may go on.
    Effect::new(move |previous: Option<Option<String>>| {
        let main = c.main.get();
        if previous.is_some_and(|before| before != main) {
            stepping::recheck_end(c);
        }
        main
    });
}

/// A preview that did not load says so inline and in a toast (spec §7.2).
fn failed(ctx: &AppContext, key: String, message: String) -> Preview {
    ctx.show_toast(&message, "error");
    Preview::Failed { key, message }
}

/// ZOBRAZIŤ: send the previewed slide to the wall, then preview the next part
/// (`stepping::advance_after_show`), so the next tap shows it. Over a preview
/// that failed it asks again: no tap is a dead one, the keyboard may be away.
fn show(c: Console, ctx: AppContext) {
    let Some(key) = c.target_key.get_untracked() else {
        return;
    };
    if c.at_end.get_untracked() {
        return;
    }
    if c.preview.with_untracked(|p| p.failed_for(&key)) {
        c.retry.update(|n| *n = n.wrapping_add(1));
        return;
    }
    let ready = c.preview.with_untracked(|p| {
        (p.key() == Some(key.as_str()))
            .then(|| p.slide().cloned())
            .flatten()
    });
    let (Some(slide), false) = (ready, c.showing.get_untracked()) else {
        return;
    };
    let stored = c
        .prepared
        .with_untracked(|p| p.as_ref().map(|p| (p.sermon.id, slide.id)));
    let mut request = trigger_request(&slide, &c.main.get_untracked().unwrap_or_default());
    request.source = Some("console".to_string());
    request.device = Some(device(c));
    c.showing.set(true);
    leptos::task::spawn_local(async move {
        match send_to_wall(stored, request).await {
            Ok(output) => {
                // A verse sent while the answer travelled is the wall's truth;
                // an empty strip may be a clear, so the server gets the last word.
                let on_air = ctx.active_bible_slide.get_untracked();
                if on_air
                    .as_ref()
                    .is_none_or(|now| now.triggered_at <= output.triggered_at)
                {
                    // An empty slide took the verse off the wall (#1150).
                    let shown = Some(output).filter(|output| !output.is_empty_slide());
                    ctx.active_bible_slide.set(shown);
                }
                if on_air.is_none() {
                    refresh_on_air(ctx.active_bible_slide);
                }
                c.show_error.set(None);
                if c.target_key.get_untracked().as_deref() == Some(key.as_str()) {
                    stepping::advance_after_show(c);
                }
            }
            Err(e) => {
                let message = format!("Verš sa nezobrazil: {e}");
                if c.target_key.get_untracked().as_deref() == Some(key.as_str()) {
                    c.show_error.set(Some(message.clone()));
                }
                ctx.show_toast(&message, "error");
            }
        }
        c.showing.set(false);
    });
}

/// A stored slide goes by its id, another one as the preview has it.
async fn send_to_wall(
    stored: Option<(BiblePresentationId, BibleSlideId)>,
    request: SlideAsk,
) -> Result<BibleSlideOutput, ApiError> {
    let Some(stored) = stored else {
        return Ok(call(ShowSlide, (), request).await?.output);
    };
    match call(ShowPreparedSlide, stored, TapAsk::default()).await? {
        ShownPrepared::Shown(shown) => Ok(shown.output),
        ShownPrepared::Tapped(_) => Err(ApiError::Status(
            200,
            "answered as a tablet's tap".to_string(),
        )),
    }
}

/// The show / lookup log's device (#850 §8).
fn device(c: Console) -> String {
    if c.phone.get_untracked() {
        "touch"
    } else {
        "desktop"
    }
    .to_string()
}
