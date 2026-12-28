//! A song as it is drawn: the slide that is on, the one after it, the names.
//! Everything here is worked out from what was read, nothing is asked.

use std::collections::HashMap;
use std::sync::Arc;

use presenter_core::playlist::PlaylistEntryKind;
use presenter_core::{
    Playlist, PlaylistId, PresentationId, ResolvedSlide, SlideGroup, SlideId, SlideText,
    StageDisplaySlide, StagePlaylistEntry, StageState, UpcomingGroup,
};

use crate::playing::Reading;

#[cfg(test)]
mod tests;

/// How many groups the camera crew sees ahead.
const GROUPS_AHEAD: usize = 4;

/// A song as it was read from the songbook.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Song {
    pub(crate) id: PresentationId,
    pub(crate) name: String,
    pub(crate) library: String,
    /// Each with the group it belongs to.
    pub(crate) slides: Vec<ResolvedSlide>,
    /// The colours of its groups.
    pub(crate) colors: HashMap<String, String>,
    /// The songbook's number from before it was read.
    pub(crate) version: u64,
}

/// A playlist as it was read from the songbook.
#[derive(Debug, Clone)]
pub(crate) struct Listed {
    pub(crate) playlist: Playlist,
    pub(crate) version: u64,
}

/// What is on the stage. Without a song nothing is; a song without a slide is
/// its name over empty boxes (#566).
#[derive(Debug, Clone, Default)]
pub(crate) struct OnStage {
    pub(crate) song: Option<Arc<Song>>,
    pub(crate) slide: Option<SlideId>,
    pub(crate) playlist: Option<Arc<Listed>>,
    /// Which entry of the playlist it is: a song may be in it twice (#496).
    pub(crate) entry: Option<u32>,
}

impl OnStage {
    pub(crate) fn without_a_slide(song: Option<Arc<Song>>) -> Self {
        Self {
            song,
            ..Self::default()
        }
    }

    pub(crate) fn song_id(&self) -> Option<PresentationId> {
        self.song.as_ref().map(|song| song.id)
    }

    /// The slide that is on, as it is now.
    pub(crate) fn current(&self) -> Option<DrawnSlide> {
        let song = self.song.as_ref()?;
        song.slide_at(song.position(self.slide?)?)
    }

    /// As it is stored for the next start.
    pub(crate) fn place(&self) -> StageState {
        StageState {
            presentation_id: self.song_id(),
            current_slide_id: self.slide,
            playlist_id: self.playlist.as_ref().map(|listed| listed.playlist.id),
            active_entry_index: self.entry,
        }
    }

    /// The song was read again; `None` = it is gone, and goes off with its name.
    /// A slide that is gone goes off, the name stays. When all of them are gone
    /// the song was replaced as a whole, and the same words stay on.
    pub(crate) fn song_read(&mut self, song: Option<Arc<Song>>) {
        let Some(song) = song else {
            *self = Self::default();
            return;
        };
        self.slide = self.slide.and_then(|slide| {
            let is_there = song.position(slide).map(|_| slide);
            is_there.or_else(|| self.song.as_ref()?.replaced_by(&song, slide))
        });
        self.song = Some(song);
    }

    /// The playlist was read again; `None` = it is gone, the song stays.
    pub(crate) fn playlist_read(&mut self, playlist: Option<Arc<Listed>>) {
        self.entry = match (&self.playlist, &playlist) {
            (Some(before), Some(now)) => {
                let entry = self.entry;
                entry.map(|at| moved(&before.playlist, &now.playlist, at))
            }
            (None, Some(_)) => self.entry,
            (_, None) => None,
        };
        self.playlist = playlist;
    }

    /// `song` has the slide that is on and the one after it, both as they are
    /// here.
    pub(crate) fn same_slides_in(&self, song: &Song) -> bool {
        let shown = |song: &Song| {
            let drawn = song.draw(self.slide);
            (drawn.current, drawn.next)
        };
        self.song.as_deref().is_some_and(|own| {
            own.id == song.id && shown(own).0.is_some() && shown(own) == shown(song)
        })
    }
}

