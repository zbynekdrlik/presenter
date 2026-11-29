//! The wire of an ordered wall change (#1009): what the Bible tablet sends
//! with a tap and what the server answers. The newest tap wins, whatever
//! order the requests arrive in (the rules: [`super::wall_order`]).
//!
//! Every time is the server's own clock, milliseconds since its start, and
//! only means something together with `server_id` (new for every start).

use serde::{Deserialize, Serialize};

/// How long after the tap its change may still be made. The page and the
/// server both hold it, each by its own clock.
pub const TAP_LIFETIME_MS: i64 = 10_000;
/// The longest measured time the server takes (10 minutes).
pub const MAX_REPORTED_MS: u32 = 600_000;
/// The highest attempt count the server takes.
pub const MAX_REPORTED_ATTEMPTS: u32 = 20;
/// The highest sequence number or time (exact in a JavaScript number too).
pub const MAX_TAP_NUMBER: u64 = (1 << 53) - 1;

const ID_LENGTHS: std::ops::RangeInclusive<usize> = 8..=40;

fn is_id(id: &str) -> bool {
    ID_LENGTHS.contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// One tap: a slide to show, or Clear. Sent as `tap` in the request body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallTap {
    /// Random, new for every page load.
    pub page_id: String,
    /// Increases with every tap of the page; a retry keeps its tap's number.
    pub seq: u64,
    /// The server start `tapped_after` is about; empty: none known yet.
    #[serde(default)]
    pub server_id: String,
    /// A server time the tap is PROVEN to come after: a lower bound, never an
    /// estimate. Negative: possibly before this start of the server.
    #[serde(default)]
    pub tapped_after: i64,
}

impl WallTap {
    /// Are these values a page can send?
    pub fn is_valid(&self) -> bool {
        is_id(&self.page_id)
            && (1..=MAX_TAP_NUMBER).contains(&self.seq)
            && (self.server_id.is_empty() || is_id(&self.server_id))
            && self.tapped_after.unsigned_abs() <= MAX_TAP_NUMBER
    }

    pub fn source(&self) -> TapSource {
        TapSource {
            page_id: self.page_id.clone(),
            seq: self.seq,
        }
    }
}

/// Which tap made a wall change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TapSource {
    pub page_id: String,
    pub seq: u64,
}

/// The newest wall change: `GET /bible/wall` and `LiveEvent::BibleWall`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallState {
    pub server_id: String,
    /// The server's time when it said this.
    pub now: u64,
    /// When the newest change was made; each change has its own, higher
    /// time. 0: none since the server started.
    pub changed_at: u64,
    /// The tap that made the change; `None` for every other source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<TapSource>,
}

/// How a tap ended on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TapOutcome {
    /// The server (its answer or its live event) confirmed it.
    Confirmed,
    /// The server refused it.
    Refused,
    /// No answer before its deadline, or an error.
    Failed,
    /// A newer tap replaced it before it was confirmed.
    Replaced,
}

impl TapOutcome {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Confirmed => "confirmed",
            Self::Refused => "refused",
            Self::Failed => "failed",
            Self::Replaced => "replaced",
        }
    }
}

/// The page's measurement of its previous tap, by its own monotonic clock.
/// Sent as `previousTap` next to `tap`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TapReport {
    /// The measured tap's number.
    pub seq: u64,
    /// From the tap to its end, all attempts together.
    pub round_trip_ms: u32,
    pub attempts: u32,
    pub outcome: TapOutcome,
}

impl TapReport {
    /// Is it a possible measurement of a tap before `tap`?
    pub fn is_valid_before(&self, tap: &WallTap) -> bool {
        self.seq >= 1
            && self.seq < tap.seq
            && self.round_trip_ms <= MAX_REPORTED_MS
            && (1..=MAX_REPORTED_ATTEMPTS).contains(&self.attempts)
    }
}

/// Why a tap was not applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TapRefusal {
    /// The page already made a newer change, or this very tap was applied
    /// and something else has changed the wall since. Final.
    Superseded,
    /// It is not proven newer than `other_changed_at`.
    NotNewest,
    /// It is not proven young enough.
    Expired,
    /// It is for another start of the server (or for none).
    OtherServer,
}

