//! An AI text of a sheet (#1089, #1102): read it, start it at the first
//! opening, follow the job that makes it. Shared by the place and the person.

use std::future::Future;

use leptos::prelude::*;
use presenter_api::study::stories::{Story, StoryState};
use wasm_bindgen::JsValue;

use super::study_error;
use crate::api::ApiError;
use crate::state::study_place_story::{poll_delay_ms, stored_label, MAX_POLLS};

/// Why the sheet asks for its stories.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ask {
    /// The sheet opened: make one only when the server has none (the first tap).
    Open,
    /// "Skúsiť znova": also make one when the stored attempt failed with nothing kept.
    Retry,
    /// "Aktualizovať": remake it; the stored one stays shown meanwhile.
    Update,
}

pub(super) type Held<T> = RwSignal<Option<Result<Story<T>, String>>>;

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
pub(super) async fn follow<T, R, RF, S, SF>(target: Held<T>, read: R, start: S, ask: Ask)
where
    T: Clone + Send + Sync + 'static,
    R: Fn() -> RF,
    RF: Future<Output = Result<Story<T>, ApiError>>,
    S: Fn(bool) -> SF,
    SF: Future<Output = Result<Story<T>, ApiError>>,
{
    let first = match ask {
        Ask::Update => start(true).await,
        Ask::Open | Ask::Retry => match read().await {
            Ok(view) if view.state == StoryState::Missing => start(false).await,
            Ok(view)
                if ask == Ask::Retry && view.state == StoryState::Failed && view.body.is_none() =>
            {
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

/// "Uložené 17. 12. 2026 · model …", the device's own date.
pub(super) fn stored_line<T>(view: &Story<T>) -> Option<String> {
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
