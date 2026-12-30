//! What a page knows of Ableton. The operator's keys, the warning in the header, the
//! following of the song and the form in the settings read one state (#1142): the
//! keys and the form kept what they had read when the page opened, whoever switched
//! it since.

use leptos::prelude::*;
use presenter_api::devices::ableton::ReadSongPlayed;
use presenter_core::AbleSetStatusSnapshot;

use super::poll::Poll;

const REFRESH_MS: u32 = 2_000;

#[derive(Clone, Copy)]
pub struct Ableton {
    pub now: Poll<ReadSongPlayed>,
    /// As it was told last, and off until then. When the line comes back, the stage is told before
    /// the next answer is here, and the page must still follow it.
    pub listens: Memo<bool>,
    pub follows: Memo<bool>,
}

impl Default for Ableton {
    fn default() -> Self {
        let now = Poll::of(ReadSongPlayed);
        Self {
            now,
            listens: told_last(now, |status| status.enabled),
            follows: told_last(now, |status| status.follow_enabled),
        }
    }
}

impl Ableton {
    /// For as long as the page lives.
    pub fn keep_reading(self) {
        self.now.every(REFRESH_MS);
        // A memo is computed when somebody reads it. The keys are only under the
        // songs, and what was told while nobody looked must not be missed.
        Effect::new(move || {
            let _told = (self.listens.get(), self.follows.get());
        });
    }
}

fn told_last(now: Poll<ReadSongPlayed>, of: fn(&AbleSetStatusSnapshot) -> bool) -> Memo<bool> {
    Memo::new(move |before: Option<&bool>| {
        let told = now.known.with(|status| status.as_ref().map(of));
        told.or(before.copied()).unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(enabled: bool, follows: bool) -> AbleSetStatusSnapshot {
        serde_json::from_value(serde_json::json!({
            "enabled": enabled, "tracking": enabled, "followEnabled": follows, "host": "x",
            "httpPort": 80, "oscPort": 1, "libraryName": "L", "songPrefixLength": 3,
        }))
        .unwrap()
    }

    #[test]
    fn a_moment_without_the_server_switches_nothing_off() {
        let owner = Owner::new();
        owner.set();
        let ableton = Ableton::default();
        let shown = || {
            let is_known = ableton.now.known.with_untracked(Option::is_some);
            let (listens, follows) = (ableton.listens, ableton.follows);
            (is_known, listens.get_untracked(), follows.get_untracked())
        };
        assert_eq!(shown(), (false, false, false));

        ableton.now.told(status(true, true));
        assert_eq!(shown(), (true, true, true));
        ableton.now.known.set(None);
        assert_eq!(shown(), (false, true, true));
        ableton.now.told(status(false, true));
        assert_eq!(shown(), (true, false, true));
    }
}
