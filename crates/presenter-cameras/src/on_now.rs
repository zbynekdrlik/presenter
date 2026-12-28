//! What the stage displays are to show, and what a page is told when it changes.

use presenter_core::{LiveEvent, VideoSource};

/// `None` = no source is on.
pub type Video = Option<OnStage>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnStage {
    pub source: VideoSource,
    pub picture: Picture,
}

/// Whether the picture of the source that is on comes. While it is tried again it
/// stays what it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picture {
    /// Its first start has not ended yet.
    Awaited,
    Comes,
    /// Its sender sends nothing (#448).
    Silent,
    /// No display watches it, so it is not received (#979). The first display that
    /// opens it starts it again.
    Parked,
    /// This server cannot receive it, and why.
    Failed(String),
}

impl Picture {
    /// The word for the pages; `None` = there is nothing to say yet.
    fn word(&self) -> Option<String> {
        match self {
            Self::Awaited | Self::Parked => None,
            Self::Comes => Some("connected".to_string()),
            Self::Silent => Some("no-signal".to_string()),
            Self::Failed(why) => Some(format!("failed: {why}")),
        }
    }
}

/// The messages that bring a page from the video `last` to `next`, in their
/// order; `None` = the page was told nothing yet.
#[must_use]
pub fn told(last: Option<&Video>, next: &Video) -> Vec<LiveEvent> {
    let Some(on) = next else {
        let off = !matches!(last, Some(None));
        return off
            .then_some(LiveEvent::NdiSourceDeactivated)
            .into_iter()
            .collect();
    };
    let before = last.and_then(Option::as_ref);
    let before = before.filter(|before| before.source.id == on.source.id);
    let mut told = Vec::new();
    if before.is_none() {
        told.push(LiveEvent::NdiSourceActivated {
            source_id: on.source.id.to_string(),
            ndi_name: on.source.ndi_name.clone(),
        });
    }
    if before.is_none_or(|before| before.picture != on.picture) {
        let status = on.picture.word();
        told.extend(status.map(|status| LiveEvent::NdiConnectionStatus { status }));
    }
    told
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{a_source, word};

    fn on(ndi_name: &str, picture: Picture) -> Video {
        let source = a_source(ndi_name, true);
        Some(OnStage { source, picture })
    }

    fn then(video: &Video, picture: Picture) -> Video {
        let source = video.clone()?.source;
        Some(OnStage { source, picture })
    }

    fn hears(last: Option<&Video>, next: &Video) -> Vec<String> {
        told(last, next).iter().map(word).collect()
    }

    const NOTHING: [&str; 0] = [];

    /// A page that opens is told everything there is, and that there is nothing.
    #[test]
    fn a_new_page_is_told_everything() {
        assert_eq!(hears(None, &None), ["off"]);
        let comes = on("HALL", Picture::Comes);
        assert_eq!(hears(None, &comes), ["on: HALL", "connected"]);
        let silent = on("HALL", Picture::Silent);
        assert_eq!(hears(None, &silent), ["on: HALL", "no-signal"]);
        let failed = on("HALL", Picture::Failed("no encoder".to_string()));
        assert_eq!(hears(None, &failed), ["on: HALL", "failed: no encoder"]);
        // Nobody knows whether these come.
        for unknown in [Picture::Awaited, Picture::Parked] {
            assert_eq!(hears(None, &on("HALL", unknown)), ["on: HALL"]);
        }
    }

    #[test]
    fn a_page_is_told_only_what_changed() {
        let comes = on("HALL", Picture::Comes);
        assert_eq!(hears(Some(&comes), &comes), NOTHING);
        assert_eq!(hears(Some(&None), &None), NOTHING);
        let silent = then(&comes, Picture::Silent);
        assert_eq!(hears(Some(&comes), &silent), ["no-signal"]);
        assert_eq!(hears(Some(&silent), &comes), ["connected"]);
        assert_eq!(hears(Some(&comes), &None), ["off"]);
        assert_eq!(hears(Some(&None), &comes), ["on: HALL", "connected"]);
    }

    /// The status belongs to the source: the next one says its own again.
    #[test]
    fn another_source_starts_from_the_beginning() {
        let (one, other) = (on("HALL", Picture::Comes), on("YARD", Picture::Comes));
        assert_eq!(hears(Some(&one), &other), ["on: YARD", "connected"]);
    }

    /// While nobody watched, the picture may have gone, so it is said again.
    #[test]
    fn a_source_that_is_woken_says_its_picture_again() {
        let parked = on("HALL", Picture::Parked);
        let comes = then(&parked, Picture::Comes);
        assert_eq!(hears(Some(&comes), &parked), NOTHING);
        assert_eq!(hears(Some(&parked), &comes), ["connected"]);
    }
}