/// What the screens show of a song.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SongOnStage {
    pub presentation_id: Option<PresentationId>,
    /// Its whole name.
    pub presentation_name: Option<String>,
    pub library_name: Option<String>,
    /// The name over the slide: AbleSet's when it plays this song.
    pub name: Option<String>,
    pub number: Option<String>,
    pub next_name: Option<String>,
    pub current: Option<DrawnSlide>,
    pub next: Option<DrawnSlide>,
    /// The place of the slide in the song, from 1.
    pub position: Option<u32>,
    pub slides: Option<u32>,
    pub playlist: Option<PlaylistOnStage>,
    pub upcoming_groups: Vec<UpcomingGroup>,
    /// A song start waits for AbleSet (#1010): no song, and no name either.
    pub waits: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrawnSlide {
    pub id: SlideId,
    pub texts: StageDisplaySlide,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlaylistOnStage {
    pub id: PlaylistId,
    pub name: String,
    pub entries: Vec<StagePlaylistEntry>,
    pub active_entry: Option<u32>,
}

impl SongOnStage {
    /// The song's own name without its number, as the wall writes it.
    #[must_use]
    pub fn own_name(&self) -> String {
        let name = self.presentation_name.as_deref();
        name.map(without_number).unwrap_or_default()
    }
}

impl Song {
    pub(crate) fn position(&self, slide: SlideId) -> Option<usize> {
        self.slides.iter().position(|one| one.id == slide)
    }

    /// The slide of `song` with the words of `slide`, when it has none of the
    /// slides of this one. The nearest: a refrain is in it several times.
    fn replaced_by(&self, song: &Song, slide: SlideId) -> Option<SlideId> {
        if self
            .slides
            .iter()
            .any(|one| song.position(one.id).is_some())
        {
            return None;
        }
        let at = self.position(slide)?;
        let on = words(self.slides.get(at)?);
        let same = song.slides.iter().enumerate();
        let same = same.filter(|(_, one)| words(one) == on);
        let nearest = same.min_by_key(|(there, _)| there.abs_diff(at));
        nearest.map(|(_, one)| one.id)
    }

    fn slide_at(&self, at: usize) -> Option<DrawnSlide> {
        let slide = self.slides.get(at)?;
        let mut texts = StageDisplaySlide::from(slide);
        let group = texts.group.as_ref();
        texts.group_color = group.and_then(|group| self.colors.get(group).cloned());
        Some(DrawnSlide {
            id: slide.id,
            texts,
        })
    }

    /// Without a slide the boxes are empty and the groups ahead are those of
    /// the whole song.
    fn draw(&self, slide: Option<SlideId>) -> SongOnStage {
        let at = slide.and_then(|slide| self.position(slide));
        let ahead = at.map_or(0, |at| at + 1);
        let here = at.and_then(|at| group_of(self.slides.get(at)?));
        let count = |number: usize| u32::try_from(number).ok();
        SongOnStage {
            presentation_id: Some(self.id),
            presentation_name: Some(self.name.clone()),
            library_name: Some(self.library.clone()),
            current: at.and_then(|at| self.slide_at(at)),
            next: at.and_then(|at| self.slide_at(at + 1)),
            position: at.and_then(|at| count(at + 1)),
            slides: count(self.slides.len()),
            upcoming_groups: groups_ahead(self.slides.iter().skip(ahead), here),
            ..SongOnStage::default()
        }
    }
}

fn words(slide: &ResolvedSlide) -> [&SlideText; 3] {
    [&slide.main, &slide.translation, &slide.stage]
}

fn group_of(slide: &ResolvedSlide) -> Option<&str> {
    slide.effective_group.as_ref().map(SlideGroup::name)
}

/// `stage` with its names. A picture describes one song (#1010): AbleSet's
/// names are over it only while it is AbleSet's song, or nothing.
pub(crate) fn draw(stage: &OnStage, playing: &Reading) -> SongOnStage {
    let mut drawn = match &stage.song {
        Some(song) => song.draw(stage.slide),
        None => SongOnStage::default(),
    };
    let listed = stage.playlist.as_deref();
    drawn.playlist = listed.map(|listed| list(&listed.playlist, stage.song_id(), stage.entry));
    let next_in_playlist = drawn.playlist.as_ref().and_then(|playlist| {
        let song = stage.song_id()?;
        playlist.name_after(song)
    });
    let ours = playing.ours.as_ref().map(|song| song.id);
    let plays = playing.now.song.as_ref();
    match plays.filter(|_| stage.song.is_none() || stage.song_id() == ours) {
        Some(plays) => {
            drawn.number = number_of(&plays.name);
            drawn.name = Some(plays.name.clone());
            drawn.next_name = plays.next_name.clone().or(next_in_playlist);
        }
        None => {
            let own = drawn.presentation_name.as_deref();
            drawn.number = own.and_then(number_of);
            drawn.name = own.map(without_number);
            drawn.next_name = next_in_playlist;
        }
    }
    drawn
}

/// The names of the groups ahead without repeats, and without the group `here`
/// that goes on.
fn groups_ahead<'a>(
    slides: impl Iterator<Item = &'a ResolvedSlide>,
    here: Option<&'a str>,
) -> Vec<UpcomingGroup> {
    let mut last = here;
    let mut ahead = Vec::new();
    for group in slides.filter_map(group_of) {
        if last != Some(group) && ahead.len() < GROUPS_AHEAD {
            let name = group.to_string();
            ahead.push(UpcomingGroup { name });
        }
        last = Some(group);
    }
    ahead
}

