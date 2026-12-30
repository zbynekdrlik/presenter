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
mod prepared;
mod preview;
mod reading;
mod results;
mod selectors;
mod shown_today;
mod stepping;
mod suggested;
mod text_search;
mod translation_bar;
mod wall;

use leptos::prelude::*;
use presenter_api::bible::console::BibleSlide;
use presenter_core::bible::resolver::{lookup, Resolution, Versification};

use crate::state::app_context::AppContext;
use crate::state::bible::BibleState;
use crate::state::bible_console::{
    console_view, preview_key, versification, ConsoleView, PreviewTarget,
};
use crate::state::bible_console_prepared::{PreparedPick, PreparedSermon};
use crate::state::bible_console_step::rebase;
use crate::state::bible_corrections::Corrections;
use crate::state::bible_deck::{chapter_key, Chapter};
use crate::utils::dom_attr::bool_attr;
use crate::utils::moment::Moment;
use crate::utils::tap::is_on_field;

pub(in crate::pages) use actions::ConsoleActions;
use field::ConsoleField;
use prepared::PreparedSection;
pub(in crate::pages) use preview::ConsolePreview;
use results::ConsoleResults;
use selectors::PassageSelectors;
use shown_today::ShownTodaySection;
use suggested::SuggestedSection;
use text_search::TextSearch;
use translation_bar::TranslationBar;
pub(in crate::pages) use wall::{aim, aim_verse, tap};

/// The loaded passage. Every state carries the preview key it was started
/// for; an answer for an older key is dropped, never shown.
#[derive(Debug, Clone)]
pub(in crate::pages) enum Preview {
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
    pub(in crate::pages) fn slide(&self) -> Option<&BibleSlide> {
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
pub(in crate::pages) struct Picked {
    input: String,
    main: Option<String>,
    target: PreviewTarget,
}

/// What is ready for the wall, and how it got there. The page makes it and gives
/// it to both of its halves; `Copy`, so every child takes it by value.
#[derive(Clone, Copy)]
pub(in crate::pages) struct Console {
    pub input: RwSignal<String>,
    field: NodeRef<leptos::html::Input>,
    picked: RwSignal<Option<Picked>>,
    /// The field read against the main translation's structure.
    resolution: Memo<Resolution>,
    view: Memo<ConsoleView>,
    pub target: Memo<Option<PreviewTarget>>,
    /// `preview_key` of `target` in the current translations; `None` = nothing
    /// to preview.
    target_key: Memo<Option<String>>,
    pub preview: RwSignal<Preview>,
    /// The preview shows the current target (the E2E settle signal).
    pub ready: Memo<bool>,
    /// Bumped by Enter: a failed preview is requested again.
    retry: RwSignal<u32>,
    /// The main translation the books (and so the rows) come from.
    main: Memo<Option<String>>,
    showing: RwSignal<bool>,
    /// A verse was just asked for: the second click of a double click must not
    /// send the one that came ready meanwhile.
    resting: Moment,
    show_error: RwSignal<Option<String>>,
    /// Desktop Enter: move focus to ZOBRAZIŤ once it is enabled (#819 rule).
    focus_show: RwSignal<bool>,
    /// ZOBRAZIŤ is enabled: the preview is ready, no show is in flight and none
    /// was asked for just now.
    can_show: Memo<bool>,
    /// The main translation's structure (rows and stepping).
    pub structure: Memo<Versification>,
    /// The typed passage's segments; ◀ / ▶ walk them before the verses.
    walk: RwSignal<Vec<PreviewTarget>>,
    /// The last show came from here: the primary button reads "ĎALŠÍ: …".
    after_show: RwSignal<bool>,
    /// The last verse of the book was shown; there is no next one to offer.
    at_end: RwSignal<bool>,
    /// Today's sermons (#851 H1); the section hides while empty.
    sermons: RwSignal<Vec<PreparedSermon>>,
    /// A prepared item is the preview: it replaces `target` until typing.
    pub prepared: RwSignal<Option<PreparedPick>>,
    /// The phone shell: requests say `device: "touch"`, else `"desktop"`.
    phone: RwSignal<bool>,
    /// The second translation and the limit of characters on one slide.
    second: RwSignal<Option<String>>,
    limit: RwSignal<Option<u32>>,
    /// Which chapter the cards beside the console are of.
    chapter_key: Memo<Option<String>>,
    pub chapter: RwSignal<Option<Chapter>>,
    /// The chapter is being read.
    is_reading: RwSignal<bool>,
    /// Cards came or went, so the others moved: a finger on its way to one
    /// would hit another.
    pub settling: Moment,
    pub corrections: StoredValue<Corrections>,
}

impl Console {
    /// The console with its reading; called once, by the page.
    pub(in crate::pages) fn start(bs: &BibleState, ctx: AppContext) -> Self {
        let console = Self::new(bs, ctx.phone_shell);
        reading::setup_resets(console);
        reading::setup_auto_preview(console);
        reading::setup_chapter(console);
        stepping::setup_walk(console);
        prepared::setup_prepared(console);
        console
    }

    /// A press on a phone leaves the keyboard open. Leaving the field brings
    /// the tabs back under the finger, and the click then lands on nothing.
    pub(in crate::pages) fn keep_keyboard(self, press: &web_sys::MouseEvent) {
        if self.phone.get_untracked() && !is_on_field(press) {
            press.prevent_default();
        }
    }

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
        let resting = Moment::new();
        let can_show =
            Memo::new(move |_| ready.get() && !showing.get() && !at_end.get() && !resting.get());
        // The chapter beside is shown on a computer only, and a prepared sermon
        // has slides of its own.
        let chapter_key = Memo::new(move |_| {
            if phone.get() || prepared.with(Option::is_some) {
                return None;
            }
            let (target, main) = (target.get()?, main.get()?);
            let second = secondary.get();
            Some(chapter_key(&target, &main, second.as_deref(), limit.get()))
        });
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
            resting,
            show_error: RwSignal::new(None),
            focus_show: RwSignal::new(false),
            can_show,
            structure,
            walk: RwSignal::new(Vec::new()),
            after_show: RwSignal::new(false),
            at_end,
            sermons: RwSignal::new(Vec::new()),
            prepared,
            phone,
            second: secondary,
            limit,
            chapter_key,
            chapter: RwSignal::new(None),
            is_reading: RwSignal::new(false),
            settling: Moment::new(),
            corrections: StoredValue::new(Corrections::default()),
        }
    }

