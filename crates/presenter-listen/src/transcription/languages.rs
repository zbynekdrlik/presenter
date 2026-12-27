//! The spoken language each mic's session carries (#1031): the interpreter's
//! column shows only a foreign mic's text.
//!
//! It is what the mic was last known to speak TODAY by its own transcript:
//! `pulpit`'s map (`ListenService::spoken_languages`) forgets the mics when the
//! sessions stop (the cap, "off today"), but the column must not lose the text
//! it already showed mid-sermon. A new day forgets every mic.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use presenter_core::listen::language::SpokenLanguage;

/// What each mic was last known to speak today.
#[derive(Debug, Default)]
pub(super) struct KnownLanguages {
    day: Option<NaiveDate>,
    by_mic: BTreeMap<String, SpokenLanguage>,
}

impl KnownLanguages {
    /// Each mic's language for `today`: the newest one in `detected` (the mic
    /// tasks' map), else what was known today.
    pub(super) fn known(
        &mut self,
        today: NaiveDate,
        detected: &BTreeMap<String, SpokenLanguage>,
    ) -> &BTreeMap<String, SpokenLanguage> {
        if self.day != Some(today) {
            self.by_mic.clear();
            self.day = Some(today);
        }
        let newest = detected
            .iter()
            .map(|(mic, language)| (mic.clone(), *language));
        self.by_mic.extend(newest);
        &self.by_mic
    }
}
