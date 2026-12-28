//! A change of the number or order of the slides, which the server answers with
//! all of them. (The texts of a slide are saved by `state/slide_saves.rs`.)
//!
//! Answers can come in another order than the changes were made.
//! `OperatorState::slide_edit_seq` rises with every change as it is sent and as
//! it is answered; an answer older than the newest change is not taken over as
//! it is (#515, #552).

use std::collections::HashMap;
use std::future::Future;

use leptos::prelude::*;
use presenter_core::{PresentationId, Slide, SlideId};

use crate::api::ApiError;
use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;
use crate::state::slide_fields::{save_what_is_typed, show_song, Typing};
use crate::state::slide_saves::{with_unsent, SlideSaves};

/// `song` is the one the slide list shows.
pub(super) fn is_shown(ctx: AppContext, song: PresentationId) -> bool {
    let shown = ctx.selected_presentation;
    shown.with_untracked(|shown| shown.as_ref().is_some_and(|shown| shown.id == song))
}

/// Sends a change of the number or order of the slides and shows its answer.
/// `Err` holds what the server said.
pub(super) async fn change_slides(
    ctx: AppContext,
    op: OperatorState,
    song: PresentationId,
    change: impl Future<Output = Result<Vec<Slide>, ApiError>>,
) -> Result<(), ApiError> {
    op.slide_edit_seq.update(|seq| *seq += 1);
    let sent_at = op.slide_edit_seq.get_untracked();
    let answer = change.await;
    let is_newest = op.slide_edit_seq.get_untracked() == sent_at;
    op.slide_edit_seq.update(|seq| *seq += 1);
    let slides = answer?;
    // Another song may be open by now; these slides are not its (#558, #853).
    if !is_shown(ctx, song) {
        return Ok(());
    }
    save_what_is_typed(ctx, op);
    let typing = Typing::now();
    if is_newest {
        show_slides(ctx, slides);
    } else {
        show_older_answer(ctx, op, song, slides).await;
    }
    if let Some(typing) = typing {
        typing.go_back();
    }
    Ok(())
}

fn show_slides(ctx: AppContext, slides: Vec<Slide>) {
    ctx.selected_presentation.update(|shown| {
        if let Some(mut song) = shown.take() {
            song.slides = slides;
            *shown = Some(with_unsent(ctx.slide_saves, song));
        }
    });
}

/// An answer from before the newest change (#556). The same slides: only their
/// order is taken over, their texts here are newer. Other slides: the song is
/// read again, after what is being saved is saved.
async fn show_older_answer(
    ctx: AppContext,
    op: OperatorState,
    song: PresentationId,
    answered: Vec<Slide>,
) {
    let shown = ctx.selected_presentation.with_untracked(|shown| {
        let slides = shown.as_ref().map(|shown| shown.slides.clone());
        slides.unwrap_or_default()
    });
    match in_order_of(shown, &answered) {
        Some(slides) => show_slides(ctx, slides),
        None => {
            read_again(ctx, op, song).await;
        }
    }
}

/// The open song as the server has it now, unless something was changed
/// meanwhile or another song was opened. Answers whether it is shown.
pub(super) async fn read_again(ctx: AppContext, op: OperatorState, song: PresentationId) -> bool {
    let read = SlideSaves { ctx, op }.read_song(song).await;
    let Ok(Some(read)) = read else {
        return false;
    };
    let is_open = is_shown(ctx, song);
    if is_open {
        show_song(ctx, op, read.presentation);
    }
    is_open
}

/// `slides` in the order of `answered`; `None` when the two are not the same
/// slides.
fn in_order_of(slides: Vec<Slide>, answered: &[Slide]) -> Option<Vec<Slide>> {
    if slides.len() != answered.len() {
        return None;
    }
    let mut by_id: HashMap<SlideId, Slide> = slides.into_iter().map(|s| (s.id, s)).collect();
    answered.iter().map(|s| by_id.remove(&s.id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::{SlideContent, SlideText};

    fn slide(main: &str) -> Slide {
        let empty = || SlideText::new("").unwrap();
        let main = SlideText::new(main).unwrap();
        Slide::new(0, SlideContent::new(main, empty(), empty(), None))
    }

    #[test]
    fn an_older_answer_gives_the_order_and_the_texts_stay() {
        let (a, b) = (slide("a, práve prepísané"), slide("b"));
        let answered = [b.clone(), slide("a").with_id(a.id)];
        let shown = in_order_of(vec![a.clone(), b.clone()], &answered).unwrap();
        assert_eq!(shown, [b, a]);
    }

    #[test]
    fn an_older_answer_with_other_slides_is_not_taken_over() {
        let (a, b) = (slide("a"), slide("b"));
        let added = [a.clone(), b.clone(), slide("c")];
        assert_eq!(in_order_of(vec![a.clone(), b.clone()], &added), None);
        assert_eq!(in_order_of(vec![a.clone(), b], &[a, slide("c")]), None);
    }
}
