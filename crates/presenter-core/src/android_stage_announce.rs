//! A stage display announces itself (#1062).
//!
//! A TV that gets a new address from the router used to stay dead until
//! someone edited its Android row by hand: the launcher dials the row's fixed
//! `host`. The stage page already tells the server who it is — its persistent
//! `client_id` (localStorage of the TV's WebView, origin = the server, so it
//! survives the TV's own address change) in every `StagePresence` — and the
//! server knows the real peer address (#793/#990). This module joins the two:
//! given one announcement (`client_id` from `ip`), it decides what happens to
//! the Android rows. Pure: the caller resolves each row's host and says which
//! ids have a live connection.
//!
//! The rules:
//! 1. a row BOUND to this id: same address → [`AnnounceAction::Seen`], a new
//!    IPv4 address → [`AnnounceAction::Move`] (the row's host becomes it);
//! 2. an id bound to NO row binds to exactly one row whose host resolves to
//!    this address and which is unbound — or whose bound id has no live
//!    connection (a TV whose app data was cleared got a new id) →
//!    [`AnnounceAction::Bind`];
//! 3. everything else is [`AnnounceAction::Ignore`]: a foreign id never moves
//!    or steals a row.

use std::net::IpAddr;

use crate::id::AndroidStageDisplayId;

/// One Android row as the rule sees it.
#[derive(Debug, Clone, Copy)]
pub struct AnnounceRow<'a> {
    pub id: AndroidStageDisplayId,
    pub host: &'a str,
    pub device_id: Option<&'a str>,
    /// The addresses `host` resolves to; `None` when it did not resolve.
    pub host_addrs: Option<&'a [IpAddr]>,
}

/// What one announcement does to the rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnnounceAction {
    /// The bound display is where its row says: refresh the announcement only.
    Seen { display: AndroidStageDisplayId },
    /// The bound display moved: its row's host becomes `to`.
    Move {
        display: AndroidStageDisplayId,
        from: String,
        to: String,
    },
    /// This id becomes the row's identity (the page connected from its host).
    Bind { display: AndroidStageDisplayId },
    /// Nothing changes, with the reason (for the DEBUG line).
    Ignore(&'static str),
}

/// Decide what one announcement (`client_id` connecting from `ip`) does.
/// `is_live` says whether an id has a live stage connection right now.
pub fn decide_announce(
    rows: &[AnnounceRow<'_>],
    client_id: &str,
    ip: IpAddr,
    is_live: impl Fn(&str) -> bool,
) -> AnnounceAction {
    let ip = ip.to_canonical();
    let resolves_here = |row: &AnnounceRow<'_>| {
        row.host_addrs
            .is_some_and(|addrs| addrs.iter().any(|addr| addr.to_canonical() == ip))
    };
    if let Some(row) = rows.iter().find(|row| row.device_id == Some(client_id)) {
        if resolves_here(row) {
            return AnnounceAction::Seen { display: row.id };
        }
        if row.host_addrs.is_none() && !is_ip_literal(row.host) {
            // A name that does not resolve right now proves nothing.
            return AnnounceAction::Ignore("bound row's host does not resolve");
        }
        if !ip.is_ipv4() {
            return AnnounceAction::Ignore("new address is not IPv4");
        }
        return AnnounceAction::Move {
            display: row.id,
            from: row.host.to_string(),
            to: ip.to_string(),
        };
    }
    let mut candidates = rows
        .iter()
        .filter(|row| resolves_here(row) && row.device_id.is_none_or(|bound| !is_live(bound)));
    match (candidates.next(), candidates.next()) {
        (Some(row), None) => AnnounceAction::Bind { display: row.id },
        (Some(_), Some(_)) => AnnounceAction::Ignore("several rows point at this address"),
        (None, _) => AnnounceAction::Ignore("no free row points at this address"),
    }
}

