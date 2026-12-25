use crate::ndi_sdk::{NDIlib_find_create_t, NdiLib};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tracing::{debug, error, info, warn};

/// How long after its start the finder may still be collecting the first names.
const FIRST_LISTING: Duration = Duration::from_secs(2);
const LISTING_POLL: Duration = Duration::from_millis(50);

/// A discovered NDI source on the network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NdiSourceInfo {
    pub name: String,
    /// The address the finder reports the sender at (`NDIlib_source_t.p_url_address`,
    /// e.g. `10.77.9.201:5961`). #925: the receiver's address choice and the
    /// "on the network but sends nothing" diagnosis read it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url_address: Option<String>,
}

/// Thread-safe handle to the accumulated NDI source list.
///
/// Cheap to clone — internally two `Arc`s and a start time.
///
/// It carries TWO facts, and conflating them is the bug this type exists to prevent
/// (#546): *what* the finder has seen, and *whether the finder has ever looked at all*.
/// An empty list can mean "nobody is broadcasting" — or it can mean the finder never came
/// up (`NDIlib_find_create_v2` returned null, so [`run_finder_loop`] returned immediately
/// and the list stays empty forever) or simply has not completed its first ~5 s scan yet.
/// Reporting the latter as "nothing is on the network" makes the server tell an operator
/// that every sending machine at the site is switched off.
#[derive(Clone)]
pub struct SourceList {
    sources: Arc<RwLock<Vec<NdiSourceInfo>>>,
    /// Set once the finder has completed a scan and published its result. Never set if the
    /// finder failed to start.
    scanned: Arc<AtomicBool>,
    /// When the finder began to look.
    began: tokio::time::Instant,
}

impl SourceList {
    pub(crate) fn new() -> Self {
        Self {
            sources: Arc::new(RwLock::new(Vec::new())),
            scanned: Arc::new(AtomicBool::new(false)),
            began: tokio::time::Instant::now(),
        }
    }

