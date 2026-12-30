//! `/ui/study` (#851 spec §6, §7.6): the Bible on the preacher's phone and
//! tablet, reading, searching and preparing sermons. Nothing on this page can
//! reach a wall (T11): it never calls a trigger, clear or stage endpoint.
//!
//! The URL is the state (`state::study::StudyRoute`): every view and sheet has
//! its own, so the system Back gesture works. `nav` owns the moves, the
//! components only read `Study`.

mod add_to_sermon;
mod audio;
mod bookmark_edit;
mod bookmark_folders;
mod bookmark_writes;
mod bookmarks;
mod compare;
mod crossrefs;
mod era_map;
mod favourites;
mod field;
mod field_recent;
mod folder_view;
mod header;
mod history;
mod hit;
mod long_press;
mod markup_view;
mod menu;
mod nav;
mod passages;
mod person_sheet;
mod person_tree;
mod photo_viewer;
mod place_article;
mod place_questions;
mod place_sheet;
mod place_text;
mod place_texts;
mod plan;
mod reader;
mod results;
mod scroll;
mod sermon_add;
mod sermon_editor;
mod sermon_live;
mod sermon_pane;
mod sermon_preview;
mod sermon_read;
mod sermon_reorder;
mod sermon_secondary;
mod sermon_state;
mod sermon_text;
mod sermons;
mod sheet;
mod sheet_left;
mod sheet_story;
mod strongs_view;
mod subject;
mod swipe;
mod talk_summary;
mod thing_sheet;
mod verse_actions;
mod verses_by_book;
mod video_player;
mod word_sheet;

use presenter_api::bible::console::{BooksAsk, ListTranslations, ReadBooks};
use presenter_api::bible::sermons::SermonPassage;
use presenter_api::study::reading::Chapter as ChapterText;
use presenter_api::study::{bookmarks as bookmarks_api, words};
use std::collections::HashMap;

use gloo_timers::callback::Timeout;
use leptos::html::Main;
use leptos::prelude::*;
use presenter_core::bible::resolver::Versification;
use presenter_core::{BiblePassage, BiblePresentationId, BibleTranslation};

use crate::api::call::call;
use crate::api::chapter::load_chapter;
use crate::components::talk::{Talk, TalkParts};
use crate::state::bible_console::versification;
use crate::state::saves::Saves;
use crate::state::sermon_edit::TextChange;
use crate::state::session;
use crate::state::study::search_marker;
use crate::state::study::{
    chapter_key, failure_text, parse_favourites, visible_favourites, StudyRoute, StudySheet,
    StudyView, TextSize, KEY_ACTIVE_SERMON, KEY_FAVOURITES, KEY_HISTORY, KEY_TEXT_SIZE, START_BOOK,
    START_CHAPTER,
};
use crate::state::study_chapters::ChapterCache;
use crate::state::study_history::StudyHistory;
use crate::state::study_word::KEY_NUMBERS;

use add_to_sermon::AddToSermonSheet;
use audio::{ListenSheet, PlayerBar};
use bookmark_writes::{BookmarkWrites, UnsentTexts};
use bookmarks::{BookmarkList, BookmarksSheet};
use compare::{CompareCell, CompareView};
use crossrefs::{CrossRefSheet, CrossRefs};
use favourites::{FavouriteSheet, Favourites, TranslationsSheet};
use field::StudyField;
use folder_view::FolderView;
use header::StudyHeader;
use history::HistorySheet;
use menu::MenuSheet;
use person_sheet::PersonSheet;
use place_sheet::PlaceSheet;
use plan::{PlanState, PlanView};
use reader::{ChapterBar, Reader};
use results::{fetch_search, SearchResults};
use scroll::ScrollPlan;
use sermon_editor::SermonEditor;
use sermon_pane::SermonPane;
use sermon_preview::PreviewSheet;
use sermon_reorder::ReorderSheet;
use sermon_state::{open_editor, Editor};
use sermons::SermonListView;
use sheet_left::SheetLeft;
use strongs_view::{Occurrences, StrongsView};
use talk_summary::TalkSummaryView;
use thing_sheet::ThingSheet;
use verse_actions::VerseActionsSheet;
use word_sheet::{LexiconEntries, WordSheet};