/// Where the entry `at` of a playlist is after it was changed. One that is not
/// there any more keeps its number.
fn moved(before: &Playlist, now: &Playlist, at: u32) -> u32 {
    let entry = usize::try_from(at)
        .ok()
        .and_then(|at| before.entries.get(at));
    let there = entry.and_then(|entry| now.entries.iter().position(|one| one.id == entry.id));
    there.and_then(|at| u32::try_from(at).ok()).unwrap_or(at)
}

/// The entry of `song` at `at`, or the nearest one: whoever chose the slide may
/// have an older playlist.
fn entry_of(playlist: &Playlist, song: Option<PresentationId>, at: u32) -> Option<u32> {
    let song = song?;
    let entries = (0..).zip(&playlist.entries);
    let its = entries.filter(|(_, entry)| match &entry.kind {
        PlaylistEntryKind::Presentation {
            presentation_id, ..
        } => *presentation_id == song,
        PlaylistEntryKind::Separator { .. } => false,
    });
    let nearest = its.min_by_key(|(there, _)| at.abs_diff(*there));
    nearest.map(|(there, _)| there)
}

fn list(
    playlist: &Playlist,
    song: Option<PresentationId>,
    chosen_entry: Option<u32>,
) -> PlaylistOnStage {
    let active_entry = chosen_entry.and_then(|at| entry_of(playlist, song, at));
    let entries = (0..).zip(&playlist.entries);
    let entries = entries.map(|(at, entry)| match &entry.kind {
        PlaylistEntryKind::Presentation {
            presentation_id,
            presentation_name,
        } => {
            // Without the entry (AbleSet, Companion) every occurrence is it.
            let this = active_entry.is_none_or(|active| active == at);
            let name = presentation_name.as_deref().unwrap_or_default();
            StagePlaylistEntry {
                name: without_number(name),
                presentation_id: Some(*presentation_id),
                is_active: this && song == Some(*presentation_id),
                entry_type: "presentation".to_string(),
            }
        }
        PlaylistEntryKind::Separator { name } => StagePlaylistEntry {
            name: name.clone(),
            presentation_id: None,
            is_active: false,
            entry_type: "separator".to_string(),
        },
    });
    PlaylistOnStage {
        id: playlist.id,
        name: playlist.name.clone(),
        entries: entries.collect(),
        active_entry,
    }
}

impl PlaylistOnStage {
    /// The song right after `song`; `None` when a separator comes.
    fn name_after(&self, song: PresentationId) -> Option<String> {
        let active = self.active_entry.and_then(|at| usize::try_from(at).ok());
        let mut entries = self.entries.iter();
        let first = || entries.position(|entry| entry.presentation_id == Some(song));
        let at = active.or_else(first)?;
        let next = self.entries.get(at + 1)?;
        let named = next.presentation_id.is_some() && !next.name.is_empty();
        named.then(|| next.name.clone())
    }
}

/// "042 Amazing Grace" is number 042 with the name Amazing Grace.
fn split_number(name: &str) -> Option<(&str, &str)> {
    let name = name.trim_start();
    let (number, rest) = name.split_at_checked(3)?;
    let numbered = number.bytes().all(|digit| digit.is_ascii_digit())
        && rest.starts_with(|next: char| next.is_ascii_whitespace());
    numbered.then(|| (number, rest.trim_start()))
}

fn number_of(name: &str) -> Option<String> {
    split_number(name).map(|(number, _)| number.to_string())
}

fn without_number(name: &str) -> String {
    let name = split_number(name).map_or(name.trim_start(), |(_, name)| name);
    name.to_string()
}
