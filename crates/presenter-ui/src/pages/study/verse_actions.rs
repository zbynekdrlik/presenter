//! The verse sheet (spec §6.3): what can be done with the selected verses.
//! It leaves the text tappable: another verse extends the selection, and the
//! range row says how many verses are selected and steps the end with − / +
//! (#936: the sheet may cover the verses below). A new action is one
//! [`VerseAction`] and its arm in [`run`].

use leptos::prelude::*;

use super::sheet::Sheet;
use super::{add_to_sermon, audio, compare, crossrefs, nav, reader, Chapter, Study};
use crate::components::icon::{self, icon};
use crate::state::study::{copy_text, verse_reference};
use crate::state::study_range::{
    counted_label, range_len, range_limit, step_range_end, verse_count_text,
};
use crate::utils::clipboard::copy_to_clipboard;
use presenter_api::bible::sermons::SermonPassage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VerseAction {
    /// #1051: read aloud from the selection's first verse.
    Listen,
    AddToSermon,
    Compare,
    CrossRefs,
    Copy,
}

impl VerseAction {
    fn label(self, s: Study) -> String {
        match self {
            Self::Listen => "Počúvať".to_string(),
            Self::AddToSermon => counted_label("Pridať do kázne", selected_len(s)),
            Self::Compare => "Porovnať".to_string(),
            Self::CrossRefs => crossrefs::button_label(s),
            Self::Copy => counted_label("Kopírovať", selected_len(s)),
        }
    }

    fn picture(self) -> &'static str {
        match self {
            Self::Listen => icon::PLAY,
            Self::AddToSermon => icon::PLUS,
            Self::Compare => icon::BESIDE,
            Self::CrossRefs => icon::LINKS,
            Self::Copy => icon::TWO,
        }
    }

    fn role(self) -> &'static str {
        match self {
            Self::Listen => "verse-listen",
            Self::AddToSermon => "verse-add-to-sermon",
            Self::Compare => "verse-compare",
            Self::CrossRefs => "verse-crossrefs",
            Self::Copy => "verse-copy",
        }
    }
}

/// Ordered by real use: the SNV counters (`GET /ui/usage`, 30/90/400 days
/// the same, 09.12.2026), the phone first — verse-copy 11, then
/// verse-add-to-sermon / verse-compare / verse-crossrefs 5 each, the tie
/// broken by the desktop (add to sermon 10, the others 0). Kopírovať first
/// also as the owner asked (#996). "Počúvať" (#1051) is new and LAST: owner
/// 09.12.2026, "pocuvat sa dostalo na prve miesto v podrzat vers menu!!!".
/// The bookmark is added in the Záložky sheet since #996, no longer here.
const VERSE_ACTIONS: [VerseAction; 5] = [
    VerseAction::Copy,
    VerseAction::AddToSermon,
    VerseAction::Compare,
    VerseAction::CrossRefs,
    VerseAction::Listen,
];

/// The selection's reference, and its text for the clipboard.
fn selection(s: Study) -> Option<(String, String)> {
    let verses = s.route.with(|route| route.verses)?;
    let wanted = s.place()?;
    s.chapter.with(|chapter| {
        let Chapter::Ready(place, text) = chapter else {
            return None;
        };
        if *place != wanted {
            return None;
        }
        let reference = verse_reference(&text.book, place.chapter, verses, &place.translation);
        let chosen = text
            .verses
            .iter()
            .filter(|verse| (verses.0..=verses.1).contains(&verse.verse))
            .map(|verse| (verse.verse, verse.text.as_str()));
        let copied = copy_text(chosen, &reference);
        Some((reference, copied))
    })
}

/// How many verses are selected.
fn selected_len(s: Study) -> Option<u16> {
    s.route.with(|route| route.verses).map(range_len)
}

/// The last verse of the route's chapter; `None` while another one is on
/// screen (a load), so nothing is bounded by the wrong chapter.
fn last_verse(s: Study) -> Option<u16> {
    if !reader::chapter_settled(s) {
        return None;
    }
    s.chapter.with(|chapter| match chapter {
        Chapter::Ready(_, text) => text.verses.last().map(|verse| verse.verse),
        _ => None,
    })
}