fn is_ip_literal(host: &str) -> bool {
    host.trim().parse::<IpAddr>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn row<'a>(
        id: AndroidStageDisplayId,
        host: &'a str,
        device_id: Option<&'a str>,
        addrs: &'a [IpAddr],
    ) -> AnnounceRow<'a> {
        AnnounceRow {
            id,
            host,
            device_id,
            host_addrs: Some(addrs),
        }
    }

    const NOBODY_LIVE: fn(&str) -> bool = |_| false;

    #[test]
    fn bound_display_from_its_own_address_is_only_seen() {
        let id = AndroidStageDisplayId::new();
        let addrs = [ip("10.77.8.86")];
        let rows = [row(id, "10.77.8.86", Some("tv-a"), &addrs)];
        assert_eq!(
            decide_announce(&rows, "tv-a", ip("10.77.8.86"), NOBODY_LIVE),
            AnnounceAction::Seen { display: id }
        );
    }

    #[test]
    fn bound_display_from_a_new_address_moves_its_row() {
        let id = AndroidStageDisplayId::new();
        let addrs = [ip("10.77.8.86")];
        let rows = [row(id, "10.77.8.86", Some("tv-a"), &addrs)];
        assert_eq!(
            decide_announce(&rows, "tv-a", ip("10.77.8.101"), NOBODY_LIVE),
            AnnounceAction::Move {
                display: id,
                from: "10.77.8.86".into(),
                to: "10.77.8.101".into(),
            }
        );
    }

    #[test]
    fn an_ipv4_mapped_peer_is_compared_and_stored_as_ipv4() {
        let id = AndroidStageDisplayId::new();
        let addrs = [ip("10.77.8.86")];
        let rows = [row(id, "10.77.8.86", Some("tv-a"), &addrs)];
        assert_eq!(
            decide_announce(&rows, "tv-a", ip("::ffff:10.77.8.86"), NOBODY_LIVE),
            AnnounceAction::Seen { display: id }
        );
        assert_eq!(
            decide_announce(&rows, "tv-a", ip("::ffff:10.77.8.9"), NOBODY_LIVE),
            AnnounceAction::Move {
                display: id,
                from: "10.77.8.86".into(),
                to: "10.77.8.9".into(),
            }
        );
    }

    #[test]
    fn a_foreign_id_never_moves_or_steals_a_bound_row() {
        let id = AndroidStageDisplayId::new();
        let addrs = [ip("10.77.8.86")];
        let rows = [row(id, "10.77.8.86", Some("tv-a"), &addrs)];
        // From another address: nothing.
        assert!(matches!(
            decide_announce(&rows, "intruder", ip("10.77.8.50"), |_| true),
            AnnounceAction::Ignore(_)
        ));
        // Even from the row's own address while the bound TV is live.
        assert!(matches!(
            decide_announce(&rows, "intruder", ip("10.77.8.86"), |_| true),
            AnnounceAction::Ignore(_)
        ));
    }

    #[test]
    fn first_connection_from_the_rows_host_binds_it() {
        let id = AndroidStageDisplayId::new();
        let other = AndroidStageDisplayId::new();
        let addrs = [ip("10.77.8.86")];
        let other_addrs = [ip("10.77.8.87")];
        let rows = [
            row(other, "10.77.8.87", None, &other_addrs),
            row(id, "sd1.lan", None, &addrs),
        ];
        assert_eq!(
            decide_announce(&rows, "tv-a", ip("10.77.8.86"), NOBODY_LIVE),
            AnnounceAction::Bind { display: id }
        );
    }

    #[test]
    fn an_unbound_id_from_an_unknown_address_binds_nothing() {
        let id = AndroidStageDisplayId::new();
        let addrs = [ip("10.77.8.86")];
        let rows = [row(id, "10.77.8.86", None, &addrs)];
        assert!(matches!(
            decide_announce(&rows, "tv-a", ip("10.77.8.99"), NOBODY_LIVE),
            AnnounceAction::Ignore(_)
        ));
    }

    #[test]
    fn a_new_id_from_the_rows_host_rebinds_only_when_the_old_one_is_gone() {
        let id = AndroidStageDisplayId::new();
        let addrs = [ip("10.77.8.86")];
        let rows = [row(id, "10.77.8.86", Some("old"), &addrs)];
        assert_eq!(
            decide_announce(&rows, "new", ip("10.77.8.86"), |_| false),
            AnnounceAction::Bind { display: id }
        );
        assert!(matches!(
            decide_announce(&rows, "new", ip("10.77.8.86"), |bound| bound == "old"),
            AnnounceAction::Ignore(_)
        ));
    }

    #[test]
    fn two_free_rows_on_one_address_bind_neither() {
        let addrs = [ip("10.77.8.86")];
        let rows = [
            row(AndroidStageDisplayId::new(), "10.77.8.86", None, &addrs),
            row(AndroidStageDisplayId::new(), "10.77.8.86", None, &addrs),
        ];
        assert!(matches!(
            decide_announce(&rows, "tv-a", ip("10.77.8.86"), NOBODY_LIVE),
            AnnounceAction::Ignore(_)
        ));
    }

    #[test]
    fn a_bound_name_that_does_not_resolve_is_left_alone() {
        let id = AndroidStageDisplayId::new();
        let rows = [AnnounceRow {
            id,
            host: "sd1.lan",
            device_id: Some("tv-a"),
            host_addrs: None,
        }];
        assert!(matches!(
            decide_announce(&rows, "tv-a", ip("10.77.8.101"), NOBODY_LIVE),
            AnnounceAction::Ignore(_)
        ));
    }

    #[test]
    fn a_bound_display_on_ipv6_is_not_moved() {
        let id = AndroidStageDisplayId::new();
        let addrs = [ip("10.77.8.86")];
        let rows = [row(id, "10.77.8.86", Some("tv-a"), &addrs)];
        assert!(matches!(
            decide_announce(&rows, "tv-a", ip("fd00::5"), NOBODY_LIVE),
            AnnounceAction::Ignore(_)
        ));
    }
}
