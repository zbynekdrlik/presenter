//! The machine presenter runs on (contract §2): by its name and addresses
//! dcontroller's Map puts together what runs on one PC (#1159).
//!
//! On a box that mediabox sets up, its identity file says it. Everywhere else
//! the PC says it itself: its host name, and the addresses of its network cards
//! and of the VLANs on them, which are the control LAN and Dante. The addresses
//! of containers and tunnels are nobody's address on the rig.

use std::net::Ipv4Addr;
use std::path::Path;

use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;
use tracing::warn;

/// The machine identity file mediabox writes on the boxes it sets up.
const IDENTITY_FILE: &str = "/etc/mediabox/machine.json";

/// Read once per process: root writes it when the box is set up, and a
/// polled route must not WARN about a bad file on every read.
static IDENTITY: OnceCell<Option<Machine>> = OnceCell::const_new();

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Machine {
    name: String,
    #[serde(default)]
    addresses: Vec<String>,
}

/// `None` = nothing here says a name; the status then leaves it out (§7).
///
/// Only a finished read is kept: a read that did not finish is tried again next
/// time (the read cannot panic, so that is only a runtime shutting down: no
/// gate). An identity file that appears later is seen after a restart. The PC
/// itself is asked every time, because presenter may start before its network.
pub(super) async fn machine() -> Option<Machine> {
    let identity = IDENTITY.get_or_try_init(|| async {
        tokio::task::spawn_blocking(|| read_identity(Path::new(IDENTITY_FILE))).await
    });
    let read = match identity.await {
        Ok(Some(identity)) => return Some(identity.clone()),
        Ok(None) => {
            let this_pc = || this_pc(Path::new("/"), &read_interfaces());
            tokio::task::spawn_blocking(this_pc).await
        }
        Err(err) => Err(err),
    };
    read.unwrap_or_else(|err| {
        warn!(%err, "the machine's identity was not read to the end (#1092)");
        None
    })
}

/// The machine identity file, or `None` when there is none; a file that is
/// there but unreadable is said once (the read is cached).
fn read_identity(path: &Path) -> Option<Machine> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            warn!(path = %path.display(), %err, "machine identity file unreadable (#1092)");
            return None;
        }
    };
    match serde_json::from_str::<Machine>(&text) {
        Ok(machine) if !machine.name.trim().is_empty() => Some(machine),
        Ok(_) => {
            warn!(path = %path.display(), "machine identity file has no name (#1092)");
            None
        }
        Err(err) => {
            warn!(path = %path.display(), %err, "machine identity file is not valid JSON (#1092)");
            None
        }
    }
}

/// An IPv4 address of this PC and the interface it is on.
struct InterfaceAddr {
    name: String,
    addr: Ipv4Addr,
}

fn read_interfaces() -> Vec<InterfaceAddr> {
    let addresses = match nix::ifaddrs::getifaddrs() {
        Ok(addresses) => addresses,
        Err(err) => {
            warn!(error = %err, "getifaddrs failed: this PC knows none of its addresses");
            return Vec::new();
        }
    };
    let ours = addresses.filter_map(|one| {
        let addr = one.address.as_ref()?.as_sockaddr_in()?.ip();
        Some(InterfaceAddr {
            name: one.interface_name,
            addr,
        })
    });
    ours.collect()
}

/// The device an address belongs to: a labelled one is told as `enp2s0:1`.
fn device_name(name: &str) -> &str {
    name.split_once(':').map_or(name, |(device, _)| device)
}

/// What the PC whose files are under `root` says of itself.
fn this_pc(root: &Path, interfaces: &[InterfaceAddr]) -> Option<Machine> {
    let name = std::fs::read_to_string(root.join("proc/sys/kernel/hostname")).ok()?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let net = root.join("sys/class/net");
    let addresses = interfaces
        .iter()
        .filter(|one| !one.addr.is_loopback() && !one.addr.is_link_local())
        .filter(|one| is_on_a_card(&net, device_name(&one.name)))
        .map(|one| one.addr.to_string());
    Some(Machine {
        name: name.to_string(),
        addresses: addresses.collect(),
    })
}

/// The kernel gives a card its `device`, and whatever stands on another
/// interface (a VLAN, a bridge) a `lower_<name>` for each one below it.
fn is_on_a_card(net: &Path, name: &str) -> bool {
    let interface = net.join(name);
    if interface.join("device").exists() {
        return true;
    }
    let Ok(entries) = std::fs::read_dir(interface) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let entry = entry.file_name();
        let below = entry.to_str().and_then(|name| name.strip_prefix("lower_"));
        below.is_some_and(|below| is_on_a_card(net, below))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_machine(name: &str, addresses: &[&str]) -> Machine {
        Machine {
            name: name.to_string(),
            addresses: addresses.iter().map(ToString::to_string).collect(),
        }
    }

    #[test]
    fn the_identity_file_is_read_when_it_is_there_and_valid() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("machine.json");
        assert_eq!(read_identity(&path), None, "no file = no machine");
        std::fs::write(
            &path,
            r#"{"name":"linux-pp","venue":"pp","addresses":["192.0.2.4","198.51.100.4"]}"#,
        )
        .unwrap();
        assert_eq!(
            read_identity(&path),
            Some(a_machine("linux-pp", &["192.0.2.4", "198.51.100.4"]))
        );
        std::fs::write(&path, r#"{"name":" "}"#).unwrap();
        assert_eq!(read_identity(&path), None, "a nameless machine is none");
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(read_identity(&path), None);
    }

    /// Cards, a VLAN on one, containers, a tunnel: the PCs at both halls.
    #[test]
    fn a_pc_says_its_name_and_the_addresses_of_its_cards() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let folder = |path: &str| std::fs::create_dir_all(root.join(path)).unwrap();
        let interfaces = [
            ("lo", "", [127, 0, 0, 1]),
            ("card0", "device", [192, 0, 2, 25]),
            ("card0:1", "", [192, 0, 2, 26]),
            ("card0.70", "lower_card0", [198, 51, 100, 25]),
            ("card1", "device", [169, 254, 3, 4]),
            ("tunnel0", "", [100, 64, 0, 9]),
            ("docker0", "lower_veth1", [172, 17, 0, 1]),
        ]
        .map(|(name, below, address)| {
            folder(&format!("sys/class/net/{name}/{below}"));
            InterfaceAddr {
                name: name.to_string(),
                addr: address.into(),
            }
        });
        folder("sys/class/net/veth1");
        assert_eq!(this_pc(root, &interfaces), None, "no name = no machine");

        folder("proc/sys/kernel");
        std::fs::write(root.join("proc/sys/kernel/hostname"), "some-pc\n").unwrap();
        assert_eq!(
            this_pc(root, &interfaces),
            Some(a_machine(
                "some-pc",
                &["192.0.2.25", "192.0.2.26", "198.51.100.25"]
            ))
        );
    }
}