/// − / +: the selection's end, one verse back or on.
fn step_end(s: Study, delta: i32) {
    let route = s.route.get_untracked();
    let Some(verses) = route.verses else {
        return;
    };
    let Some(last) = leptos::prelude::untrack(|| last_verse(s)) else {
        return;
    };
    if let Some(range) = step_range_end(verses, delta, last) {
        nav::replace(s, route.with_verses(Some(range)));
    }
}

/// "3 verše" and the − / + of the end (#936).
#[component]
fn RangeRow(s: Study) -> impl IntoView {
    let count = move || selected_len(s).map(verse_count_text).unwrap_or_default();
    let at_start = move || {
        s.route
            .with(|route| route.verses.is_none_or(|(a, b)| a == b))
    };
    let at_end = move || {
        let verses = s.route.with(|route| route.verses);
        match (verses, last_verse(s)) {
            (Some((start, end)), Some(last)) => end >= range_limit(start, last),
            _ => true,
        }
    };
    view! {
        <div class="study-range" data-role="verse-range">
            <span class="study-range__count" data-role="verse-range-count">{count}</span>
            <button
                type="button"
                class="ws-button"
                data-role="verse-range-shrink"
                aria-label="O verš menej"
                disabled=at_start
                on:click=move |_| step_end(s, -1)
            >
                "− verš"
            </button>
            <button
                type="button"
                class="ws-button"
                data-role="verse-range-grow"
                aria-label="O verš viac"
                disabled=at_end
                on:click=move |_| step_end(s, 1)
            >
                "+ verš"
            </button>
        </div>
    }
}

/// The selection as a sermon passage. The route's chapter is the one on screen.
fn passage(s: Study) -> Option<SermonPassage> {
    let (verse_start, verse_end) = s.route.with_untracked(|route| route.verses)?;
    let place = s.place()?;
    Some(SermonPassage {
        translation: place.translation,
        book_code: place.book,
        chapter: place.chapter,
        verse_start,
        verse_end,
        text: None,
    })
}

/// Runs the action; `true` = it closed the sheet (a history step, so the
/// sheet stays on screen a moment longer and must not run it twice).
fn run(s: Study, action: VerseAction) -> bool {
    match action {
        VerseAction::Listen => audio::listen_from_selection(s),
        VerseAction::AddToSermon => {
            if let Some(passage) = passage(s) {
                add_to_sermon::add(s, passage);
            }
            false
        }
        VerseAction::Compare => {
            compare::open_from_selection(s);
            false
        }
        VerseAction::CrossRefs => {
            crossrefs::open(s);
            false
        }
        VerseAction::Copy => {
            let Some((_, text)) = selection(s) else {
                return false;
            };
            s.notice.set(Some(
                if copy_to_clipboard(&text) {
                    "Skopírované"
                } else {
                    "Kopírovanie zlyhalo"
                }
                .to_string(),
            ));
            nav::close_sheet(s);
            true
        }
    }
}

#[component]
pub(super) fn VerseActionsSheet(s: Study) -> impl IntoView {
    // An action that closes the sheet runs once: the close is a history step,
    // so a quick second tap would copy again and step back twice.
    let closing = StoredValue::new(false);
    audio::reload_config_if_failed(s);
    let title = Signal::derive(move || selection(s).map(|(label, _)| label).unwrap_or_default());
    view! {
        <Sheet s=s role="verse-actions" title=title>
            <RangeRow s=s />
            <p class="study-sheet__hint">
                "Ťukni na ďalší verš v texte — výber sa po neho rozšíri."
            </p>
            <div class="study-sheet__actions">
                {VERSE_ACTIONS
                    .into_iter()
                    .map(|action| {
                        view! {
                            <button
                                type="button"
                                class="ws-row study-do"
                                data-role=action.role()
                                disabled=move || action == VerseAction::Listen && audio::listen_blocked(s).is_some()
                                on:click=move |_| {
                                    if !closing.get_value() && run(s, action) {
                                        closing.set_value(true);
                                    }
                                }
                            >
                                {icon(action.picture())}
                                <span>{move || action.label(s)}</span>
                            </button>
                        }
                    })
                    .collect_view()}
            </div>
            // No dead button (#1051): a "Počúvať" that cannot read says why.
            {move || {
                audio::listen_blocked(s)
                    .map(|why| {
                        view! {
                            <p class="study-sheet__hint" data-role="verse-listen-why">
                                {why}
                            </p>
                        }
                    })
            }}
        </Sheet>
    }
}
