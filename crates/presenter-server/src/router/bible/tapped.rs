//! The tap fields of a wall request (#1009): `tap` and `previousTap` in the
//! JSON body. A body without `tap` is an ordinary request, whatever else is
//! in it (these endpoints never read their body before).

use super::super::AppError;
use crate::state::bible::wall_tap::TappedRequest;
use presenter_core::bible::wall_tap::{TapReport, WallTap};
use serde_json::Value;

/// `Ok(None)`: an ordinary request. A `tap` that no page can have sent is a
/// 400: without its order it must not touch the wall. An impossible
/// measurement is only dropped, it never costs the verse.
pub(super) fn read_tap(body: &[u8], client_ip: String) -> Result<Option<TappedRequest>, AppError> {
    let Ok(Value::Object(mut fields)) = serde_json::from_slice(body) else {
        return Ok(None);
    };
    let tap = match fields.remove("tap") {
        None | Some(Value::Null) => return Ok(None),
        Some(tap) => serde_json::from_value::<WallTap>(tap)
            .ok()
            .filter(WallTap::is_valid)
            .ok_or_else(|| AppError::bad_request_message("Invalid tap"))?,
    };
    let sent = fields.remove("previousTap");
    let previous = sent
        .clone()
        .and_then(|report| serde_json::from_value::<TapReport>(report).ok())
        .filter(|report| report.is_valid_before(&tap));
    if sent.is_some() && previous.is_none() {
        tracing::debug!(page_id = %tap.page_id, seq = tap.seq, "impossible tap measurement dropped");
    }
    Ok(Some(TappedRequest {
        tap,
        previous,
        client_ip,
    }))
}