/// How long "Skopírované" stays.
const NOTICE_MS: u32 = 2_500;
/// How long a toast with Späť stays.
const UNDO_MS: u32 = 5_000;
/// The NLT is fetched on demand: it has no text to snapshot into a sermon.
pub(crate) const REMOTE_TRANSLATION: &str = "eng-nlt";

/// A chapter of a translation.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ChapterPlace {
    translation: String,
    book: String,
    chapter: u16,
}

impl ChapterPlace {
    fn key(&self) -> String {
        chapter_key(&self.translation, &self.book, self.chapter)
    }
}

/// What the reader shows. A chapter on its way leaves the previous one on
/// screen (`Study::pending` marks the wait), so a swipe never flashes empty.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Chapter {
    None,
    Ready(ChapterPlace, ChapterText),
    /// This translation does not have the chapter.
    Missing(ChapterPlace),
    Failed(ChapterPlace, String),
}

#[derive(Clone, Default)]
enum Search {
    #[default]
    Idle,
    Ready {
        key: String,
        hits: Vec<BiblePassage>,
    },
    Failed {
        key: String,
        message: String,
    },
}

/// What Späť on a toast takes back.
#[derive(Clone)]
enum Undo {
    /// A change of a sermon's text (#1150).
    Sermon {
        sermon: BiblePresentationId,
        change: Box<TextChange>,
    },
    /// A deleted bookmark, back at its index with its text (#951, #1110).
    Bookmark {
        /// The folder it came from (#952; `None` = the default one).
        folder: Option<i64>,
        bookmark: Box<bookmarks_api::Bookmark>,
        index: usize,
    },
    /// The reader's own text of a place, before "Pôvodný" (#1110).
    BookmarkText {
        folder: Option<i64>,
        id: i64,
        text: String,
    },
}

