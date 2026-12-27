//! The buttons of Companion.

use axum::extract::State;
use presenter_api::devices::buttons::{ReadButtons, SetButtons};
use presenter_core::FeatureFlags;
use tracing::instrument;

use super::contract::Call;
use super::AppError;
use crate::state::AppState;

fn now(state: &AppState) -> FeatureFlags {
    FeatureFlags {
        companion_enabled: state.companion_enabled(),
        companion_port: state.companion_port(),
    }
}

#[instrument(skip_all)]
pub(super) async fn buttons(
    State(state): State<AppState>,
    _: Call<ReadButtons>,
) -> Result<FeatureFlags, AppError> {
    Ok(now(&state))
}

#[instrument(skip_all)]
pub(super) async fn set_buttons(
    State(state): State<AppState>,
    Call { ask, .. }: Call<SetButtons>,
) -> Result<FeatureFlags, AppError> {
    let port = ask.companion_port.unwrap_or_else(|| state.companion_port());
    if port == 0 {
        return Err(AppError::unprocessable(
            "companionPort must be between 1 and 65535",
        ));
    }
    state
        .set_companion_settings(ask.companion_enabled, port)
        .await?;
    Ok(now(&state))
}
