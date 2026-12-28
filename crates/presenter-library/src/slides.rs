//! The slides of a song, and the stage layout a slide switches to (#515).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use presenter_api::library::slides::SlideTexts;
use presenter_core::slide::SlideValidationError;
use presenter_core::{
    PresentationId, Slide, SlideContent, SlideGroup, SlideId, SlideText, StageDisplayLayout, Tell,
};
use presenter_kit::{Refusal, Why};
use presenter_persistence::Repository;

use crate::slides_changed;
use crate::turns::{Turn, Turns};

#[cfg(test)]
mod tests;

/// One change of the slides of a song.
#[derive(Debug, Clone)]
pub enum Edit {
    /// A new slide; `None` or a place past the last one = at the end.
    Add {
        at: Option<u32>,
        texts: SlideTexts,
    },
    Write {
        slide: SlideId,
        texts: SlideTexts,
    },
    /// The copy comes right after it.
    Duplicate(SlideId),
    /// The last slide leaves an empty one behind.
    Delete(SlideId),
    /// All the slides of the song in their new order.
    Order(Vec<SlideId>),
    /// Copies of `slides`, together and in the order of the song, before the
    /// slide `before`; `None` = at the end. Never a number: another page may
    /// have moved the slides meanwhile (#558).
    Paste {
        slides: Vec<SlideId>,
        before: Option<SlideId>,
    },
}

/// The song after a stored edit. The stage may be showing it: whoever has this
/// brings the stage in line with it and says so with [`Edited::shown`]. The next
/// edit of the song waits for that, so two quick edits are shown in their order.
#[must_use = "the stage and the open pages still have the song as it was"]
pub struct Edited {
    pub song: PresentationId,
    pub slides: Vec<Slide>,
    tell: Tell,
    _turn: Turn,
}

impl Edited {
    /// The stage has it: now the open pages read the song again.
    pub fn shown(self) -> Vec<Slide> {
        (self.tell)(slides_changed(self.song));
        self.slides
    }
}

/// A slide and its new copy.
type Copied = (SlideId, SlideId);

#[derive(Clone)]
pub struct Slides {
    repository: Repository,
    turns: Turns,
    tell: Tell,
}

fn no_song() -> Refusal {
    Refusal::not_there("presentation not found")
}

fn no_slide() -> Refusal {
    Refusal::not_there("slide not found")
}

fn content(texts: SlideTexts) -> Result<SlideContent, Refusal> {
    let text = |sent: String| {
        SlideText::new(sent).map_err(|err: SlideValidationError| Refusal::unfit(err.to_string()))
    };
    let group = texts.group.as_deref().map(str::trim);
    let group = group.filter(|name| !name.is_empty()).map(SlideGroup::new);
    Ok(SlideContent::new(
        text(texts.main)?,
        text(texts.translation)?,
        text(texts.stage)?,
        group,
    ))
}

fn place(slides: &[Slide], id: SlideId) -> Result<usize, Refusal> {
    let place = slides.iter().position(|slide| slide.id == id);
    place.ok_or_else(no_slide)
}

/// Copies of `chosen` in the order of the song, before the slide that is `at`.
fn copy(slides: &mut Vec<Slide>, chosen: &HashSet<SlideId>, at: usize) -> Vec<Copied> {
    let chosen = slides.iter().filter(|slide| chosen.contains(&slide.id));
    let (copied, copies): (Vec<Copied>, Vec<Slide>) = chosen
        .map(|slide| {
            let copy = Slide::new(0, slide.content.clone());
            ((slide.id, copy.id), copy)
        })
        .unzip();
    slides.splice(at..at, copies);
    copied
}

/// `slides` as they are after `edit`, and which of them are new copies.
fn change(slides: &mut Vec<Slide>, edit: Edit) -> Result<Vec<Copied>, Refusal> {
    let mut copied = Vec::new();
    match edit {
        Edit::Add { at, texts } => {
            let at = at.and_then(|at| usize::try_from(at).ok());
            let at = at.unwrap_or(usize::MAX).min(slides.len());
            slides.insert(at, Slide::new(0, content(texts)?));
        }
        Edit::Write { slide, texts } => {
            let at = place(slides, slide)?;
            slides[at].content = content(texts)?;
        }
        Edit::Duplicate(slide) => {
            let after = place(slides, slide)? + 1;
            copied = copy(slides, &HashSet::from([slide]), after);
        }
        Edit::Delete(slide) => {
            slides.remove(place(slides, slide)?);
            if slides.is_empty() {
                slides.push(Slide::new(0, content(SlideTexts::default())?));
            }
        }
        Edit::Order(order) => *slides = ordered(slides, order)?,
        Edit::Paste {
            slides: chosen,
            before,
        } => {
            let here: HashSet<SlideId> = slides.iter().map(|slide| slide.id).collect();
            let chosen: HashSet<SlideId> = chosen.into_iter().collect();
            if chosen.is_empty() || !chosen.is_subset(&here) {
                return Err(Refusal::unfit("one or more slides no longer exist"));
            }
            let gone = |_| {
                let words = "the paste position no longer exists — refresh and try again";
                Refusal::new(Why::Stale, words)
            };
            let at = match before {
                Some(slide) => place(slides, slide).map_err(gone)?,
                None => slides.len(),
            };
            copied = copy(slides, &chosen, at);
        }
    }
    for (order, slide) in (0..).zip(slides.iter_mut()) {
        slide.order = order;
    }
    Ok(copied)
}