/// The page's state. `Copy` (signals only), passed to every component.
#[derive(Clone, Copy)]
struct Study {
    route: RwSignal<StudyRoute>,
    /// `/bible/translations`; empty until it answered.
    translations: RwSignal<Vec<BibleTranslation>>,
    translations_failed: RwSignal<Option<String>>,
    /// `/bible/books` per translation: the reference resolver and the chapter
    /// steps of the reader's translation.
    structures: RwSignal<HashMap<String, Versification>>,
    /// The translation whose `/bible/books` failed; the page says so and retries.
    structures_failed: RwSignal<Option<String>>,
    chapter: RwSignal<Chapter>,
    pending: RwSignal<Option<String>>,
    search: RwSignal<Search>,
    favourites: RwSignal<Vec<String>>,
    text_size: RwSignal<TextSize>,
    history: RwSignal<StudyHistory>,
    notice: RwSignal<Option<String>>,
    undo: RwSignal<Option<Undo>>,
    /// What the page asks before it does something that cannot be taken back.
    talk: Talk,
    /// A message waiting for the toast with Späť to end.
    later: StoredValue<Option<String>>,
    /// The sermon last chosen or opened (`study.activeSermon`): marked
    /// "naposledy" in the add sheet, never chosen for the preacher (#936).
    active_sermon: RwSignal<Option<BiblePresentationId>>,
    /// The passage the add sheet is asking about.
    pending_passage: RwSignal<Option<SermonPassage>>,
    /// The sheet the add sheet replaced and returns to after the add (only the
    /// cross-references list).
    add_return: StoredValue<Option<StudySheet>>,
    /// The bookmark whose "Do kázne" opened the add sheet, and the row the
    /// folder comes back to once it is added (#1111).
    bookmark_from: StoredValue<Option<i64>>,
    bookmark_back: StoredValue<Option<i64>>,
    /// Wide enough for the sermon beside the text.
    wide: RwSignal<bool>,
    /// The phone shell: compare stacks one verse.
    phone: RwSignal<bool>,
    /// Under 420 px: four favourite chips beside ▾, not five (#921).
    narrow: RwSignal<bool>,
    /// The compare view's chapters by `chapter_key`.
    compare: RwSignal<HashMap<String, CompareCell>>,
    /// The cross-references of the verse the sheets are about.
    crossrefs: RwSignal<CrossRefs>,
    /// The "Čísla" chip (`study.strongsNumbers`).
    numbers: RwSignal<bool>,
    /// The chapter (`1KI.7`) whose lengths read in metres (#1129).
    metres: RwSignal<Option<String>>,
    /// The Strong's entries read so far.
    lexicon: RwSignal<LexiconEntries>,
    /// What the Strong's view has loaded.
    occurrences: RwSignal<Occurrences>,
    /// `perBook` of the last number answered: the scope chips outlive a change
    /// of scope and a failed read.
    book_counts: RwSignal<Option<(String, Vec<words::BookCount>)>>,
    /// What a walk through the history leaves for its `popstate`.
    after_pop: StoredValue<Option<nav::AfterPop>>,
    /// The passage being added: a double tap adds it once.
    adding: StoredValue<Option<SermonPassage>>,
    /// One editor per opened sermon, owned by the page: its save queue outlives
    /// the view, so leaving a sermon never drops an edit.
    editors: StoredValue<HashMap<BiblePresentationId, Editor>, LocalStorage>,
    owner: StoredValue<Owner, LocalStorage>,
    /// The live socket's connects so far; `None` until the first sermon opens
    /// it, so reading alone keeps no socket awake on the phone.
    live: RwSignal<Option<u32>>,
    /// The named bookmarks, as the Záložky sheet last read them.
    bookmarks: RwSignal<BookmarkList>,
    /// The reader's own bookmark folders (#952), as last read; `None` until
    /// they answered.
    bookmark_folders: RwSignal<Option<bookmarks_api::Folders>>,
    /// Their reads: only the newest lands (#952).
    folder_reads: RwSignal<bookmark_folders::FolderReads>,
    /// The sermons' texts the server does not have yet.
    sermon_texts: StoredValue<Saves<BiblePresentationId, String>>,
    /// The reader's own texts of the bookmarks the server does not have yet.
    bookmark_texts: StoredValue<UnsentTexts>,
    /// Their other writes, one at a time, outliving the sheet (#951).
    bookmark_writes: StoredValue<BookmarkWrites, LocalStorage>,
    /// Bumped when a bookmark write landed (#1070: the folder view reads again).
    bookmark_edits: RwSignal<u64>,
    /// Bumped by a retry button: asks again for the same chapter or search.
    retry: RwSignal<u32>,
    cache: StoredValue<ChapterCache>,
    scroll_plan: StoredValue<ScrollPlan>,
    /// Scroll offsets by browser history index, for Back.
    offsets: StoredValue<HashMap<usize, i32>>,
    /// How a sheet was left for a passage or a person it names, by browser history index.
    sheets_left: StoredValue<HashMap<usize, SheetLeft>>,
    scroller: NodeRef<Main>,
    /// The Bible read aloud (#1051).
    audio: audio::Player,
    /// The reading plan, read once per page (#1067).
    plan: PlanState,
}

impl Study {
    /// The route's translation, once it is known to be installed.
    fn translation(self) -> Option<String> {
        let code = self.route.with(|route| route.translation.clone())?;
        self.translations
            .with(|list| list.iter().any(|t| t.code == code))
            .then_some(code)
    }

    fn installed_codes(self) -> Vec<String> {
        self.translations
            .with(|list| list.iter().map(|t| t.code.clone()).collect())
    }

    fn with_structure<T>(self, read: impl FnOnce(Option<&Versification>) -> T) -> Option<T> {
        let code = self.translation()?;
        Some(self.structures.with(|map| read(map.get(&code))))
    }

    fn place(self) -> Option<ChapterPlace> {
        let translation = self.translation()?;
        self.route.with(|route| match &route.view {
            StudyView::Reader { book, chapter } => Some(ChapterPlace {
                translation,
                book: book.clone(),
                chapter: *chapter,
            }),
            _ => None,
        })
    }

    /// `slk-seb:viera`, the settle marker of the search on the route.
    fn search_state_key(self) -> Option<String> {
        let (translation, query, scope) = self.search_key()?;
        Some(search_marker(&translation, &query, &scope))
    }

    fn search_key(self) -> Option<(String, String, String)> {
        let translation = self.translation()?;
        self.route.with(|route| match &route.view {
            StudyView::Search { query, scope } => Some((translation, query.clone(), scope.clone())),
            _ => None,
        })
    }

