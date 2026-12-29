//! What the site chose for its Bible: the main and the second translation, the
//! ones on the console's rows and how much text a slide holds.

use presenter_core::bible::CHARACTER_LIMIT_RANGE;
use presenter_core::{BiblePreferences, BiblePreferencesDraft};
use presenter_kit::Refusal;
use presenter_persistence::StoredSetting;

use crate::Scripture;

const PREFERENCES: StoredSetting<BiblePreferences> = StoredSetting::json("bible-preferences");

/// How much text a slide is to hold, when a page or the AI says it.
///
/// # Errors
/// No slide can hold that little or that much.
pub fn slide_limit(letters: u32) -> Result<u32, Refusal> {
    let (least, most) = (CHARACTER_LIMIT_RANGE.start(), CHARACTER_LIMIT_RANGE.end());
    if CHARACTER_LIMIT_RANGE.contains(&letters) {
        return Ok(letters);
    }
    let words = format!("Slajd môže mať {least} až {most} znakov");
    Err(Refusal::unfit(words))
}

impl Scripture {
    pub async fn preferences(&self) -> anyhow::Result<BiblePreferences> {
        let stored = self.repository.setting(&PREFERENCES).await?;
        Ok(stored.unwrap_or_default())
    }

    /// Stores what the draft changes, one change after another: two quick saves
    /// of different fields keep both (#921). Answers the preferences before and
    /// after.
    ///
    /// # Errors
    /// The limit is refused ([`slide_limit`]), or they could not be read or stored.
    pub async fn change_preferences(
        &self,
        draft: BiblePreferencesDraft,
    ) -> anyhow::Result<(BiblePreferences, BiblePreferences)> {
        draft.character_limit.map(slide_limit).transpose()?;
        let _alone = self.changing_preferences.lock().await;
        let before = self.preferences().await?;
        let after = draft.apply(before.clone());
        self.repository.store_setting(&PREFERENCES, &after).await?;
        Ok((before, after))
    }
}
