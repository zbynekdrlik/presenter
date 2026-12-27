//! A translation as typed (#850 §5.8): `KJV`, `seb`, `slk-seb`. Companion's
//! default has always been `KJV`, which no exact code matches.

use super::AppState;
use presenter_core::bible::resolver::resolve_translation_code;
use presenter_persistence::RepositoryError;

impl AppState {
    /// The listed translation code `input` names; `NotFound` (404) when none does.
    pub async fn resolve_translation(&self, input: &str) -> anyhow::Result<String> {
        let translations = self.list_bible_translations().await?;
        let listed: Vec<&str> = translations.iter().map(|t| t.code.as_str()).collect();
        let code = resolve_translation_code(input, &listed)
            .ok_or(RepositoryError::NotFound("bible translation not found"))?;
        Ok(code)
    }
}