    /// A Späť on screen stays with its own sentence; this message follows it.
    fn tell(self, message: String) {
        if self.undo.with_untracked(Option::is_some) {
            self.later.set_value(Some(message));
        } else {
            self.notice.set(Some(message));
        }
    }

    /// A toast with Späť.
    fn tell_undo(self, message: String, undo: Undo) {
        self.undo.set(Some(undo));
        self.notice.set(Some(message));
    }
}

/// A refused sermon request reads as the server's own Slovak sentence.
fn sermon_error(err: &crate::api::ApiError) -> String {
    match err {
        crate::api::ApiError::Refused(_, message) => message.clone(),
        _ => failure_text(""),
    }
}

/// A translation a sermon can snapshot: every one but the on-demand NLT.
fn snapshot_translation(code: &str) -> Option<&str> {
    (code != REMOTE_TRANSLATION).then_some(code)
}

fn end_undo_toast(s: Study) {
    s.undo.set(None);
    s.notice
        .set(s.later.try_update_value(Option::take).flatten());
}

fn run_undo(s: Study) {
    let Some(undo) = s.undo.get_untracked() else {
        return;
    };
    end_undo_toast(s);
    match undo {
        Undo::Sermon { sermon, change } => sermon_state::undo(s, sermon, *change),
        Undo::Bookmark {
            folder,
            bookmark,
            index,
        } => bookmark_writes::undo_delete(s, folder, *bookmark, index),
        Undo::BookmarkText { folder, id, text } => {
            bookmark_writes::write_text(s, folder, id, Some(text));
        }
    }
}

fn study_error(err: &crate::api::ApiError) -> String {
    use crate::api::ApiError;
    match err {
        // The server's own sentence (the daily cap, AI off); a 5xx is a fault.
        ApiError::Refused(400..=499, reason) if !reason.trim().is_empty() => reason.clone(),
        ApiError::Status(_, detail) | ApiError::Refused(_, detail) => failure_text(detail),
        _ => failure_text(""),
    }
}

fn fetch_chapter(s: Study, place: ChapterPlace) {
    let key = place.key();
    if s.pending.with_untracked(|p| p.as_deref() == Some(&key)) {
        return;
    }
    let cached = s.cache.try_update_value(|cache| cache.get(&key)).flatten();
    if let Some(text) = cached {
        s.pending.set(None);
        show_chapter(s, Chapter::Ready(place, text));
        return;
    }
    s.pending.set(Some(key.clone()));
    leptos::task::spawn_local(async move {
        let answer = load_chapter(&place.translation, &place.book, place.chapter).await;
        // Only the chapter still wanted may land (slow Wi-Fi, a quick swipe).
        if s.pending.with_untracked(|p| p.as_deref() != Some(&key)) {
            return;
        }
        s.pending.set(None);
        let chapter = match answer {
            Ok(text) if text.verses.is_empty() => Chapter::Missing(place),
            Ok(text) => {
                s.cache.update_value(|cache| cache.put(key, text.clone()));
                Chapter::Ready(place, text)
            }
            // An unknown book is a place this translation lacks, not a network fault.
            Err(err) if err.is_not_found() => Chapter::Missing(place),
            Err(err) => Chapter::Failed(place, study_error(&err)),
        };
        show_chapter(s, chapter);
    });
}

fn show_chapter(s: Study, chapter: Chapter) {
    let book = match &chapter {
        Chapter::Ready(_, text) => Some(text.book.clone()),
        _ => None,
    };
    s.chapter.set(chapter);
    if let Some(book) = book {
        nav::label_current(s, &book);
    }
    scroll::settle(s);
}

fn ensure_structure(s: Study, code: String) {
    if s.structures.with_untracked(|map| map.contains_key(&code)) {
        return;
    }
    s.structures_failed.set(None);
    leptos::task::spawn_local(async move {
        let asked = BooksAsk {
            translation: code.clone(),
        };
        match call(ReadBooks, (), asked).await {
            Ok(books) => {
                let structure = versification(&books);
                s.structures.update(|map| {
                    map.insert(code, structure);
                });
            }
            Err(_) => s.structures_failed.set(Some(code)),
        }
    });
}

