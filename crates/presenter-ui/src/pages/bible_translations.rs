//! Which translations the Bible page works with: the choice of this browser over
//! that of the whole place, kept as soon as it changes, and the books of the
//! main one, which are the console's versification.

use leptos::prelude::*;
use presenter_api::bible::console::{
    Book, BooksAsk, ConsoleAsk, ListTranslations, ReadBooks, SavePreferences, StartConsole,
};
use presenter_core::BiblePreferencesDraft;

use crate::api::call::call;
use crate::api::ApiError;
use crate::state::bible::BibleState;
use crate::state::read::Read;
use crate::state::session::{get_persistent, set_persistent};

const MAIN: &str = "bibleMainTranslation";
/// Empty = somebody chose none; missing = nobody has chosen yet.
const SECOND: &str = "bibleSecondaryTranslation";

/// The books that came with the start of the console, and whose they are.
type FirstBooks = StoredValue<Option<(String, Vec<Book>)>>;

/// The main translation and the one under it.
type Choice = (Option<String>, Option<String>);

pub(super) fn load_translations(bs: BibleState) {
    // What was read or stored last. Only another choice than this one is somebody's
    // own and is kept (#1142); None = nothing was read.
    let known = StoredValue::new(None::<Choice>);
    let first_books = FirstBooks::new(None);
    Effect::new(move |_| {
        bs.choice_asked.track();
        if known.with_value(Option::is_some) {
            return;
        }
        leptos::task::spawn_local(async move {
            match read_choice(bs, first_books).await {
                Ok(()) => known.set_value(Some(choice_of(bs))),
                Err(err) => bs
                    .choice_read
                    .set(Read::Failed(err.told("Preklady sa nenačítali"))),
            }
        });
    });
    keep_choice(bs, known);
    read_books(bs, first_books);
}

fn choice_of(bs: BibleState) -> Choice {
    let main = bs.selected_translation.get_untracked();
    (main, bs.secondary_translation.get_untracked())
}

/// The choice of this browser wins, so two operators each have their own, and
/// "none" survives a reload (#701).
async fn read_choice(bs: BibleState, first_books: FirstBooks) -> Result<(), ApiError> {
    let own_main = get_persistent(MAIN).filter(|main| !main.is_empty());
    let ask = ConsoleAsk {
        translation: own_main.clone(),
    };
    // Both before anything is set: with a half of them the page would work with a
    // choice that nobody made.
    let start = call(StartConsole, (), ask).await?;
    let all = call(ListTranslations, (), ()).await?;
    // Before the translation is set: `read_books` looks for them then.
    if let (Some(code), Some(list)) = (start.books_translation, start.books) {
        first_books.set_value(Some((code, list)));
    }
    let kept = start.preferences;
    if kept.main_translation.is_some() {
        bs.selected_translation.set(kept.main_translation.clone());
    }
    if kept.secondary_translation.is_some() {
        let second = kept.secondary_translation.clone();
        bs.secondary_translation.set(second);
    }
    bs.character_limit.set(Some(kept.character_limit));
    bs.preferred_main.set(kept.preferred_main_or_default());
    bs.preferred_secondary
        .set(kept.preferred_secondary_or_default());
    if own_main.is_some() {
        bs.selected_translation.set(own_main);
    }
    if let Some(second) = get_persistent(SECOND) {
        let second = Some(second).filter(|second| !second.is_empty());
        bs.secondary_translation.set(second);
    }
    if bs.selected_translation.with_untracked(Option::is_none) {
        if let Some(first) = all.first() {
            bs.selected_translation.set(Some(first.code.clone()));
        }
    }
    bs.translations.set(all);
    Ok(())
}

/// A new choice is kept in this browser and at the server.
fn keep_choice(bs: BibleState, known: StoredValue<Option<Choice>>) {
    Effect::new(move || {
        bs.selected_translation.track();
        bs.secondary_translation.track();
        let now = choice_of(bs);
        if known.with_value(|known| known.as_ref().is_none_or(|known| *known == now)) {
            return;
        }
        known.set_value(Some(now.clone()));
        let (main, second) = now;
        if let Some(main) = main.as_deref() {
            set_persistent(MAIN, main);
        }
        set_persistent(SECOND, second.as_deref().unwrap_or_default());
        let draft = BiblePreferencesDraft {
            main_translation: main,
            secondary_translation: second,
            ..Default::default()
        };
        leptos::task::spawn_local(async move {
            if let Err(e) = call(SavePreferences, (), draft).await {
                web_sys::console::warn_1(&format!("auto-save preferences failed: {e:?}").into());
            }
        });
    });
}

fn read_books(bs: BibleState, first_books: FirstBooks) {
    let main = bs.selected_translation;
    Effect::new(move || {
        bs.choice_asked.track();
        let Some(code) = main.get() else {
            return;
        };
        leptos::task::spawn_local(async move {
            let first = first_books.try_update_value(Option::take).flatten();
            let first = first.filter(|(of, _)| *of == code);
            let list = match first {
                Some((_, list)) => list,
                None => {
                    let ask = BooksAsk {
                        translation: code.clone(),
                    };
                    match call(ReadBooks, (), ask).await {
                        Ok(list) => list,
                        Err(err) => {
                            if main.get_untracked().as_deref() == Some(code.as_str()) {
                                let words = err.told("Knihy prekladu sa nenačítali");
                                bs.choice_read.set(Read::Failed(words));
                            }
                            return;
                        }
                    }
                }
            };
            // Another one may have been chosen meanwhile: the last choice wins.
            if main.get_untracked().as_deref() != Some(code.as_str()) {
                return;
            }
            bs.books.set(list);
            // The last write: it says that the books are there (tests wait for it).
            bs.books_translation.set(Some(code));
            bs.choice_read.set(Read::Here(()));
        });
    });
}