    /// Best-effort read of all currently known NDI sources — empty both when the finder
    /// found nothing AND when it has not looked. `GET /ndi/sources` uses this.
    ///
    /// Anything that SHOWS the answer to a human wants [`Self::snapshot`] instead.
    pub fn read(&self) -> Vec<NdiSourceInfo> {
        self.sources
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// What the finder has seen — or `None` when it has never completed a scan, i.e. we
    /// are BLIND and must say so rather than report an empty network (#546).
    pub fn snapshot(&self) -> Option<Vec<NdiSourceInfo>> {
        if !self.scanned.load(Ordering::SeqCst) {
            return None;
        }
        Some(self.read())
    }

    /// The finder publishes a completed scan. From here on the list is a FACT about the
    /// network, empty or not.
    pub(crate) fn publish(&self, list: Vec<NdiSourceInfo>) {
        if let Ok(mut w) = self.sources.write() {
            *w = list;
        }
        self.scanned.store(true, Ordering::SeqCst);
    }

    /// The address the finder last reported for `ndi_name` — `None` when the
    /// source is not on the network (or its address was not readable).
    pub fn advertised_address(&self, ndi_name: &str) -> Option<String> {
        self.read()
            .into_iter()
            .find(|s| s.name == ndi_name)
            .and_then(|s| s.url_address)
    }

    /// [`Self::advertised_address`] for a receiver about to start. While the
    /// finder is still collecting its first names it waits for `ndi_name`: a
    /// receiver started before that is dialled by name for as long as it lives,
    /// where `connect_route::taken_by` cannot check it (#1123). Later it answers
    /// at once, so a source that is switched off never delays a retry.
    pub async fn address_to_dial(&self, ndi_name: &str) -> Option<String> {
        loop {
            let address = self.advertised_address(ndi_name);
            if address.is_some() || self.began.elapsed() >= FIRST_LISTING {
                return address;
            }
            tokio::time::sleep(LISTING_POLL).await;
        }
    }
}

/// Handle that stops the persistent finder thread on drop.
pub struct FinderShutdown {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Drop for FinderShutdown {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Spawn a persistent finder thread that continuously discovers NDI sources.
///
/// The finder runs in a background OS thread (not tokio) since NDI FFI calls
/// are blocking. Sources accumulate via mDNS and the list stabilizes over time.
///
/// Returns a `SourceList` for reading discovered sources and a `FinderShutdown`
/// handle that stops the thread when dropped.
///
/// If the OS refuses the thread (thread limit, out of memory) the finder degrades exactly
/// like one whose `NDIlib_find_create_v2` returned null: the list never completes a scan,
/// so [`SourceList::snapshot`] stays `None` — we are BLIND and say so (#546) — while the
/// rest of the manager keeps working. A panic here would take the whole server down.
pub fn spawn_persistent_finder(sdk: Arc<NdiLib>) -> (SourceList, FinderShutdown) {
    let source_list = SourceList::new();
    let thread_list = source_list.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_clone = Arc::clone(&stop);

    let spawned = std::thread::Builder::new()
        .name("ndi-finder".into())
        .spawn(move || {
            run_finder_loop(sdk, thread_list, stop_clone);
        });

    let shutdown = FinderShutdown {
        stop,
        handle: finder_thread_or_degrade(spawned),
    };
    (source_list, shutdown)
}

/// Turn the finder thread's spawn result into the handle `FinderShutdown` keeps: `None`
/// (logged at ERROR, discovery disabled) when the thread could not be spawned.
fn finder_thread_or_degrade(
    spawned: std::io::Result<std::thread::JoinHandle<()>>,
) -> Option<std::thread::JoinHandle<()>> {
    match spawned {
        Ok(handle) => Some(handle),
        Err(err) => {
            error!(
                error = %err,
                "failed to spawn the NDI finder thread — source discovery disabled"
            );
            None
        }
    }
}

fn run_finder_loop(sdk: Arc<NdiLib>, sources: SourceList, stop: Arc<AtomicBool>) {
    unsafe {
        let create_settings = NDIlib_find_create_t {
            show_local_sources: true,
            p_groups: std::ptr::null(),
            p_extra_ips: std::ptr::null(),
        };

        let finder = (sdk.find_create_v2)(&create_settings);
        if finder.is_null() {
            warn!("NDIlib_find_create_v2 returned null — finder disabled");
            return;
        }

        info!("NDI persistent finder started");

        while !stop.load(Ordering::SeqCst) {
            let changed = (sdk.find_wait_for_sources)(finder, 5000);

            if stop.load(Ordering::SeqCst) {
                break;
            }

            // Always read current sources (SDK returns full list each call)
            let mut num_sources: u32 = 0;
            let sources_ptr = (sdk.find_get_current_sources)(finder, &mut num_sources);

            let mut new_list = Vec::new();
            if !sources_ptr.is_null() && num_sources > 0 {
                let raw = std::slice::from_raw_parts(sources_ptr, num_sources as usize);
                for src in raw {
                    if let Ok(name) = crate::ndi_sdk::cstr_to_string(src.p_ndi_name) {
                        // A NULL / non-UTF-8 url only loses the #925 address
                        // diagnosis, never the source itself.
                        let url_address = crate::ndi_sdk::cstr_to_string(src.p_url_address).ok();
                        new_list.push(NdiSourceInfo { name, url_address });
                    }
                }
            }

            if changed {
                debug!("NDI sources updated: {} found", new_list.len());
            }

            // Publish the completed scan. This is also what marks the finder as having
            // LOOKED at all — until the first publish, the server reports "we cannot see
            // the network" rather than "the network is empty" (#546).
            sources.publish(new_list);
        }

        (sdk.find_destroy)(finder);
        info!("NDI persistent finder stopped");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_list_read_returns_current_snapshot() {
        let list = SourceList::new();
        list.publish(vec![
            NdiSourceInfo {
                name: "SRC-A".into(),
                url_address: None,
            },
            NdiSourceInfo {
                name: "SRC-B".into(),
                url_address: None,
            },
        ]);
        let snapshot = list.read();
        assert_eq!(snapshot.len(), 2);
        assert_eq!(snapshot[0].name, "SRC-A");
    }

    #[test]
    fn source_list_update_replaces_contents() {
        let list = SourceList::new();
        list.publish(vec![NdiSourceInfo {
            name: "OLD".into(),
            url_address: None,
        }]);
        list.publish(vec![
            NdiSourceInfo {
                name: "NEW-1".into(),
                url_address: None,
            },
            NdiSourceInfo {
                name: "NEW-2".into(),
                url_address: None,
            },
            NdiSourceInfo {
                name: "NEW-3".into(),
                url_address: None,
            },
        ]);
        let snapshot = list.read();
        assert_eq!(snapshot.len(), 3);
        assert_eq!(snapshot[0].name, "NEW-1");
    }

    /// THE REAL BLINDNESS (deep-review of the #546 fix). A finder that never came up —
    /// `NDIlib_find_create_v2` returned null, so `run_finder_loop` returns immediately and
    /// the list stays empty FOREVER — is not a network with nothing on it. Before this, the
    /// server reported that empty list as fact and told the operator that every sending
    /// machine at the site was switched off.
    #[test]
    fn a_finder_that_has_never_scanned_has_no_snapshot_at_all() {
        let list = SourceList::new();
        assert_eq!(
            list.snapshot(),
            None,
            "no scan has completed — we are BLIND, not looking at an empty network",
        );
        // …and the best-effort read (used by /ndi/sources) still answers, as before.
        assert!(list.read().is_empty());
    }

    /// Once the finder has completed one scan, an empty list IS a fact about the network:
    /// nothing is broadcasting. That must stay distinguishable from blindness.
    #[test]
    fn an_empty_network_after_a_completed_scan_is_a_fact_not_blindness() {
        let list = SourceList::new();
        list.publish(Vec::new());
        assert_eq!(
            list.snapshot(),
            Some(Vec::new()),
            "the finder looked and found nothing — that is an empty network",
        );
    }

    /// A finder thread the OS refuses to spawn must NOT panic the server (it used to,
    /// via `.expect`): the spawn error degrades to "no thread to join", and the list it
    /// leaves behind has never scanned — blindness (#546), not an empty network.
    #[test]
    fn a_refused_finder_thread_degrades_to_no_handle_instead_of_panicking() {
        let refused = Err(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            "Resource temporarily unavailable",
        ));
        assert!(finder_thread_or_degrade(refused).is_none());

        let list = SourceList::new();
        let shutdown = FinderShutdown {
            stop: Arc::new(AtomicBool::new(false)),
            handle: None,
        };
        assert_eq!(list.snapshot(), None, "the finder never looked");
        drop(shutdown); // dropping a handle-less shutdown must not panic or hang
    }

    #[test]
    fn a_spawned_finder_thread_keeps_its_handle_so_drop_can_join_it() {
        let spawned = std::thread::Builder::new().spawn(|| {});
        let handle = finder_thread_or_degrade(spawned).expect("a spawned thread keeps its handle");
        handle.join().expect("the trivial thread joins cleanly");
    }

    #[test]
    fn a_snapshot_carries_what_the_finder_published() {
        let list = SourceList::new();
        list.publish(vec![NdiSourceInfo {
            name: "STREAM-PP (stream)".into(),
            url_address: None,
        }]);
        let snapshot = list.snapshot().expect("the finder has scanned");
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].name, "STREAM-PP (stream)");
    }

