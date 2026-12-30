//! A place's or a thing's photo captions and video titles in Slovak (#1117), laid over the
//! texts of other people where they are shown. Until a translation comes, and
//! when none does, a text is shown as its author wrote it: nothing here is
//! ever an error on the sheet.

use std::collections::BTreeMap;

use leptos::prelude::*;
use presenter_core::bible::place_story::{photo_caption, PlaceArticle};

use super::sheet_story::Held;
use super::subject::Subject;
use crate::state::read::Read;
use crate::state::study_place_story::{poll_delay_ms, MAX_POLLS};

/// The source text → Slovak, as far as it is known.
#[derive(Clone, Copy)]
pub(super) struct SlovakTexts(RwSignal<BTreeMap<String, String>>);

impl SlovakTexts {
    /// `raw` in Slovak, or as it is.
    pub(super) fn of(self, raw: &str) -> String {
        self.0
            .with(|texts| texts.get(raw.trim()).cloned())
            .unwrap_or_else(|| raw.to_string())
    }

    /// The caption worth showing under a photo.
    pub(super) fn caption(self, raw: &str) -> Option<String> {
        photo_caption(&self.of(raw)).map(str::to_string)
    }

    pub(super) fn any(self) -> bool {
        !self.0.with(BTreeMap::is_empty)
    }

    /// Add what came; `false` = the sheet is gone.
    fn add(self, came: BTreeMap<String, String>) -> bool {
        self.0
            .try_maybe_update(|texts| {
                let new = came
                    .iter()
                    .any(|(source, slovak)| texts.get(source) != Some(slovak));
                texts.extend(came);
                (new, ())
            })
            .is_some()
    }
}

/// The texts of `subject`, asked for again whenever its article comes or
/// is remade. A paid start waits for the settled article, so one call takes
/// all the texts.
pub(super) fn slovak_texts(subject: Subject, article: Held<PlaceArticle>) -> SlovakTexts {
    // `None` while the article is being made or remade.
    let settled = Memo::new(move |_| {
        article.with(|held| match held {
            Read::Underway => None,
            Read::Here(view) if view.running() => None,
            Read::Here(view) => Some(view.ready_at.clone().unwrap_or_default()),
            Read::Failed(_) => Some(String::new()),
        })
    });
    let texts = SlovakTexts(RwSignal::new(BTreeMap::new()));
    Effect::new(move |_| {
        let may_start = settled.with(Option::is_some);
        let subject = subject.clone();
        leptos::task::spawn_local(async move { bring(&subject, texts, may_start).await });
    });
    texts
}

/// Read the texts, start the missing ones, read again while a job runs. A
/// text that came into the article during a job is still missing after it:
/// then it is started too.
async fn bring(subject: &Subject, texts: SlovakTexts, may_start: bool) {
    let mut starts = if may_start { 2 } else { 0 };
    for attempt in 0..MAX_POLLS {
        let mut answer = subject.read_captions().await;
        if starts > 0 && matches!(&answer, Ok(view) if view.missing) {
            starts -= 1;
            answer = subject.start_captions().await;
        }
        let view = match answer {
            Ok(view) => view,
            Err(err) => {
                log::info!("captions in Slovak: {err:?}");
                return;
            }
        };
        if !texts.add(view.texts) || !view.running {
            return;
        }
        gloo_timers::future::TimeoutFuture::new(poll_delay_ms(attempt)).await;
    }
}