/// Another number of slides means that the song changed meanwhile, and the page
/// has to read it again.
fn ordered(slides: &[Slide], order: Vec<SlideId>) -> Result<Vec<Slide>, Refusal> {
    if order.len() != slides.len() {
        return Err(Refusal::new(Why::Stale, "slide order length mismatch"));
    }
    let mut left: HashMap<SlideId, Slide> = slides
        .iter()
        .map(|slide| (slide.id, slide.clone()))
        .collect();
    let mut taken = |id| {
        let slide = left.remove(&id);
        slide.ok_or_else(|| Refusal::unfit("unknown slide in reorder request"))
    };
    order.into_iter().map(&mut taken).collect()
}

impl Slides {
    pub(crate) fn new(repository: Repository, turns: Turns, tell: Tell) -> Self {
        Self {
            repository,
            turns,
            tell,
        }
    }

    async fn of(&self, song: PresentationId) -> anyhow::Result<Vec<Slide>> {
        let found = self.repository.fetch_presentation_detail(song).await?;
        let (_, _, song) = found.ok_or_else(no_song)?;
        Ok(song.slides)
    }

    /// # Errors
    /// The song or a slide is not there, the song changed meanwhile, or a text
    /// is too long.
    pub async fn edit(&self, song: PresentationId, edit: Edit) -> anyhow::Result<Edited> {
        let turn = self.turns.of(song).await;
        let mut slides = self.of(song).await?;
        let (written, deleted) = match &edit {
            Edit::Write { slide, .. } => (Some(*slide), None),
            Edit::Delete(slide) => (None, Some(*slide)),
            _ => (None, None),
        };
        let copied = change(&mut slides, edit)?;
        match written {
            Some(slide) => {
                let content = &slides[place(&slides, slide)?].content;
                let repository = &self.repository;
                repository
                    .update_slide_content(song, slide, content)
                    .await?;
            }
            None => {
                let repository = &self.repository;
                repository
                    .replace_presentation_slides(song, &slides)
                    .await?;
            }
        }
        // The edit is stored by now: a layout that failed must not fail it.
        for (slide, copy) in copied {
            if let Err(err) = self.copy_layout(song, slide, copy).await {
                tracing::warn!(?err, %slide, "the copy of a slide has no stage layout");
            }
        }
        if let Some(slide) = deleted {
            if let Err(err) = self.repository.clear_slide_stage_layout(slide).await {
                tracing::warn!(?err, %slide, "the stage layout of a deleted slide stays");
            }
        }
        Ok(Edited {
            song,
            slides,
            tell: Arc::clone(&self.tell),
            _turn: turn,
        })
    }

    async fn copy_layout(
        &self,
        song: PresentationId,
        slide: SlideId,
        copy: SlideId,
    ) -> anyhow::Result<()> {
        if let Some(code) = self.layout_of(slide).await? {
            let repository = &self.repository;
            repository.set_slide_stage_layout(song, copy, &code).await?;
        }
        Ok(())
    }

    /// The stage layout `slide` switches to when it is shown.
    ///
    /// # Errors
    /// The database.
    pub async fn layout_of(&self, slide: SlideId) -> anyhow::Result<Option<String>> {
        self.repository.get_slide_stage_layout(slide).await
    }

    /// Those of the song's slides that have one.
    ///
    /// # Errors
    /// The song is not there.
    pub async fn layouts(&self, song: PresentationId) -> anyhow::Result<HashMap<SlideId, String>> {
        self.of(song).await?;
        self.repository.list_slide_stage_layouts(song).await
    }

    /// `None`: the slide leaves the stage layout as it is.
    ///
    /// # Errors
    /// The song or the slide is not there, or
    /// [nobody can choose](StageDisplayLayout::chosen) the layout.
    pub async fn set_layout(
        &self,
        song: PresentationId,
        slide: SlideId,
        code: Option<&str>,
    ) -> anyhow::Result<()> {
        place(&self.of(song).await?, slide)?;
        match code {
            Some(code) => {
                let code = StageDisplayLayout::chosen(code)?.code;
                let repository = &self.repository;
                repository
                    .set_slide_stage_layout(song, slide, &code)
                    .await?;
            }
            None => self.repository.clear_slide_stage_layout(slide).await?,
        }
        tracing::info!(
            target: "presenter::stage::slide_layout",
            presentation_id = %song,
            slide_id = %slide,
            layout_code = code,
            "the stage layout of a slide was set"
        );
        Ok(())
    }
}
