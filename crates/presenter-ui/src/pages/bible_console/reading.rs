//! What the console reads: the passage that is ready, 150 ms after the target
//! last changed, and on a computer the chapter around it. An answer for an
//! older target is dropped (a slow church Wi-Fi must never put a stale verse in
//! front of the operator).

use std::cell::RefCell;
use std::rc::Rc;

use gloo_timers::callback::Timeout;
use leptos::prelude::*;
use presenter_api::bible::console::{PassageAsk, ResolvePassage};

use super::{stepping, Console, Preview};
use crate::api::call::call;
use crate::state::app_context::AppContext;
use crate::state::bible_console::resolve_request;
use crate::state::bible_deck::{chapter_ask, Chapter};

/// The wait after the last keystroke before the preview request (spec §7.2).
const PREVIEW_DELAY_MS: u32 = 150;

/// The request for the current target.
fn ask(c: Console) -> Option<PassageAsk> {
    let (target, main) = (c.target.get_untracked()?, c.main.get_untracked()?);
    let second = c.second.get_untracked();
    let limit = c.limit.get_untracked();
    let mut ask = resolve_request(&target, &main, second.as_deref(), limit);
    ask.device = Some(c.device());
    Some(ask)
}

/// Stored slides and a verse of the chapter beside need no request.
fn at_hand(c: Console, key: &str) -> Option<Preview> {
    if let Some(pick) = c.prepared.get_untracked() {
        return Some(Preview::Ready {
            key: key.to_string(),
            slides: pick.sermon.slides,
            index: pick.index,
            warning: None,
        });
    }
    // What was typed is always asked for: the server writes down how a
    // reference was understood.
    if !c.input.with_untracked(String::is_empty) {
        return None;
    }
    let verse = c.target.with_untracked(|target| target.as_ref()?.verse())?;
    let wanted = c.chapter_key.get_untracked()?;
    let slides = c.chapter.with_untracked(|chapter| {
        let chapter = chapter.as_ref()?;
        (chapter.key == wanted && !chapter.is_short).then(|| chapter.verse(verse))
    })?;
    (!slides.is_empty()).then(|| Preview::Ready {
        key: key.to_string(),
        slides,
        index: 0,
        warning: None,
    })
}

pub(super) fn setup_auto_preview(c: Console) {
    let ctx = use_ctx!(AppContext);
    let pending: Rc<RefCell<Option<Timeout>>> = Rc::new(RefCell::new(None));

    Effect::new(move |_| {
        let key = c.target_key.get();
        c.retry.track();
        // It was about what was ready before.
        c.show_error.set(None);
        let Some(key) = key else {
            pending.borrow_mut().take();
            c.preview.set(Preview::Empty);
            return;
        };
        let is_there = c.preview.with_untracked(|p| {
            !matches!(p, Preview::Failed { .. }) && p.key() == Some(key.as_str())
        });
        if is_there {
            return;
        }
        pending.borrow_mut().take();
        if let Some(ready) = at_hand(c, &key) {
            c.preview.set(ready);
            return;
        }
        let Some(mut ask) = ask(c) else {
            return;
        };
        ask.query = Some(c.input.get_untracked()).filter(|text| !text.trim().is_empty());
        c.preview.set(Preview::Loading { key: key.clone() });
        let timer = Timeout::new(PREVIEW_DELAY_MS, move || {
            leptos::task::spawn_local(async move {
                let answer = call(ResolvePassage, (), ask).await;
                if c.target_key.get_untracked().as_deref() != Some(key.as_str()) {
                    return;
                }
                c.preview.set(match answer {
                    Ok(resp) if !resp.slides.is_empty() => {
                        // #826: loaded without the secondary text (its remote
                        // source is down).
                        if let Some(warning) = resp.warning.as_deref() {
                            ctx.show_toast(warning, "error");
                        }
                        Preview::Ready {
                            key,
                            slides: resp.slides,
                            index: 0,
                            warning: resp.warning,
                        }
                    }
                    Ok(_) => failed(ctx, key, "Pre tento odkaz preklad nemá text".to_string()),
                    Err(e) => failed(ctx, key, format!("Náhľad sa nenačítal: {e}")),
                });
            });
        });
        *pending.borrow_mut() = Some(timer);
    });
}

/// A preview that did not load says so in its place and in a toast (spec §7.2).
fn failed(ctx: AppContext, key: String, message: String) -> Preview {
    ctx.show_toast(&message, "error");
    Preview::Failed { key, message }
}

/// The chapter, asked for once the passage is there, so the passage never waits
/// for it. A chapter that did not come leaves the passage's own cards.
pub(super) fn setup_chapter(c: Console) {
    let asked = StoredValue::new(None::<String>);
    Effect::new(move |_| {
        let wanted = c.chapter_key.get();
        let other = c.chapter.with_untracked(|chapter| {
            chapter.is_some() && chapter.as_ref().map(|chapter| &chapter.key) != wanted.as_ref()
        });
        if other {
            c.chapter.set(None);
        }
    });
    Effect::new(move |_| {
        // Every new target, so a chapter read without its second translation
        // is tried again.
        c.target_key.track();
        let is_ready = c.ready.get();
        let Some(key) = c.chapter_key.get().filter(|_| is_ready) else {
            return;
        };
        let is_there = c.chapter.with_untracked(|chapter| {
            let chapter = chapter.as_ref();
            chapter.is_some_and(|chapter| chapter.key == key && !chapter.is_short)
        });
        let is_on_its_way = asked.with_value(|asked| asked.as_ref() == Some(&key));
        let Some(ask) = ask(c).filter(|_| !is_there && !is_on_its_way) else {
            return;
        };
        asked.set_value(Some(key.clone()));
        c.is_reading.set(true);
        leptos::task::spawn_local(async move {
            let answer = call(ResolvePassage, (), chapter_ask(ask)).await;
            let is_last = asked.try_update_value(|asked| {
                if asked.as_ref() == Some(&key) {
                    *asked = None;
                }
                asked.is_none()
            });
            if is_last == Some(true) {
                c.is_reading.try_set(false);
            }
            // Asked for twice: the same chapter once more would only be new cards.
            let is_there = c.chapter.try_with_untracked(|chapter| {
                let chapter = chapter.as_ref();
                chapter.is_some_and(|chapter| chapter.key == key && !chapter.is_short)
            });
            let wanted = c.chapter_key.try_get_untracked().flatten();
            let is_wanted = wanted.as_ref() == Some(&key) && is_there == Some(false);
            match answer {
                Ok(read) if is_wanted => c.chapter.set(Some(Chapter {
                    key,
                    slides: read.slides,
                    is_short: read.warning.is_some(),
                })),
                Ok(_) => {}
                Err(err) => leptos::logging::log!("chapter {key}: {err}"),
            }
        });
    });
}

/// What an edited field or a new translation takes back from the console.
pub(super) fn setup_resets(c: Console) {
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
