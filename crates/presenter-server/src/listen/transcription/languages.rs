//! The spoken language each shown mic's session carries (#1031): the
//! interpreter's column shows only a foreign mic's text.
//!
//! The rule is core [`mic_language`] (the one `pulpit` ranks by): the
//! transcript's language, else the mic's configured one. The transcript
//! language here is what the mic was last known to speak TODAY: `pulpit`'s
//! map (`ListenService::spoken_languages`) forgets a mic whose session
//! stops (the cap, "off today"), but the column must not lose the text it
//! already showed mid-sermon. A mic no longer shown and every mic at a new
//! day are forgotten.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use presenter_core::listen::language::{mic_language, SpokenLanguage};
use presenter_core::listen::mics::{MicConfig, MicLanguage};

/// What each shown mic was last known to speak today.
#[derive(Debug, Default)]
pub(super) struct KnownLanguages {
    day: Option<NaiveDate>,
    by_mic: BTreeMap<String, SpokenLanguage>,
}

impl KnownLanguages {
    /// Each shown mic's spoken language for `today`, from `detected` (the
    /// mic tasks' map, newest), what was known today, else the configured
    /// language.
    pub(super) fn resolve(
        &mut self,
        today: NaiveDate,
        shown: &[String],
        published: &[MicConfig],
        detected: &BTreeMap<String, SpokenLanguage>,
    ) -> BTreeMap<String, Option<SpokenLanguage>> {
        if self.day != Some(today) {
            self.by_mic.clear();
            self.day = Some(today);
        }
        self.by_mic.retain(|mic, _| shown.contains(mic));
        for mic in shown {
            if let Some(language) = detected.get(mic) {
                let _previous = self.by_mic.insert(mic.clone(), *language);
            }
        }
        shown
            .iter()
            .map(|mic| {
                let configured = published
                    .iter()
                    .find(|m| &m.id == mic)
                    .map_or(MicLanguage::Off, |m| m.language);
                let known = self.by_mic.get(mic).copied();
                (mic.clone(), mic_language(known, configured))
            })
            .collect()
    }
}
