//! A stage display announces itself (#1062).
//!
//! A TV that gets a new address from the router used to stay dead until
//! someone edited its Android row by hand: the launcher dials the row's fixed
//! `host`. The stage page already tells the server who it is — its persistent
//! `client_id` (localStorage of the TV's WebView, origin = the server, so it
//! survives the TV's own address change) in every `StagePresence` — and the
//! server knows the real peer address (#793/#990). This module joins the two:
//! given one announcement (`client_id` from `ip`, a DIRECT LAN peer — the
//! server never announces a page that came through the tunnel), it decides
//! what happens to the Android rows. Pure: the caller resolves each row's host.
//!
//! The rules:
//! 1. a row BOUND to this id: same address → [`AnnounceAction::Seen`]; a new
//!    usable IPv4 address → [`AnnounceAction::Move`] (the row's host becomes
//!    it) — only when the row's host is an IP literal (a host NAME is the
//!    operator's own mechanism: it is never replaced by an IP) and no OTHER row
//!    already points at the new address ([`AnnounceAction::Blocked`]);
//! 2. an id bound to NO row binds to exactly one UNBOUND row whose host
//!    resolves to this address → [`AnnounceAction::Bind`]. A bound row is
//!    never re-bound by address (an off TV's old lease can go to another
//!    device); the operator re-pairs a row by changing its host;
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
    /// The bound display moved, but its row cannot follow (WARN, with why).
    Blocked {
        display: AndroidStageDisplayId,
        to: String,
        reason: &'static str,
    },
    /// Nothing changes, with the reason (for the DEBUG line).
    Ignore(&'static str),
}

/// Decide what one announcement (`client_id` connecting from `ip`) does.
pub fn decide_announce(rows: &[AnnounceRow<'_>], client_id: &str, ip: IpAddr) -> AnnounceAction {
    let ip = ip.to_canonical();
    let resolves_to = |row: &AnnounceRow<'_>, ip: IpAddr| {
        row.host_addrs
            .is_some_and(|addrs| addrs.iter().any(|addr| addr.to_canonical() == ip))
    };
    if !is_usable_display_address(ip) {
        return AnnounceAction::Ignore("not a usable display address");
    }
    if let Some(row) = rows.iter().find(|row| row.device_id == Some(client_id)) {
        if resolves_to(row, ip) {
            return AnnounceAction::Seen { display: row.id };
        }
        let blocked = |reason| AnnounceAction::Blocked {
            display: row.id,
            to: ip.to_string(),
            reason,
        };
        if !is_ip_literal(row.host) {
            if row.host_addrs.is_none() {
                // A name that does not resolve right now proves nothing.
                return AnnounceAction::Ignore("the bound row's host does not resolve");
            }
            return blocked("the row's host is a name, the operator's own choice");
        }
        if !ip.is_ipv4() {
            return blocked("the new address is not IPv4");
        }
        if rows
            .iter()
            .any(|other| other.id != row.id && resolves_to(other, ip))
        {
            return blocked("another row already points at this address");
        }
        return AnnounceAction::Move {
            display: row.id,
            from: row.host.to_string(),
            to: ip.to_string(),
        };
    }
    let mut candidates = rows.iter().filter(|row| resolves_to(row, ip));
    match (candidates.next(), candidates.next()) {
        (Some(row), None) if row.device_id.is_none() => AnnounceAction::Bind { display: row.id },
        (Some(_), None) => {
            AnnounceAction::Ignore("the row at this address is bound to another display")
        }
        (Some(_), Some(_)) => AnnounceAction::Ignore("several rows point at this address"),
        (None, _) => AnnounceAction::Ignore("no row points at this address"),
    }
}

