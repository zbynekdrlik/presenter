//! #852 C3-7: the guest transcription's three `app_settings` rows ↔ the
//! supervisor. `listen.transcription` (the paid switch, the guest mic, the
//! daily cap) and `listen.session` (today's choice) are written only by
//! `PUT /listen/transcription` / `PUT /listen/session`, under the listen save
//! lock; `listen.usage` is the meter's own row, written by the supervisor
//! through [`TranscriptionStore`]. All three are read at startup under the
//! same lock, before the supervisor starts (never in validate mode). The
//! store also gives the supervisor today's prepared references and active
//! šepkár terms for the Soniox context. A PUT answers after the supervisor
//! decided on the new rows (bounded), so its status shows what it caused.

use async_trait::async_trait;
use chrono::NaiveDate;
use presenter_api::interpreter::TipScope;
use presenter_core::bible::sermon::Document;
use presenter_core::listen::context::{context_terms, reference_term, ContextInputs};
use presenter_core::listen::transcription::{
    next_override, validate_transcription_change, SessionMode, SessionOverride,
    TranscriptionSetting, TranscriptionStatus, UsageRow, SESSION_KEY, TRANSCRIPTION_KEY, USAGE_KEY,
};
use presenter_persistence::{SettingsAuditSource, StoredSetting};

use super::ai_tips::AI_TIPS;
use super::AppState;
use crate::listen::providers::ProvidersReport;
use crate::listen::transcription::{read_context, TranscriptionStore, ASR_TARGET};

const TRANSCRIPTION: StoredSetting<TranscriptionSetting> = StoredSetting::json(TRANSCRIPTION_KEY);
const SESSION: StoredSetting<SessionOverride> = StoredSetting::json(SESSION_KEY);
const USAGE: StoredSetting<UsageRow> = StoredSetting::json(USAGE_KEY);

impl AppState {
    /// A stored row; absent or not readable (WARN) = `None`.
    async fn transcription_row<T>(&self, setting: &StoredSetting<T>) -> Option<T> {
        self.repository
            .setting_if_readable(setting)
            .await
            .unwrap_or_else(|err| {
                tracing::warn!(target: ASR_TARGET, key = setting.key(), error = %err, "a transcription row cannot be read — the default applies");
                None
            })
    }

    /// Load the three rows and the operators' AI tips (#1043) into the service
    /// (the caller holds the save lock).
    pub(super) async fn load_transcription_rows(&self) {
        let setting = self
            .transcription_row(&TRANSCRIPTION)
            .await
            .unwrap_or_default();
        let over = self.transcription_row(&SESSION).await;
        let usage = self.transcription_row(&USAGE).await;
        let tips = self.transcription_row(&AI_TIPS).await;
        let transcription = self.listen.transcription();
        transcription.load(setting, over);
        let _generation = transcription.set_ai_tips(tips);
        transcription.load_usage(usage, self.listen.today());
    }

    /// `PUT /listen/transcription`: validated against the stored row and the
    /// published mics (→ `TranscriptionValidationError`, 422), stored,
    /// applied, audited.
    pub(crate) async fn set_listen_transcription(
        &self,
        setting: TranscriptionSetting,
        actor: &str,
    ) -> anyhow::Result<TranscriptionStatus> {
        let save = self.listen.save_guard().await;
        // Nothing readable stored: the setting in use (the default) is the one before.
        let stored = self
            .repository
            .setting_if_readable(&TRANSCRIPTION)
            .await?
            .unwrap_or_else(|| self.listen.transcription().rows().setting);
        validate_transcription_change(&setting, Some(&stored), &self.listen.mics())?;
        let by = SettingsAuditSource::HttpSetter;
        let apply = || self.listen.transcription().set_setting(setting.clone());
        let generation = self
            .repository
            .change_setting(&TRANSCRIPTION, &setting, by, actor, apply)
            .await?;
        tracing::info!(
            target: ASR_TARGET,
            enabled = setting.enabled,
            guest_mic = setting.guest_mic.as_deref().unwrap_or(""),
            daily_cap_minutes = setting.daily_cap_minutes,
            actor,
            "guest transcription setting saved"
        );
        drop(save);
        self.listen.transcription_decided_on(generation).await;
        Ok(self.listen_status().transcription)
    }

    /// `PUT /listen/session`: today's choice (a start after the cap adds an
    /// hour to today's cap), stored, applied, audited.
    pub(crate) async fn set_listen_session(
        &self,
        mode: SessionMode,
        actor: &str,
    ) -> anyhow::Result<TranscriptionStatus> {
        let save = self.listen.save_guard().await;
        let today = self.listen.today();
        let transcription = self.listen.transcription();
        let current = transcription.rows().over;
        let row = next_override(
            current.as_ref(),
            today,
            mode,
            transcription.cap_reached(today),
        );
        let by = SettingsAuditSource::HttpSetter;
        let apply = || transcription.set_override(row.clone());
        let generation = self
            .repository
            .change_setting(&SESSION, &row, by, actor, apply)
            .await?;
        tracing::info!(
            target: ASR_TARGET,
            mode = ?mode,
            extra_minutes = row.extra_minutes,
            actor,
            "guest transcription: today's choice saved"
        );
        drop(save);
        self.listen.transcription_decided_on(generation).await;
        Ok(self.listen_status().transcription)
    }

    /// `POST /listen/providers/check` (#852 C7a), with the Soniox context a
    /// session starting now would get. `None` in validate mode: the
    /// schema probe never contacts a provider.
    pub(crate) async fn check_listen_providers(&self) -> anyhow::Result<Option<ProvidersReport>> {
        if !self.startup_mode().starts_integrations() {
            return Ok(None);
        }
        let state = self.clone();
        let today = self.listen.today();
        let context = async move { context_terms(&read_context(&state, today).await) };
        Ok(Some(self.listen.providers().check(context).await?))
    }

    /// The references of today's sermons, in the order of their texts.
    async fn todays_references(&self, today: NaiveDate) -> anyhow::Result<Vec<String>> {
        let mut refs = Vec::new();
        for id in self.repository.sermon_ids_on(today).await? {
            let Some(sermon) = self.repository.fetch_sermon(id).await? else {
                continue;
            };
            for place in Document::read(&sermon.text).places {
                let index = u8::try_from(place.book_number.saturating_sub(1)).unwrap_or(u8::MAX);
                let (first, last) = place.verses;
                let term = reference_term(index, place.chapter, Some(first), Some(last));
                if !term.is_empty() {
                    refs.push(term);
                }
            }
        }
        Ok(refs)
    }
}

#[allow(clippy::double_must_use)]
#[async_trait]
impl TranscriptionStore for AppState {
    async fn context_inputs(&self, today: NaiveDate) -> anyhow::Result<ContextInputs> {
        let prepared_refs = self.todays_references(today).await?;
        let tip_terms = self
            .interpreter_tips_list(TipScope::Active)
            .await?
            .tips
            .into_iter()
            .filter_map(|tip| tip.source_term)
            .collect();
        Ok(ContextInputs {
            prepared_refs,
            tip_terms,
        })
    }

    async fn save_usage(&self, row: UsageRow) -> anyhow::Result<()> {
        self.repository.store_setting(&USAGE, &row).await
    }
}

#[cfg(test)]
mod tests;
