//! The songs, and what follows an edit of one: the stage may be showing it.

use presenter_core::{PresentationId, Slide};
use presenter_kit::to_the_end;
use presenter_library::{Edit, Edited, Songbook};

use super::AppState;

impl AppState {
    /// The songs, their slides and the playlists. An edit of slides goes through
    /// [`edit_song`](Self::edit_song).
    #[must_use]
    pub fn songbook(&self) -> &Songbook {
        &self.songbook
    }

    /// The song's slides after `edit`, whoever asked for it. The stage and the
    /// open pages have it then, also when the page that asked has left meanwhile.
    ///
    /// # Errors
    /// Nothing was stored.
    pub async fn edit_song(&self, song: PresentationId, edit: Edit) -> anyhow::Result<Vec<Slide>> {
        let state = self.clone();
        to_the_end(async move {
            let edited = state.songbook.slides.edit(song, edit).await?;
            Ok(state.show_edited(edited).await)
        })
        .await
    }

    /// The edit is stored by now, so what fails here is only logged: a page that
    /// heard of a failure would send the edit once more (#558).
    async fn show_edited(&self, edited: Edited) -> Vec<Slide> {
        let song = edited.song;
        let followed = [
            self.reconcile_stage_state_after_edit(song, &edited.slides)
                .await,
            self.broadcast_stage_snapshots().await,
        ];
        for err in followed.into_iter().filter_map(Result::err) {
            tracing::warn!(?err, presentation_id = %song, "the stage did not follow an edited song");
        }
        edited.shown()
    }
}

#[cfg(test)]
mod tests {
    use presenter_core::{Slide, SlideContent, SlideText};
    use presenter_library::Edit;
    use presenter_persistence::entities::slide as slide_entity;
    use sea_orm::{sea_query::Expr, ColumnTrait, EntityTrait, QueryFilter};

    use crate::state::AppState;

    fn slide(order: u32, main: &str) -> Slide {
        let text = |text: &str| SlideText::new(text).unwrap();
        let content = SlideContent::new(text(main), text(""), text(""), None);
        Slide::new(order, content)
    }

    /// #558: the slide on the stage cannot be read any more (a text too long,
    /// written past every check), so nothing can be sent to the stage. The edit
    /// of another song is stored and says so: a page that hears of a failure
    /// sends it once more.
    #[tokio::test]
    async fn an_edit_is_no_failure_when_the_stage_cannot_follow() {
        let state = AppState::in_memory().await.unwrap();
        let songs = &state.songbook().songs;
        let library = state.songbook().libraries.add("Library").await.unwrap().id;
        let on_stage = songs.add(library, "On stage", Some(vec![slide(0, "On stage")]));
        let on_stage = on_stage.await.unwrap().presentation;
        let current = on_stage.slides[0].id;
        state
            .update_stage_state(on_stage.id, current, None, None, None)
            .await
            .unwrap();
        slide_entity::Entity::update_many()
            .col_expr(
                slide_entity::Column::WorshipMain,
                Expr::value("x".repeat(5000)),
            )
            .filter(slide_entity::Column::Id.eq(current.to_string()))
            .exec(state.repository().connection())
            .await
            .unwrap();

        let slides = vec![slide(0, "A"), slide(1, "B")];
        let other = songs.add(library, "Other", Some(slides)).await.unwrap();
        let other = other.presentation;
        let edit = Edit::Duplicate(other.slides[0].id);
        let edited = state.edit_song(other.id, edit).await.unwrap();
        assert_eq!(edited.len(), 3);
        assert!(state.broadcast_stage_snapshots().await.is_err());
        let stored = songs.read(other.id).await.unwrap().unwrap();
        assert_eq!(stored.presentation.slides, edited);
    }
}
