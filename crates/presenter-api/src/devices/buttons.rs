//! The buttons of Companion: whether Presenter lets them in, and on which port.

use presenter_core::FeatureFlags;
use serde::{Deserialize, Serialize};

crate::endpoints! {
    ReadButtons = Get "/settings/features" () => FeatureFlags;
    SetButtons = Post "/settings/features" (ask: Buttons) => FeatureFlags;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Buttons {
    pub companion_enabled: bool,
    /// None = as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub companion_port: Option<u16>,
}
