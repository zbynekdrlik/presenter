//! What helps the interpreter: tips from their prompter.

use presenter_core::interpreter_tips::{
    CreateTipResponse, DismissAllResponse, NewTipRequest, TipDto, TipsList,
};
use serde::{Deserialize, Serialize};

crate::endpoints! {
    ListTips = Get "/interpreter/tips" (ask: OfTips) => TipsList;
    /// The same tip twice in a short time is one; the answer says so.
    AddTip = Post "/interpreter/tips" (ask: NewTipRequest) => CreateTipResponse;
    DismissTip = Post "/interpreter/tips/{id}/dismiss" (at: i64) => TipDto;
    RestoreTip = Post "/interpreter/tips/{id}/restore" (at: i64) => TipDto;
    DismissAllTips = Post "/interpreter/tips/dismiss-all" () => DismissAllResponse;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TipScope {
    /// The interpreter's screen: those not hidden.
    #[default]
    Active,
    /// The prompter's page: every one of today.
    Today,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OfTips {
    pub scope: TipScope,
}
