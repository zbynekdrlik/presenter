//! A place's photo captions and video titles in Slovak (#1117), laid over the
//! texts of other people where they are shown. Until a translation comes, and
//! when none does, a text is shown as its author wrote it: nothing here is
//! ever an error on the sheet.

use std::collections::BTreeMap;

use leptos::prelude::*;
use presenter_core::bible::place_story::{photo_caption, CaptionTexts};

use crate::api::study::{load_captions, start_captions};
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

/// The texts of the place `id`. `settled` = `None` while its article is being
/// made; each new value (the article came, was remade) asks again. A paid
/// start waits for the settled article, so one call takes all the texts.
pub(super) fn slovak_texts(id: String, settled: Memo<Option<String>>) -> SlovakTexts {
    let texts = SlovakTexts(RwSignal::new(BTreeMap::new()));
    Effect::new(move |_| {
        let may_start = settled.with(Option::is_some);
        let id = id.clone();
        leptos::task::spawn_local(async move { bring(&id, texts, may_start).await });
    });
    texts
}

async fn bring(id: &str, texts: SlovakTexts, may_start: bool) {
    let mut answer = load_captions(id).await;
    if may_start && matches!(&answer, Ok(view) if view.missing) {
        if let Ok(view) = answer {
            if !texts.add(view.texts) {
                return;
            }
        }
        answer = start_captions(id).await;
    }
    for attempt in 0..MAX_POLLS {
        let running = match answer {
            Ok(CaptionTexts {
                running,
                texts: came,
                ..
            }) => texts.add(came) && running,
            Err(err) => {
                log::info!("captions in Slovak: {err:?}");
                false
            }
        };
        if !running {
            return;
        }
        gloo_timers::future::TimeoutFuture::new(poll_delay_ms(attempt)).await;
        answer = load_captions(id).await;
    }
}