/// An address the launcher may dial: never loopback, unspecified, link-local,
/// multicast or broadcast.
fn is_usable_display_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !(v4.is_loopback()
                || v4.is_unspecified()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_broadcast())
        }
        IpAddr::V6(v6) => {
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unicast_link_local())
        }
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

    #[test]
    fn bound_display_from_its_own_address_is_only_seen() {
        let id = AndroidStageDisplayId::new();
        let addrs = [ip("10.77.8.86")];
        let rows = [row(id, "10.77.8.86", Some("tv-a"), &addrs)];
        assert_eq!(
            decide_announce(&rows, "tv-a", ip("10.77.8.86")),
            AnnounceAction::Seen { display: id }
        );
    }

    #[test]
    fn bound_display_from_a_new_address_moves_its_row() {
        let id = AndroidStageDisplayId::new();
        let addrs = [ip("10.77.8.86")];
        let rows = [row(id, "10.77.8.86", Some("tv-a"), &addrs)];
        assert_eq!(
            decide_announce(&rows, "tv-a", ip("10.77.8.101")),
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
            decide_announce(&rows, "tv-a", ip("::ffff:10.77.8.86")),
            AnnounceAction::Seen { display: id }
        );
        assert_eq!(
            decide_announce(&rows, "tv-a", ip("::ffff:10.77.8.9")),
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
            decide_announce(&rows, "intruder", ip("10.77.8.50")),
            AnnounceAction::Ignore(_)
        ));
        // Nor from the row's own address (the TV may be off, its lease reused).
        assert!(matches!(
            decide_announce(&rows, "intruder", ip("10.77.8.86")),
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
            decide_announce(&rows, "tv-a", ip("10.77.8.86")),
            AnnounceAction::Bind { display: id }
        );
    }

    #[test]
    fn an_unbound_id_from_an_unknown_address_binds_nothing() {
        let id = AndroidStageDisplayId::new();
        let addrs = [ip("10.77.8.86")];
        let rows = [row(id, "10.77.8.86", None, &addrs)];
        assert!(matches!(
            decide_announce(&rows, "tv-a", ip("10.77.8.99")),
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
            decide_announce(&rows, "tv-a", ip("10.77.8.86")),
            AnnounceAction::Ignore(_)
        ));
    }

    #[test]
    fn a_move_onto_another_rows_address_is_blocked() {
        let id = AndroidStageDisplayId::new();
        let other = AndroidStageDisplayId::new();
        let addrs = [ip("10.77.8.86")];
        let other_addrs = [ip("10.77.8.87")];
        let rows = [
            row(id, "10.77.8.86", Some("tv-a"), &addrs),
            row(other, "10.77.8.87", Some("tv-b"), &other_addrs),
        ];
        assert_eq!(
            decide_announce(&rows, "tv-a", ip("10.77.8.87")),
            AnnounceAction::Blocked {
                display: id,
                to: "10.77.8.87".into(),
                reason: "another row already points at this address",
            }
        );
    }

    #[test]
    fn a_bound_row_with_a_host_name_is_never_rewritten_to_an_ip() {
        let id = AndroidStageDisplayId::new();
        let addrs = [ip("10.77.8.86")];
        let named = [row(id, "sd1.lan", Some("tv-a"), &addrs)];
        assert!(matches!(
            decide_announce(&named, "tv-a", ip("10.77.8.101")),
            AnnounceAction::Blocked { .. }
        ));
        let unresolved = [AnnounceRow {
            id,
            host: "sd1.lan",
            device_id: Some("tv-a"),
            host_addrs: None,
        }];
        assert_eq!(
            decide_announce(&unresolved, "tv-a", ip("10.77.8.101")),
            AnnounceAction::Ignore("the bound row's host does not resolve")
        );
        // A name that resolves to where the display is: only seen.
        assert_eq!(
            decide_announce(&named, "tv-a", ip("10.77.8.86")),
            AnnounceAction::Seen { display: id }
        );
    }

    #[test]
    fn a_bound_display_on_ipv6_is_not_moved() {
        let id = AndroidStageDisplayId::new();
        let addrs = [ip("10.77.8.86")];
        let rows = [row(id, "10.77.8.86", Some("tv-a"), &addrs)];
        assert!(matches!(
            decide_announce(&rows, "tv-a", ip("fd00::5")),
            AnnounceAction::Blocked { .. }
        ));
    }

    #[test]
    fn loopback_link_local_and_unspecified_addresses_change_nothing() {
        let id = AndroidStageDisplayId::new();
        let addrs = [ip("10.77.8.86")];
        let rows = [row(id, "10.77.8.86", Some("tv-a"), &addrs)];
        for bad in [
            "127.0.0.1",
            "0.0.0.0",
            "169.254.3.4",
            "::1",
            "fe80::1",
            "255.255.255.255",
        ] {
            assert_eq!(
                decide_announce(&rows, "tv-a", ip(bad)),
                AnnounceAction::Ignore("not a usable display address"),
                "{bad}"
            );
        }
    }
}
