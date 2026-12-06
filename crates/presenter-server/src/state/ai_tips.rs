//! #1043: the operators' "AI tipy" switch ↔ the transcription's demand gate.
//! `listen.aiTips` (`{day, operators}`) is written only by
//! `PUT /bible/suggestions/tips`, under the listen save lock, with one
//! best-effort `settings_audit` row (the `listen.recorder` pattern), and read
//! at startup with the other transcription rows. An operator counts only on
//! the row's day, so every switch is off after midnight without a write. The
//! supervisor's demand view goes out as `LiveEvent::TranscriptionDemand` on
//! every change (one forwarding task, from `start_listen`).

use presenter_core::listen::ai_tips::{
    switch_tips, AiTipsRow, AiTipsSwitch, TranscriptionDemand, AI_TIPS_KEY,
};
use presenter_core::LiveEvent;
use presenter_persistence::SettingsAuditSource;

use super::AppState;
use crate::listen::transcription::demand::ScreenGuard;
use crate::listen::transcription::ASR_TARGET;

impl AppState {
    /// One open interpreter screen (a `/listen/ws` reader) until dropped.
    pub(crate) fn open_interpreter_screen(&self) -> ScreenGuard {
        ScreenGuard::open(self.listen.clone())
    }

    /// `GET /bible/suggestions/tips`: who needs the transcript now.
    pub(crate) fn transcription_demand(&self) -> TranscriptionDemand {
        self.listen.transcription().demand()
    }

    /// `PUT /bible/suggestions/tips`: one operator's switch, stored, applied,
    /// audited; answers after the supervisor decided on it (bounded).
    pub(crate) async fn set_ai_tips(
        &self,
        switch: AiTipsSwitch,
        actor: &str,
    ) -> anyhow::Result<TranscriptionDemand> {
        let save = self.listen.save_guard().await;
        let today = self.listen.today();
        let transcription = self.listen.transcription();
        let current = transcription.rows().ai_tips;
        let row: AiTipsRow = switch_tips(current.as_ref(), today, &switch)?;
        let before = self.repository.get_app_setting(AI_TIPS_KEY).await?;
        self.repository
            .set_app_setting(AI_TIPS_KEY, &serde_json::to_string(&row)?)
            .await?;
        let operators = row.operators.len();
        let after = serde_json::to_value(&row).unwrap_or_default();
        let generation = transcription.set_ai_tips(Some(row));
        tracing::info!(
            target: ASR_TARGET,
            operator = switch.operator_id.as_str(),
            enabled = switch.enabled,
            operators,
            actor,
            "AI tips switched"
        );
        self.audit_listen_setting(
            AI_TIPS_KEY,
            SettingsAuditSource::HttpSetter,
            before,
            after,
            actor,
        )
        .await;
        drop(save);
        self.listen.transcription_decided_on(generation).await;
        Ok(self.transcription_demand())
    }

    /// Forward every change of the demand view to `/live/ws` (from
    /// `start_listen`, never in validate mode).
    pub(super) fn spawn_demand_publisher(&self) {
        let state = self.clone();
        let mut changes = self.listen.transcription().demand_changes();
        tokio::spawn(async move {
            while changes.changed().await.is_ok() {
                let demand = changes.borrow_and_update().clone();
                state
                    .live_hub
                    .publish(LiveEvent::TranscriptionDemand { demand });
            }
        });
    }
}

#[cfg(test)]
mod tests;