fn fetch_translations(s: Study) {
    s.translations_failed.set(None);
    leptos::task::spawn_local(async move {
        match call(ListTranslations, (), ()).await {
            Ok(list) if list.is_empty() => {
                s.translations_failed
                    .set(Some("Nie je nainštalovaný žiaden preklad.".to_string()));
            }
            Ok(list) => {
                s.translations.set(list);
                settle_translation(s);
            }
            Err(err) => s.translations_failed.set(Some(study_error(&err))),
        }
    });
}

/// A URL without a usable translation opens in the first favourite.
fn settle_translation(s: Study) {
    if s.translation().is_some() {
        return;
    }
    let chips = visible_favourites(&s.favourites.get_untracked(), &s.installed_codes());
    let first = chips
        .into_iter()
        .next()
        .map(|(_, code)| code)
        .or_else(|| s.installed_codes().into_iter().next());
    if let Some(code) = first {
        let mut route = s.route.get_untracked();
        route.translation = Some(code);
        nav::replace(s, route);
    }
}

/// The route of this visit: the URL, else the last position (and the verse it
/// was scrolled to), else the start.
fn start_route() -> StudyRoute {
    StudyRoute {
        translation: None,
        view: StudyView::Reader {
            book: START_BOOK.to_string(),
            chapter: START_CHAPTER,
        },
        verses: None,
        sheet: None,
        word: None,
        pane: None,
    }
}

fn opening_route() -> (StudyRoute, Option<u16>) {
    let search = crate::utils::window::window()
        .location()
        .search()
        .unwrap_or_default();
    if let Some(route) = StudyRoute::parse(&search) {
        // A link names its verse; a reload stays where the reader was.
        let keeps_place = route.verses.is_none() || nav::has_entry_state();
        let verse = keeps_place.then(|| scroll::saved_verse(&route)).flatten();
        return (route, verse);
    }
    let last = session::get_persistent(crate::state::study::KEY_LAST)
        .and_then(|url| StudyRoute::parse(url.split_once('?')?.1));
    match last {
        Some(route) => {
            let verse = scroll::saved_verse(&route);
            (route, verse)
        }
        None => (start_route(), None),
    }
}

