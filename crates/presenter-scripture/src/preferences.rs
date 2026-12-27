//! What the site chose for its Bible: the main and the second translation, the
//! ones on the console's rows and how much text a slide holds.

use presenter_core::{BiblePreferences, BiblePreferencesDraft};
use presenter_persistence::StoredSetting;

use crate::Scripture;

const PREFERENCES: StoredSetting<BiblePreferences> = StoredSetting::json("bible-preferences");

impl Scripture {
    pub async fn preferences(&self) -> anyhow::Result<BiblePreferences> {
        let stored = self.repository.setting(&PREFERENCES).await?;
        Ok(stored.unwrap_or_default())
    }

    /// Stores what the draft changes and hands the result to `stored` before
    /// another change can come: two quick saves of different fields keep both
    /// (#921), and nobody hears of them in the other order. Answers the
    /// preferences before and after.
    pub async fn change_preferences(
        &self,
        draft: BiblePreferencesDraft,
        stored: impl FnOnce(&BiblePreferences),
    ) -> anyhow::Result<(BiblePreferences, BiblePreferences)> {
        let _alone = self.changing_preferences.lock().await;
        let before = self.preferences().await?;
        let after = draft.apply(before.clone());
        self.repository.store_setting(&PREFERENCES, &after).await?;
        stored(&after);
        Ok((before, after))
    }
}