/// The answer to a request that carried a tap. Always HTTP 200: losing
/// against a newer change is a normal result, not an error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TapAnswer {
    /// The tap's change is on the wall.
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<TapRefusal>,
    pub server_id: String,
    /// The server's time when it answered.
    pub now: u64,
    /// The newest change (the tap's own one when applied).
    pub changed_at: u64,
    /// The newest change by anyone but this page. 0: none since the start.
    pub other_changed_at: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(page_id: &str, seq: u64) -> WallTap {
        WallTap {
            page_id: page_id.to_string(),
            seq,
            server_id: "server-1".to_string(),
            tapped_after: 7,
        }
    }

    #[test]
    fn only_a_short_plain_page_id_and_a_positive_number_are_valid() {
        assert!(tap("a1b2c3d4", 1).is_valid());
        assert!(tap("a1b2c3d4-e5f6", MAX_TAP_NUMBER).is_valid());
        for page_id in [
            "",
            "a1b2c3d",
            "a1b2c3d4\" x=\"1",
            "a1b2c3d4\n",
            "čučoriedka",
        ] {
            assert!(!tap(page_id, 1).is_valid(), "{page_id:?}");
        }
        assert!(tap(&"a".repeat(40), 1).is_valid());
        assert!(!tap(&"a".repeat(41), 1).is_valid());
        assert!(!tap("a1b2c3d4", 0).is_valid());
        assert!(!tap("a1b2c3d4", MAX_TAP_NUMBER + 1).is_valid());
    }

    #[test]
    fn the_server_id_is_empty_or_an_id_and_the_time_may_be_before_the_start() {
        for (server_id, valid) in [
            ("", true),
            ("server-1", true),
            ("x", false),
            ("a\nb", false),
        ] {
            let mut tap = tap("a1b2c3d4", 1);
            tap.server_id = server_id.to_string();
            assert_eq!(tap.is_valid(), valid, "{server_id:?}");
        }
        for (tapped_after, valid) in [(-10_000, true), (1 << 52, true), (i64::MIN, false)] {
            let mut tap = tap("a1b2c3d4", 1);
            tap.tapped_after = tapped_after;
            assert_eq!(tap.is_valid(), valid, "{tapped_after}");
        }
    }

    #[test]
    fn a_report_is_bounded_and_measures_an_earlier_tap() {
        let report = |seq, round_trip_ms, attempts| TapReport {
            seq,
            round_trip_ms,
            attempts,
            outcome: TapOutcome::Confirmed,
        };
        let now = tap("a1b2c3d4", 5);
        assert!(report(4, MAX_REPORTED_MS, MAX_REPORTED_ATTEMPTS).is_valid_before(&now));
        assert!(report(1, 0, 1).is_valid_before(&now));
        assert!(!report(0, 10, 1).is_valid_before(&now));
        assert!(!report(5, 10, 1).is_valid_before(&now));
        assert!(!report(4, MAX_REPORTED_MS + 1, 1).is_valid_before(&now));
        assert!(!report(4, 10, 0).is_valid_before(&now));
        assert!(!report(4, 10, MAX_REPORTED_ATTEMPTS + 1).is_valid_before(&now));
    }

    #[test]
    fn the_wire_is_camel_case_and_leaves_out_what_is_absent() {
        let wall = WallState {
            server_id: "server-1".to_string(),
            now: 10,
            changed_at: 9,
            source: None,
        };
        assert_eq!(
            serde_json::to_value(&wall).ok(),
            Some(serde_json::json!({ "serverId": "server-1", "now": 10, "changedAt": 9 }))
        );
        let answer = TapAnswer {
            applied: false,
            refusal: Some(TapRefusal::NotNewest),
            server_id: "server-1".to_string(),
            now: 10,
            changed_at: 9,
            other_changed_at: 8,
        };
        assert_eq!(
            serde_json::to_value(&answer).ok(),
            Some(serde_json::json!({
                "applied": false, "refusal": "notNewest", "serverId": "server-1",
                "now": 10, "changedAt": 9, "otherChangedAt": 8
            }))
        );
        let sent = r#"{"pageId":"a1b2c3d4","seq":3}"#;
        let tap: Option<WallTap> = serde_json::from_str(sent).ok();
        let read = tap.map(|tap| (tap.seq, tap.server_id, tap.tapped_after));
        assert_eq!(read, Some((3, String::new(), 0)));
    }
}