/// Install-as-an-app tags, as the tablet does (`tablet.rs`). The viewport stays
/// zoomable: this is a page to read.
fn install_pwa(own_address: bool) {
    let (title, app, manifest, worker) = if own_address {
        ("Študovanie Biblie", "Biblia", "/manifest.json", "/sw.js")
    } else {
        (
            "Študovanie Biblie · Presenter",
            "Biblia",
            "/ui/study/manifest.json",
            "/ui/study/sw.js",
        )
    };
    let document = crate::utils::window::document();
    document.set_title(title);
    let Some(head) = document.head() else {
        return;
    };
    let tags: [(&str, &[(&str, &str)]); 6] = [
        (
            "link",
            // With credentials: behind Cloudflare Access a cookie-less fetch of
            // the manifest gets the login page and the phone offers no install.
            &[
                ("rel", "manifest"),
                ("href", manifest),
                ("crossorigin", "use-credentials"),
            ],
        ),
        (
            "link",
            &[
                ("rel", "apple-touch-icon"),
                ("href", "/ui/study/apple-touch-icon.png"),
            ],
        ),
        (
            "meta",
            &[("name", "mobile-web-app-capable"), ("content", "yes")],
        ),
        (
            "meta",
            &[("name", "apple-mobile-web-app-capable"), ("content", "yes")],
        ),
        (
            "meta",
            &[("name", "apple-mobile-web-app-title"), ("content", app)],
        ),
        ("meta", &[("name", "theme-color"), ("content", "#0e1726")]),
    ];
    for (tag, attrs) in tags {
        if let Ok(element) = document.create_element(tag) {
            for (name, value) in attrs {
                let _ = element.set_attribute(name, value);
            }
            let _ = head.append_child(&element);
        }
    }
    let _ = js_sys::eval(&format!(
        "if ('serviceWorker' in navigator) {{ navigator.serviceWorker.register('{worker}').catch(function () {{}}); }}",
    ));
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ViewKind {
    Reader,
    Search,
    Compare,
    Strongs,
    Sermons,
    Sermon(BiblePresentationId),
    Plan,
    Folder(Option<i64>),
    Summary(Option<i64>),
}

#[component]
pub fn StudyPage() -> impl IntoView {
    let phone = RwSignal::new(false);
    crate::state::phone_shell::install_phone_shell(phone);
    // Like the shell above: `/ui/study` is its own document and StudyPage
    // mounts once per load, so the forgotten media listener is one per page.
    let narrow = RwSignal::new(false);
    crate::state::phone_shell::watch_media("(max-width: 419px)", move |on| narrow.set(on));
    crate::state::keyboard_inset::install_keyboard_inset();
    // At `/` stands the study's own address (#1114); presenter has it at `study::PATH`.
    let own_address = crate::utils::window::current_pathname() == "/";
    if own_address {
        crate::state::study::stand_at_root();
    }
    install_pwa(own_address);

    let talk = Talk::default();
    provide_context(talk);
    let (route, saved_verse) = opening_route();
    let s = Study {
        route: RwSignal::new(route),
        translations: RwSignal::new(Vec::new()),
        translations_failed: RwSignal::new(None),
        structures: RwSignal::new(HashMap::new()),
        structures_failed: RwSignal::new(None),
        chapter: RwSignal::new(Chapter::None),
        pending: RwSignal::new(None),
        search: RwSignal::new(Search::Idle),
        favourites: RwSignal::new(parse_favourites(
            session::get_persistent(KEY_FAVOURITES).as_deref(),
        )),
        text_size: RwSignal::new(TextSize::parse(
            session::get_persistent(KEY_TEXT_SIZE).as_deref(),
        )),
        history: RwSignal::new(StudyHistory::parse(session::get(KEY_HISTORY).as_deref())),
        notice: RwSignal::new(None),
        undo: RwSignal::new(None),
        talk,
        later: StoredValue::new(None),
        active_sermon: RwSignal::new(
            session::get_persistent(KEY_ACTIVE_SERMON).and_then(|id| id.parse().ok()),
        ),
        pending_passage: RwSignal::new(None),
        add_return: StoredValue::new(None),
        bookmark_from: StoredValue::new(None),
        bookmark_back: StoredValue::new(None),
        wide: RwSignal::new(false),
        phone,
        narrow,
        compare: RwSignal::new(HashMap::new()),
        crossrefs: RwSignal::new(CrossRefs::default()),
        metres: RwSignal::new(None),
        numbers: RwSignal::new(session::get_persistent(KEY_NUMBERS).as_deref() == Some("1")),
        lexicon: RwSignal::new(LexiconEntries::new()),
        occurrences: RwSignal::new(Occurrences::default()),
        book_counts: RwSignal::new(None),
        after_pop: StoredValue::new(None),
        adding: StoredValue::new(None),
        editors: StoredValue::new_local(HashMap::new()),
        owner: StoredValue::new_local(Owner::current().unwrap_or_default()),
        live: RwSignal::new(None),
        bookmarks: RwSignal::new(BookmarkList::default()),
        bookmark_folders: RwSignal::new(None),
        folder_reads: RwSignal::new(bookmark_folders::FolderReads::default()),
        sermon_texts: StoredValue::new(Saves::default()),
        bookmark_texts: StoredValue::new(UnsentTexts::trying_every(bookmark_writes::TRY_EVERY_MS)),
        bookmark_writes: StoredValue::new_local(BookmarkWrites::default()),
        bookmark_edits: RwSignal::new(0),
        retry: RwSignal::new(0),
        cache: StoredValue::new(ChapterCache::default()),
        scroll_plan: StoredValue::new(saved_verse.map_or(ScrollPlan::Keep, ScrollPlan::Verse)),
        offsets: StoredValue::new(HashMap::new()),
        sheets_left: StoredValue::new(HashMap::new()),
        scroller: NodeRef::new(),
        audio: audio::Player::new(),
        plan: PlanState::new(),
    };
    if saved_verse.is_none() && s.route.with_untracked(|route| route.verses).is_some() {
        scroll::plan_for_route(s);
    }
    nav::install(s);
    sermon_state::install(s);
    bookmark_writes::install(s);
    compare::install(s);
    crossrefs::install(s);
    word_sheet::install(s);
    strongs_view::install(s);
    audio::install(s);
    plan::install(s);
    fetch_translations(s);

    let place = Memo::new(move |_| s.place());
    Effect::new(move |_| {
        s.retry.track();
        if let Some(place) = place.get() {
            let shown = s.chapter.with_untracked(|shown| match shown {
                Chapter::Ready(held, _) => *held == place,
                _ => false,
            });
            if shown {
                s.pending.set(None);
            } else {
                fetch_chapter(s, place);
            }
        }
    });
    let translation = Memo::new(move |_| s.translation());
    Effect::new(move |_| {
        s.retry.track();
        if let Some(code) = translation.get() {
            ensure_structure(s, code);
        }
    });
    let search_key = Memo::new(move |_| s.search_key());
    Effect::new(move |_| {
        s.retry.track();
        if let Some((translation, query, scope)) = search_key.get() {
            // Back from a hit: the list is still here, scroll and all.
            let key = search_marker(&translation, &query, &scope);
            let held = s.search.with_untracked(|search| match search {
                Search::Ready { key: shown, .. } => *shown == key,
                _ => false,
            });
            if !held {
                s.search.set(Search::Idle);
                fetch_search(s, translation, query, scope);
            }
        }
    });
    Effect::new(move |previous: Option<Option<Timeout>>| {
        drop(previous);
        let stay = if s.undo.with(Option::is_some) {
            UNDO_MS
        } else {
            NOTICE_MS
        };
        s.notice
            .with(Option::is_some)
            .then(|| Timeout::new(stay, move || end_undo_toast(s)))
    });

    sermon_pane::follow_width(s);
    let open_sheet = Memo::new(move |_| s.route.with(|route| route.sheet));
    let view_kind = Memo::new(move |_| {
        s.route.with(|route| match &route.view {
            StudyView::Reader { .. } => ViewKind::Reader,
            StudyView::Search { .. } => ViewKind::Search,
            StudyView::Compare { .. } => ViewKind::Compare,
            StudyView::Strongs { .. } => ViewKind::Strongs,
            StudyView::Sermons => ViewKind::Sermons,
            StudyView::Sermon { id } => ViewKind::Sermon(*id),
            StudyView::Plan { .. } => ViewKind::Plan,
            StudyView::Folder { folder } => ViewKind::Folder(*folder),
            StudyView::Summary { id } => ViewKind::Summary(*id),
        })
    });
    // #983: the search view carries its own translation row above the hits
    // (`results::translation_row`), so the header's chips are the reader's.
    let reader_view = move || view_kind.get() == ViewKind::Reader;
    let field_view = move || {
        matches!(
            view_kind.get(),
            ViewKind::Reader | ViewKind::Search | ViewKind::Strongs
        )
    };
    // Page-owned: the player bar mounts once per start, not on every change
    // of its track (Preparing → Ready).
    let player_on = Memo::new(move |_| s.audio.is_on());
    let body = move || match view_kind.get() {
        ViewKind::Reader => view! {
            <Reader s=s />
            // #1051: the player takes the chapter bar's place while it is on
            // (`.study[data-player]` hides the bar). The bar stays mounted: a
            // `Show` swapping it disposed its memos under its own label effects
            // and a view change then panicked ("already disposed").
            <ChapterBar s=s />
            {move || player_on.get().then(|| view! { <PlayerBar s=s /> })}
        }
        .into_any(),
        ViewKind::Search => view! { <SearchResults s=s /> }.into_any(),
        ViewKind::Compare => view! { <CompareView s=s /> }.into_any(),
        ViewKind::Strongs => view! { <StrongsView s=s /> }.into_any(),
        ViewKind::Sermons => view! { <SermonListView s=s /> }.into_any(),
        ViewKind::Sermon(id) => view! { <SermonEditor s=s id=id /> }.into_any(),
        // #1067: a plan day read aloud shows the player under its passages.
        ViewKind::Plan => view! {
            <PlanView s=s />
            {move || player_on.get().then(|| view! { <PlayerBar s=s /> })}
        }
        .into_any(),
        // #1070: a bookmark folder read like a plan day, the same player.
        ViewKind::Folder(folder) => view! {
            <FolderView s=s folder=folder />
            {move || player_on.get().then(|| view! { <PlayerBar s=s /> })}
        }
        .into_any(),
        // #1080: the summaries of recorded talks.
        ViewKind::Summary(id) => view! { <TalkSummaryView s=s id=id /> }.into_any(),
    };
    let sheets = move || match open_sheet.get() {
        Some(StudySheet::Actions) => view! { <VerseActionsSheet s=s /> }.into_any(),
        Some(StudySheet::History) => view! { <HistorySheet s=s /> }.into_any(),
        Some(StudySheet::Menu) => view! { <MenuSheet s=s /> }.into_any(),
        Some(StudySheet::Favourite(slot)) => view! { <FavouriteSheet s=s index=slot /> }.into_any(),
        Some(StudySheet::Translations) => view! { <TranslationsSheet s=s /> }.into_any(),
        Some(StudySheet::AddToSermon) => view! { <AddToSermonSheet s=s /> }.into_any(),
        Some(StudySheet::CrossRefs) => view! { <CrossRefSheet s=s /> }.into_any(),
        Some(StudySheet::Word) => view! { <WordSheet s=s /> }.into_any(),
        Some(StudySheet::Place(number)) => view! { <PlaceSheet s=s number=number /> }.into_any(),
        Some(StudySheet::Person(id)) => view! { <PersonSheet s=s id=id /> }.into_any(),
        Some(StudySheet::Thing(id)) => view! { <ThingSheet s=s id=id /> }.into_any(),
        Some(StudySheet::Listen) => view! { <ListenSheet s=s /> }.into_any(),
        Some(StudySheet::Bookmarks(folder)) => {
            view! { <BookmarksSheet s=s folder=folder /> }.into_any()
        }
        Some(StudySheet::Preview) => open_editor(s)
            .map(|e| view! { <PreviewSheet e=e /> })
            .into_any(),
        Some(StudySheet::Reorder) => open_editor(s)
            .map(|e| view! { <ReorderSheet e=e /> })
            .into_any(),
        None => ().into_any(),
    };

    view! {
        <div
            class="study"
            data-role="study"
            data-text-size=move || s.text_size.get().key()
            data-pane=move || s.route.with(StudyRoute::shows_pane).then_some("true")
            data-beside=move || {
                open_sheet.get().is_some_and(|sheet| sheet != StudySheet::Word).then_some("true")
            }
            data-player=move || player_on.get().then_some("on")
        >
            <StudyHeader s=s />
            <Show when=field_view>
                <div class="study-tools">
                    <StudyField s=s />
                    <Show when=reader_view>
                        <Favourites s=s />
                    </Show>
                </div>
            </Show>
            {move || {
                s.translations_failed
                    .get()
                    .map(|message| {
                        view! {
                            <div class="study-error" data-role="study-page-error" role="alert">
                                <p>{message}</p>
                                <button
                                    type="button"
                                    class="ws-button"
                                    data-role="study-retry"
                                    on:click=move |_| fetch_translations(s)
                                >
                                    "Skúsiť znova"
                                </button>
                            </div>
                        }
                    })
            }}
            {move || {
                s.structures_failed
                    .get()
                    .map(|code| {
                        view! {
                            <div
                                class="study-error study-error--strip"
                                data-role="study-structure-error"
                                role="alert"
                            >
                                <p>"Zoznam kníh sa nepodarilo načítať. Odkazy a listovanie nefungujú."</p>
                                <button
                                    type="button"
                                    class="ws-button"
                                    data-role="study-retry"
                                    on:click=move |_| ensure_structure(s, code.clone())
                                >
                                    "Skúsiť znova"
                                </button>
                            </div>
                        }
                    })
            }}
            {body}
            <SermonPane s=s />
            {sheets}
            <div
                class="study-notice"
                data-role="study-notice"
                data-visible=move || if s.notice.with(Option::is_some) { "true" } else { "false" }
                data-undo=move || s.undo.with(Option::is_some).then_some("true")
                role="status"
            >
                {move || s.notice.get().unwrap_or_default()}
                {move || {
                    s.undo
                        .with(Option::is_some)
                        .then(|| {
                            view! {
                                <button
                                    type="button"
                                    class="ws-button ws-quiet study-link"
                                    data-role="study-notice-undo"
                                    on:click=move |_| run_undo(s)
                                >
                                    "Späť"
                                </button>
                            }
                        })
                }}
            </div>
        </div>
        <TalkParts />
    }
}

#[cfg(test)]
mod study_error_tests;
