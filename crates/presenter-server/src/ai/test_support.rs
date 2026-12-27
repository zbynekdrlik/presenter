//! An AI provider for the tests: a mock server's address.

use std::sync::Arc;

use presenter_ai::{Ai, Provider};

use super::{AiSettings, AI_SETTINGS};
use crate::state::AppState;

pub(crate) const KEY: &str = "test-key-not-real";
pub(crate) const MODEL: &str = "test/model";

pub(crate) fn ai_at(address: String) -> Ai {
    Ai::new(provider(address), Arc::default())
}

/// The same as the server's stored setting.
pub(crate) async fn use_ai_at(state: &AppState, address: String) {
    let settings = AiSettings::from(provider(address));
    let repository = state.repository();
    let stored = repository.store_setting(&AI_SETTINGS, &settings).await;
    stored.expect("AI settings stored");
}

fn provider(address: String) -> Provider {
    Provider::new(address, Some(KEY.to_string()), MODEL.to_string())
}
