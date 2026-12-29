//! The one way from the Bible page to the wall: ZOBRAZIŤ, and a card, which
//! makes its slide the ready one first. A text corrected in Úprava goes there
//! from both.

use leptos::prelude::*;
use presenter_api::bible::console::BibleSlide;
use presenter_api::bible::prepared::SlideText;
use presenter_api::bible::wall::{ShowPreparedSlide, ShowSlide, ShownPrepared, SlideAsk, TapAsk};
use presenter_core::{BiblePresentationId, BibleSlideId, BibleSlideOutput};

use super::{stepping, Console, Preview};
use crate::api::call::call;
use crate::api::ApiError;
use crate::state::app_context::AppContext;
use crate::state::bible_console::trigger_request;
use crate::state::bible_deck::{aim_at, verse_target, Card};

/// Sends the ready slide to the wall, then makes the next part ready
/// (`stepping::advance_after_show`), so the next tap shows it. Over a preview
/// that failed it asks again: no tap is a dead one, the keyboard may be away.
pub(in crate::pages) fn show(c: Console, ctx: AppContext) {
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
    let slide = untrack(|| c.as_written(&slide));
    let mut request = trigger_request(&slide, &c.main.get_untracked().unwrap_or_default());
    request.source = Some("console".to_string());
    request.device = Some(c.device());
    c.showing.set(true);
    leptos::task::spawn_local(async move {
        match send_to_wall(stored, request).await {
            Ok(_) => {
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

/// Makes the card's slide the ready one; nothing goes to the wall. False when
/// it cannot be: a show is on its way and moves on from what is ready now, or
/// the card is the last one and the next is being read.
pub(in crate::pages) fn aim(c: Console, card: &Card) -> bool {
    if c.showing.get_untracked() {
        return false;
    }
    if let Some(at) = card.ready {
        if !c.ready.get_untracked() {
            return false;
        }
        c.preview.update(|p| {
            if let Preview::Ready { index, .. } = p {
                *index = at;
            }
        });
        c.at_end.set(false);
        return true;
    }
    let aimed = c.chapter.with_untracked(|chapter| {
        c.target
            .with_untracked(|target| aim_at(&card.slide, chapter.as_ref()?, target.as_ref()?))
    });
    let Some((target, slides, index)) = aimed else {
        return false;
    };
    stepping::aim(c, target);
    let Some(key) = c.target_key.get_untracked() else {
        return false;
    };
    c.preview.set(Preview::Ready {
        key,
        slides,
        index,
        warning: None,
    });
    true
}

/// Makes a verse of the chapter ready: out of the loaded chapter at once.
pub(in crate::pages) fn aim_verse(c: Console, verse: u16) {
    if c.showing.get_untracked() {
        return;
    }
    let slides = c
        .chapter
        .with_untracked(|chapter| chapter.as_ref().map(|chapter| chapter.verse(verse)));
    if let Some(slide) = slides.and_then(|slides| slides.into_iter().next()) {
        if aim(c, &Card { slide, ready: None }) {
            return;
        }
    }
    if let Some(target) = c.target.get_untracked() {
        stepping::aim(c, verse_target(&target, verse));
    }
}

/// A tap on a card.
pub(in crate::pages) fn tap(c: Console, ctx: AppContext, card: &Card) {
    if aim(c, card) {
        show(c, ctx);
    }
}

impl Console {
    /// The slide with the text corrected in Úprava, if there is one.
    pub(in crate::pages) fn as_written(self, slide: &BibleSlide) -> BibleSlide {
        let written = self.written.with(|all| all.get(&slide.id).cloned());
        let Some(text) = written else {
            return slide.clone();
        };
        let SlideText {
            bible_main,
            bible_translation,
            bible_main_reference,
            bible_translation_reference,
        } = text;
        BibleSlide {
            bible_main,
            bible_translation,
            bible_main_reference,
            bible_translation_reference,
            ..slide.clone()
        }
    }

    /// The slides that are ready, as they go to the wall.
    pub(in crate::pages) fn ready_slides(self) -> Vec<BibleSlide> {
        if !self.ready.get() {
            return Vec::new();
        }
        let slides = self.preview.with(|p| match p {
            Preview::Ready { slides, .. } => slides.clone(),
            _ => Vec::new(),
        });
        slides.iter().map(|slide| self.as_written(slide)).collect()
    }
}