    /// #925: the finder's address for a source is kept, so the receiver can tell
    /// "on the network at X but silent" from "not on the network".
    #[test]
    fn the_advertised_address_of_a_listed_source_is_kept() {
        let list = SourceList::new();
        list.publish(vec![
            NdiSourceInfo {
                name: "RESOLUME-SNV (SP-program)".into(),
                url_address: Some("10.77.7.107:5961".into()),
            },
            NdiSourceInfo {
                name: "NO-URL (x)".into(),
                url_address: None,
            },
        ]);
        assert_eq!(
            list.advertised_address("RESOLUME-SNV (SP-program)")
                .as_deref(),
            Some("10.77.7.107:5961")
        );
        assert_eq!(list.advertised_address("NO-URL (x)"), None);
        assert_eq!(list.advertised_address("NOT-THERE (y)"), None);
    }

    fn sp_program() -> NdiSourceInfo {
        NdiSourceInfo {
            name: "RESOLUME-SNV (SP-program)".into(),
            url_address: Some("10.77.9.21:5964".into()),
        }
    }

    /// SNV 25.12.2026 (#1123): the receiver started 0.3 s before the finder had
    /// listed its sender, so it was dialled by name for as long as it lived.
    #[tokio::test(start_paused = true)]
    async fn a_receiver_started_with_the_finder_waits_for_its_sender_to_be_listed() {
        let list = SourceList::new();
        let finder = list.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(600)).await;
            finder.publish(vec![sp_program()]);
        });
        assert_eq!(
            list.address_to_dial("RESOLUME-SNV (SP-program)").await,
            Some("10.77.9.21:5964".into())
        );
    }

    /// A source that is switched off costs the wait once, at the start of the
    /// finder, never again on a retry.
    #[tokio::test(start_paused = true)]
    async fn a_source_that_is_not_there_delays_only_the_start_of_the_finder() {
        let list = SourceList::new();
        list.publish(vec![sp_program()]);
        let begun = tokio::time::Instant::now();
        assert_eq!(list.address_to_dial("CAM9 (usb)").await, None);
        let first = begun.elapsed();
        assert!(
            first >= FIRST_LISTING && first < FIRST_LISTING * 2,
            "{first:?}"
        );
        let again = tokio::time::Instant::now();
        assert_eq!(list.address_to_dial("CAM9 (usb)").await, None);
        assert_eq!(again.elapsed(), Duration::ZERO);
    }
}