    /// The passage is the one the console is on, in whatever book name.
    fn is_target(self, passage: &PreviewTarget) -> Memo<bool> {
        let (code, segment) = (passage.book.code.clone(), passage.segment);
        Memo::new(move |_| {
            let is_same = |now: &PreviewTarget| now.book.code == code && now.segment == segment;
            self.prepared.with(Option::is_none)
                && self.target.with(|now| now.as_ref().is_some_and(is_same))
        })
    }

    /// Cards may still come or go.
    pub(in crate::pages) fn is_busy(self) -> bool {
        self.is_reading.get() || self.settling.get()
    }

    /// A slide is on its way to the wall.
    pub(in crate::pages) fn is_showing(self) -> bool {
        self.showing.get()
    }

    /// Who asks, for the log of what was looked up and shown (#850 §8).
    fn device(self) -> String {
        let device = if self.phone.get_untracked() {
            "touch"
        } else {
            "desktop"
        };
        device.to_string()
    }
}

/// The left side of Verše: what is written and chosen, and the keys.
#[component]
pub(in crate::pages) fn BibleConsole() -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let c = use_ctx!(Console);

    view! {
        <section
            class="console"
            data-role="bible-console"
            data-preview-state=move || c.preview.with(Preview::state)
            data-preview-ready=move || bool_attr(c.ready.get())
            data-preview-reference=move || {
                c.preview.with(|p| p.slide().map(|s| s.bible_main_reference.clone()))
            }
            data-books-translation=move || bs.books_translation.get().unwrap_or_default()
        >
            <ConsoleField console=c />
            <PassageSelectors console=c />
            <TranslationBar />
            <Show when=move || !c.phone.get()>
                <ConsoleActions />
            </Show>
        </section>
        <div class="verses-found" data-role="bible-found">
            <ConsoleResults console=c />
            <TextSearch console=c />
            <SuggestedSection console=c />
            <ShownTodaySection console=c />
            <PreparedSection console=c />
        </div>
    }
}
