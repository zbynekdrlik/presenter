//! #852 C1a: the receiver's routing, health and socket life cycle. Routing
//! cases call `MicRouter::handle_datagram` directly with RFC 5737 senders and
//! explicit instants (never a sleep); the socket path has its own real
//! loopback UDP tests on `127.0.0.1:0` with bounded 5 s polls (`wait_for`).

use super::health::{ListenHealth, PacketSeen, UnmatchedCount, RECENT_CAP};
use super::mic_chain::QUEUE_CAPACITY;
use super::vban_rx::{receive, MicRouter, SocketEnd, Streak};
use super::*;
use crate::tracing_capture::{quoted, Capture};
use presenter_core::audio::sequence::SequenceVerdict;
use presenter_core::audio::vban::{VbanAudioFormat, VbanReject, VbanSampleType};
use presenter_core::audio::vban_encode::{tone, VbanEncoder};
use presenter_core::listen::mics::{MicChannel, MicLanguage, MicRole};
use presenter_core::listen::status::{MicState, MicStatus, SocketState};

const GUEST: &str = "192.0.2.10:6980";
const OTHER: &str = "198.51.100.7:6980";
const MONO_48K: VbanAudioFormat = VbanAudioFormat {
    rate_hz: 48_000,
    channels: 1,
    sample_type: VbanSampleType::Int16,
};

fn addr(text: &str) -> SocketAddr {
    text.parse().unwrap()
}

fn mic(id: &str, stream: &str, sender_ip: Option<&str>) -> MicConfig {
    MicConfig {
        id: id.to_string(),
        name: id.to_string(),
        stream_name: stream.to_string(),
        sender_ip: sender_ip.map(str::to_string),
        channel: MicChannel::Left,
        language: MicLanguage::En,
        role: MicRole::Guest,
        transport: presenter_core::listen::mics::MicTransport::Vban,
        dante: None,
    }
}

fn seen(at: Instant) -> PacketSeen {
    PacketSeen {
        from: addr(GUEST),
        format: MONO_48K,
        frames: 256,
        at,
    }
}

/// Poll `service.status()` until `done` holds; fails with the last status after 5 s.
async fn wait_for(
    service: &ListenService,
    what: &str,
    done: impl Fn(&ListenStatus) -> bool,
) -> ListenStatus {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let status = service.status();
        if done(&status) {
            return status;
        }
        assert!(Instant::now() < deadline, "{what}: {status:#?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[test]
fn should_log_event_is_the_power_of_two_gate() {
    let gated: Vec<bool> = (0..10).map(should_log_event).collect();
    assert_eq!(
        gated,
        vec![false, true, true, false, true, false, false, false, true, false]
    );
}

#[test]
fn bind_retries_back_off_to_a_minute() {
    let delays: Vec<u64> = (1..=9).map(|n| bind_retry_delay(n).as_secs()).collect();
    assert_eq!(delays, vec![1, 2, 4, 8, 16, 32, 60, 60, 60]);
    assert_eq!(bind_retry_delay(u32::MAX).as_secs(), 60);
}

#[test]
fn the_bind_address_is_the_env_value_or_the_vban_default() {
    assert_eq!(DEFAULT_VBAN_ADDR.to_string(), "0.0.0.0:6980");
    let read = |value| {
        let env = Env::of(&[(VBAN_ADDR_ENV, value)]);
        ListenConfig::read(&env, &Shared::read(&env)).vban_addr
    };
    assert_eq!(read(""), DEFAULT_VBAN_ADDR);
    assert_eq!(read("  "), DEFAULT_VBAN_ADDR);
    assert_eq!(read(" 127.0.0.1:0 "), addr("127.0.0.1:0"));
    assert_eq!(read("nonsense"), DEFAULT_VBAN_ADDR);
}

#[tokio::test]
async fn the_mic_state_follows_the_last_packet() {
    let t0 = Instant::now();
    let mics = vec![mic("guest", "GUEST_EN", None)];
    let mut health = ListenHealth::default();
    health.set_mics(&[], &["guest"]);
    assert_eq!(health.snapshot(&mics, t0).mics[0].state, MicState::Waiting);
    health.record_packet("guest", seen(t0), SequenceVerdict::InOrder, false);
    let mic = &health.snapshot(&mics, t0 + Duration::from_millis(500)).mics[0];
    assert_eq!(
        (mic.state, mic.packets, mic.last_packet_age_ms),
        (MicState::Receiving, 1, Some(500))
    );
    assert_eq!(mic.sender.as_deref(), Some(GUEST));
    assert_eq!(
        (mic.format, mic.frames_per_packet),
        (Some(MONO_48K), Some(256))
    );
    let silent = &health.snapshot(&mics, t0 + Duration::from_secs(3)).mics[0];
    assert_eq!(
        silent.state,
        MicState::NoAudio,
        "3 s after the last packet: no audio (C-S1)"
    );
}

#[tokio::test]
async fn a_saved_list_keeps_kept_counters_and_starts_fresh_ones() {
    let t0 = Instant::now();
    let mut health = ListenHealth::default();
    health.set_mics(&[], &["guest", "interp"]);
    health.record_packet("guest", seen(t0), SequenceVerdict::InOrder, false);
    health.record_packet("interp", seen(t0), SequenceVerdict::InOrder, false);
    health.set_mics(&["guest"], &["spare"]);
    let mics = vec![
        mic("guest", "GUEST_EN", None),
        mic("spare", "SPARE", None),
        mic("interp", "INTERP_SK", None),
    ];
    let packets: Vec<u64> = health
        .snapshot(&mics, t0)
        .mics
        .iter()
        .map(|m| m.packets)
        .collect();
    assert_eq!(
        packets,
        vec![1, 0, 0],
        "guest kept, spare fresh, interp dropped"
    );
}

#[tokio::test]
async fn unmatched_streams_keep_the_16_most_recent_and_count_per_name() {
    let t0 = Instant::now();
    let mut health = ListenHealth::default();
    for k in 0..=16u64 {
        let at = t0 + Duration::from_millis(k);
        assert_eq!(
            health.note_unmatched(&format!("S{k:02}"), addr(OTHER), MONO_48K, at),
            UnmatchedCount {
                packets: 1,
                fresh: true,
                names: k + 1,
                total: k + 1
            }
        );
    }
    let again = t0 + Duration::from_millis(17);
    assert_eq!(
        health.note_unmatched("S16", addr(OTHER), MONO_48K, again),
        UnmatchedCount {
            packets: 2,
            fresh: false,
            names: 17,
            total: 18
        },
        "per NAME"
    );
    let evicted = t0 + Duration::from_millis(18);
    assert_eq!(
        health.note_unmatched("S00", addr(OTHER), MONO_48K, evicted),
        UnmatchedCount {
            packets: 1,
            fresh: true,
            names: 18,
            total: 19
        },
        "an evicted name enters again"
    );
    let status = health.snapshot(&[], t0 + Duration::from_secs(1));
    let names: Vec<&str> = status
        .unmatched
        .iter()
        .map(|s| s.stream_name.as_str())
        .collect();
    assert_eq!(names.len(), RECENT_CAP);
    assert!(!names.contains(&"S01"), "the oldest went");
    assert_eq!(names.first(), Some(&"S00"), "sorted by name");
    assert_eq!(status.unmatched[15].packets, 2);
}

#[tokio::test]
async fn a_closed_socket_ends_the_session_counters() {
    let t0 = Instant::now();
    let mics = vec![mic("guest", "GUEST_EN", None)];
    let mut health = ListenHealth::default();
    health.set_mics(&[], &["guest"]);
    health.record_packet("guest", seen(t0), SequenceVerdict::InOrder, false);
    health.note_unmatched("Stream1", addr(OTHER), MONO_48K, t0);
    health.note_reject(addr(OTHER).ip(), VbanReject::NotVban, t0);
    health.end_session();
    let status = health.snapshot(&mics, t0);
    let guest = &status.mics[0];
    assert_eq!(
        (guest.state, guest.packets, guest.sender.as_deref()),
        (MicState::Waiting, 0, None)
    );
    assert!(status.unmatched.is_empty());
    assert!(status.rejected.is_empty());
    assert_eq!(
        health.note_reject(addr(OTHER).ip(), VbanReject::NotVban, t0),
        1,
        "the reject gate starts over"
    );
    assert_eq!(
        health.note_unmatched("Stream1", addr(OTHER), MONO_48K, t0),
        UnmatchedCount {
            packets: 1,
            fresh: true,
            names: 1,
            total: 1
        },
        "the log gates start over"
    );
}

#[test]
fn a_closed_socket_resets_the_session_reject_counts() {
    // The refused-datagram gate reads two session-wide counts; a later socket
    // session must start them over, or its first rejects would be gated like
    // the 18th sender of the last one.
    let t0 = Instant::now();
    let mut health = ListenHealth::default();
    let mut last = (0, 0);
    for k in 1..=17u64 {
        let from = addr(&format!("198.51.100.{k}:6980")).ip();
        let seen =
            health.note_reject_seen(from, VbanReject::NotVban, t0 + Duration::from_millis(k));
        last = (seen.senders, seen.total);
    }
    assert_eq!(last, (17, 17), "17 senders, one reject each");
    health.end_session();
    let seen = health.note_reject_seen(addr(OTHER).ip(), VbanReject::NotVban, t0);
    assert_eq!(
        (seen.count, seen.senders, seen.total),
        (1, 1, 1),
        "the session counts start over"
    );
}

#[test]
fn a_socket_failing_right_after_each_bind_backs_off_and_logs_on_power_of_two() {
    let mut streak = Streak::default();
    let mut bound_lines = Vec::new();
    let mut delays = Vec::new();
    for _ in 0..8 {
        bound_lines.push(streak.log_bound());
        streak.session_failed(false, Duration::from_millis(5));
        delays.push(bind_retry_delay(streak.failures).as_secs());
    }
    assert_eq!(delays, vec![1, 2, 4, 8, 16, 32, 60, 60]);
    assert_eq!(
        bound_lines,
        vec![true, true, false, true, false, false, false, true]
    );
}

#[test]
fn a_healthy_socket_restarts_the_backoff_and_a_freed_port_logs_its_bind() {
    let mut early = Streak::default();
    for _ in 0..3 {
        early.session_failed(false, Duration::from_secs(1));
    }
    assert_eq!(early.failures, 3);
    let mut received = early;
    received.session_failed(true, Duration::from_millis(5));
    assert_eq!((received.failures, received.log_bound()), (1, true));
    let mut long = early;
    long.session_failed(false, Duration::from_secs(30));
    assert_eq!(long.failures, 1, "30 s bound is healthy");
    let mut short = early;
    short.session_failed(false, Duration::from_millis(29_999));
    assert_eq!(short.failures, 4);
    let mut taken = Streak::default();
    for _ in 0..3 {
        taken.bind_failed();
    }
    assert_eq!(
        (taken.failures, taken.log_bound()),
        (3, true),
        "bind retries never hide the bind that finally works"
    );
}

#[tokio::test]
async fn a_service_that_was_never_started_reports_not_started() {
    let service = ListenService::for_tests();
    service.apply(vec![mic("guest", "GUEST_EN", None)]);
    let status = service.status();
    assert_eq!(status.socket.state, SocketState::NotStarted);
    assert_eq!(
        (status.mics.len(), status.mics[0].state),
        (1, MicState::Waiting)
    );
    assert_eq!(service.mics().len(), 1);
}

// ---- the receiver (MicRouter): explicit senders and instants ----------------

fn guest_encoder() -> VbanEncoder {
    VbanEncoder::new("GUEST_EN", 48_000, 1, VbanSampleType::Int16)
}

/// One 256-frame packet of a 1 kHz tone (48 kHz: 187 packets per second).
fn next_packet(encoder: &mut VbanEncoder) -> Vec<u8> {
    encoder
        .packet(&tone(48_000, 1_000.0, 0.5, 0, 256, 1))
        .unwrap()
}

fn router_for(configs: Vec<MicConfig>) -> (ListenService, MicRouter) {
    let service = ListenService::for_tests();
    service.apply(configs.clone());
    let router = MicRouter::new(&service, &configs);
    (service, router)
}

fn status_of(service: &ListenService, id: &str, now: Instant) -> MicStatus {
    let mics = service.mics();
    let status = service.with_health(|health| health.snapshot(&mics, now));
    status
        .mics
        .into_iter()
        .find(|mic| mic.config.id == id)
        .unwrap()
}

#[tokio::test]
async fn packets_are_routed_by_stream_name_and_sender_ip() {
    let (service, mut router) = router_for(vec![
        mic("guest", "GUEST_EN", Some("192.0.2.10")),
        mic("interp", "INTERP_SK", None),
    ]);
    let t0 = Instant::now();
    let mut guest = guest_encoder();
    let mut interp = VbanEncoder::new("INTERP_SK", 48_000, 1, VbanSampleType::Int16);
    let mut stray = VbanEncoder::new("Stream1", 48_000, 2, VbanSampleType::Int24);
    router.handle_datagram(&next_packet(&mut guest), addr(GUEST), t0);
    router.handle_datagram(&next_packet(&mut guest), addr(OTHER), t0); // right name, wrong sender
    router.handle_datagram(&next_packet(&mut interp), addr(OTHER), t0);
    let stray_packet = stray.packet(&tone(48_000, 440.0, 0.25, 0, 64, 2)).unwrap();
    router.handle_datagram(&stray_packet, addr(OTHER), t0);
    assert_eq!(status_of(&service, "guest", t0).packets, 1);
    assert_eq!(status_of(&service, "interp", t0).packets, 1);
    let status = service.with_health(|health| health.snapshot(&[], t0));
    let seen: Vec<(&str, &str)> = status
        .unmatched
        .iter()
        .map(|s| (s.stream_name.as_str(), s.sender.as_str()))
        .collect();
    assert_eq!(
        seen,
        vec![("GUEST_EN", OTHER), ("Stream1", OTHER)],
        "seen, not used"
    );
    assert_eq!(
        status.unmatched[1].format,
        VbanAudioFormat {
            rate_hz: 48_000,
            channels: 2,
            sample_type: VbanSampleType::Int24
        }
    );
}

#[tokio::test]
async fn an_ipv4_mapped_peer_matches_the_canonical_sender_ip() {
    // A dual-stack socket reports an IPv4 sender as `::ffff:192.0.2.10`; the
    // saved list holds `192.0.2.10` (C1a-1 review 1).
    let (service, mut router) = router_for(vec![mic("guest", "GUEST_EN", Some("192.0.2.10"))]);
    let t0 = Instant::now();
    let mapped = addr("[::ffff:192.0.2.10]:6980");
    router.handle_datagram(&next_packet(&mut guest_encoder()), mapped, t0);
    let guest = status_of(&service, "guest", t0);
    assert_eq!(guest.packets, 1);
    assert_eq!(guest.sender.as_deref(), Some("[::ffff:192.0.2.10]:6980"));
}

#[tokio::test]
async fn a_datagram_that_is_not_vban_audio_reaches_no_mic() {
    let (service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    router.handle_datagram(b"hello", addr(GUEST), t0);
    let mut text = next_packet(&mut guest_encoder());
    text[4] = 0x40; // sub-protocol TEXT (VB-Matrix / VBAN-TEXT traffic on 6980)
    router.handle_datagram(&text, addr(GUEST), t0);
    assert_eq!(status_of(&service, "guest", t0).packets, 0);
    let status = service.with_health(|health| health.snapshot(&[], t0));
    assert!(status.unmatched.is_empty(), "{:?}", status.unmatched);
}

#[tokio::test]
async fn an_unassigned_stream_is_logged_on_power_of_two_packets_per_name() {
    let capture = Capture::install();
    let (_service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    let mut stray = VbanEncoder::new("Stream1", 48_000, 1, VbanSampleType::Int16);
    for _ in 0..5 {
        router.handle_datagram(&next_packet(&mut stray), addr(OTHER), t0);
    }
    // the same name from another sender counts on the same per-name gate
    router.handle_datagram(&next_packet(&mut stray), addr(GUEST), t0);
    let lines = capture.events_with_message("VBAN stream not assigned to any mic");
    let packets: Vec<&str> = lines
        .iter()
        .filter_map(|line| line.field("packets"))
        .collect();
    assert_eq!(packets, vec!["1", "2", "4"]);
    assert_eq!(lines[0].field("stream"), Some(quoted("Stream1").as_str()));
}

#[tokio::test]
async fn a_stopped_sender_shows_no_audio_after_3_s_and_logs_it_once() {
    let capture = Capture::install();
    let (service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    router.handle_datagram(&next_packet(&mut guest_encoder()), addr(GUEST), t0);
    let just_before = t0 + Duration::from_millis(2_999);
    assert_eq!(
        status_of(&service, "guest", just_before).state,
        MicState::Receiving
    );
    let at_3_s = t0 + Duration::from_millis(3_000);
    assert_eq!(
        status_of(&service, "guest", at_3_s).state,
        MicState::NoAudio
    );
    for ms in [2_999, 3_100, 4_100] {
        router.on_tick(t0 + Duration::from_millis(ms));
    }
    let events = capture.events(MIC_TARGET);
    let messages: Vec<&str> = events
        .iter()
        .filter_map(|event| event.field("message"))
        .collect();
    assert_eq!(
        messages,
        vec![
            "mic receives VBAN",
            "mic lost audio — no VBAN packet for 3 s"
        ]
    );
    assert_eq!(events[0].field("mic"), Some(quoted("guest").as_str()));
    assert_eq!(events[0].field("stream"), Some(quoted("GUEST_EN").as_str()));
    assert_eq!(events[0].field("rate"), Some("48000"));
}

#[tokio::test]
async fn a_rename_keeps_the_mic_and_a_new_stream_name_starts_it_fresh() {
    let (service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    router.handle_datagram(&next_packet(&mut guest_encoder()), addr(GUEST), t0);
    let mut renamed = mic("guest", "GUEST_EN", None);
    renamed.name = "Hosť z Londýna".into();
    renamed.language = MicLanguage::Off;
    service.apply(vec![renamed.clone()]);
    router.update(&[renamed]);
    assert_eq!(
        status_of(&service, "guest", t0).packets,
        1,
        "a rename / language change resets nothing"
    );
    let moved = mic("guest", "GUEST_2", None);
    service.apply(vec![moved.clone()]);
    router.update(&[moved]);
    assert_eq!(
        status_of(&service, "guest", t0).packets,
        0,
        "another stream name: a fresh mic"
    );
}

// ---- the socket (real loopback UDP) ----------------------------------------

#[tokio::test]
async fn receive_ends_at_once_when_the_list_was_emptied_before_it_started() {
    // supervise saw a mic, then the list was emptied before the bind finished
    let service = ListenService::for_tests();
    let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut config = service.config_receiver();
    let end = tokio::time::timeout(
        Duration::from_secs(5),
        receive(&service, &socket, &mut config),
    )
    .await
    .expect("receive returns at once");
    assert_eq!(end, SocketEnd::NoMic);
}

#[tokio::test]
async fn no_mic_binds_no_socket_and_a_saved_mic_binds_one() {
    let service = ListenService::for_tests();
    assert!(service.start(addr("127.0.0.1:0")));
    assert!(!service.start(addr("127.0.0.1:0")), "started once");
    let idle = wait_for(&service, "idle", |s| s.socket.state == SocketState::Idle).await;
    assert_eq!(
        (idle.socket.local_addr, idle.socket.bind_addr.as_deref()),
        (None, Some("127.0.0.1:0"))
    );
    service.apply(vec![mic("guest", "GUEST_EN", None)]);
    let bound = wait_for(&service, "bound", |s| s.socket.state == SocketState::Bound).await;
    let local: SocketAddr = bound.socket.local_addr.unwrap().parse().unwrap();
    assert!(local.ip().is_loopback() && local.port() != 0);
    service.apply(Vec::new());
    wait_for(&service, "closed", |s| s.socket.state == SocketState::Idle).await;
    std::net::UdpSocket::bind(local).expect("the port is free again: the socket was closed");
}

#[tokio::test]
async fn a_taken_port_is_retried_and_reported_until_it_is_free() {
    let holder = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let taken = holder.local_addr().unwrap();
    let service = ListenService::for_tests();
    service.apply(vec![mic("guest", "GUEST_EN", None)]);
    service.start(taken);
    let retrying = wait_for(&service, "retrying", |s| {
        s.socket.state == SocketState::Retrying
    })
    .await;
    let error = retrying.socket.error.unwrap_or_default();
    assert!(error.contains(&taken.port().to_string()), "{error}");
    drop(holder);
    wait_for(&service, "bound after a retry", |s| {
        s.socket.state == SocketState::Bound
    })
    .await;
}

#[tokio::test]
async fn a_sender_rotating_20_names_over_udp_logs_log2_lines_and_one_summary() {
    let capture = Capture::install();
    let service = ListenService::for_tests();
    service.apply(vec![mic("guest", "GUEST_EN", Some("127.0.0.1"))]);
    service.start(addr("127.0.0.1:0"));
    let bound = wait_for(&service, "bound", |s| s.socket.state == SocketState::Bound).await;
    let vban: SocketAddr = bound.socket.local_addr.unwrap().parse().unwrap();
    let tx = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut rotating: Vec<VbanEncoder> = (0..20)
        .map(|k| VbanEncoder::new(&format!("ROT{k:02}"), 48_000, 1, VbanSampleType::Int16))
        .collect();
    for _ in 0..5 {
        for encoder in &mut rotating {
            tx.send_to(&next_packet(encoder), vban).await.unwrap();
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // one socket, in order: once the guest's packet counts, the flood was handled
    tx.send_to(&next_packet(&mut guest_encoder()), vban)
        .await
        .unwrap();
    wait_for(&service, "the closing guest packet", |s| {
        s.mics[0].packets == 1
    })
    .await;
    let lines = capture.events_with_message("VBAN stream not assigned to any mic");
    let names: Vec<&str> = lines
        .iter()
        .filter_map(|line| line.field("names"))
        .collect();
    assert_eq!(
        names,
        vec!["1", "2", "4", "8", "16", "32", "64"],
        "100 packets of 20 rotating names: one line per power of two, not 100"
    );
    let summaries = capture.events_with_message("rotate through more than the names kept");
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].field("names"), Some("17"));
}

/// Sends `rounds` rounds of 20 rotating names through a real socket, each
/// name `burst` packets in a row (VB senders burst 2–4); returns the
/// unassigned-stream INFO lines logged and the packets sent.
async fn rotating_bursts(burst: usize, rounds: usize) -> (usize, u64) {
    let capture = Capture::install();
    let service = ListenService::for_tests();
    service.apply(vec![mic("guest", "GUEST_EN", Some("127.0.0.1"))]);
    service.start(addr("127.0.0.1:0"));
    let bound = wait_for(&service, "bound", |s| s.socket.state == SocketState::Bound).await;
    let vban: SocketAddr = bound.socket.local_addr.unwrap().parse().unwrap();
    let tx = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut rotating: Vec<VbanEncoder> = (0..20)
        .map(|k| VbanEncoder::new(&format!("ROT{k:02}"), 48_000, 1, VbanSampleType::Int16))
        .collect();
    let mut sent = 0u64;
    for _ in 0..rounds {
        for encoder in &mut rotating {
            for _ in 0..burst {
                tx.send_to(&next_packet(encoder), vban).await.unwrap();
                sent += 1;
            }
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // one socket, in order: once the guest's packet counts, the flood was handled
    tx.send_to(&next_packet(&mut guest_encoder()), vban)
        .await
        .unwrap();
    wait_for(&service, "the closing guest packet", |s| {
        s.mics[0].packets == 1
    })
    .await;
    let lines = capture
        .events_with_message("VBAN stream not assigned to any mic")
        .len()
        + capture
            .events_with_message("rotate through more than the names kept")
            .len();
    (lines, sent)
}

#[tokio::test]
async fn rotating_names_in_bursts_of_2_and_4_log_logarithmically() {
    for (burst, rounds) in [(2, 10), (4, 6)] {
        let (lines, sent) = rotating_bursts(burst, rounds).await;
        // each gate passes at most log2(N) + 1 times, plus the one summary
        let bound = 2 * (u64::from(sent.ilog2()) + 1) + 1;
        assert!(
            (1..=bound).contains(&u64::try_from(lines).unwrap()),
            "bursts of {burst}: {lines} lines for {sent} packets (bound {bound})"
        );
    }
}

#[tokio::test]
async fn a_failed_rebind_shows_none_of_the_last_sessions_counters() {
    // a fixed port, so the rebind can be made to fail
    let fixed = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let service = ListenService::for_tests();
    service.apply(vec![mic("guest", "GUEST_EN", Some("127.0.0.1"))]);
    service.start(fixed);
    wait_for(&service, "bound", |s| s.socket.state == SocketState::Bound).await;
    let tx = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut guest = guest_encoder();
    for _ in 0..3 {
        tx.send_to(&next_packet(&mut guest), fixed).await.unwrap();
    }
    wait_for(&service, "3 packets", |s| s.mics[0].packets == 3).await;
    service.apply(Vec::new());
    wait_for(&service, "closed", |s| s.socket.state == SocketState::Idle).await;
    let _holder = std::net::UdpSocket::bind(fixed).expect("the port was released");
    service.apply(vec![mic("guest", "GUEST_2", None)]);
    let status = wait_for(&service, "retrying", |s| {
        s.socket.state == SocketState::Retrying
    })
    .await;
    let guest = &status.mics[0];
    assert_eq!(
        (guest.state, guest.packets, guest.sender.as_deref()),
        (MicState::Waiting, 0, None),
        "never the last session's numbers under the new stream name"
    );
}

#[tokio::test]
async fn real_udp_packets_reach_the_mic_through_the_socket() {
    let service = ListenService::for_tests();
    service.apply(vec![mic("guest", "GUEST_EN", Some("127.0.0.1"))]);
    service.start(addr("127.0.0.1:0"));
    let bound = wait_for(&service, "bound", |s| s.socket.state == SocketState::Bound).await;
    let vban: SocketAddr = bound.socket.local_addr.unwrap().parse().unwrap();
    let tx = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut guest = guest_encoder();
    for k in 0..12 {
        tx.send_to(&next_packet(&mut guest), vban).await.unwrap();
        if k % 4 == 3 {
            tokio::time::sleep(Duration::from_millis(5)).await; // Voicemeeter-like bursts of 4
        }
    }
    let status = wait_for(&service, "12 packets", |s| s.mics[0].packets == 12).await;
    let mic = &status.mics[0];
    assert_eq!(
        (mic.state, mic.format, mic.frames_per_packet),
        (MicState::Receiving, Some(MONO_48K), Some(256))
    );
    assert_eq!(mic.sender, Some(tx.local_addr().unwrap().to_string()));
}

// ---- the counter rule's and the chain's counters (C1a-3) -------------------

#[tokio::test]
async fn the_verdicts_land_in_their_counters_and_the_tally_feeds_the_gate() {
    let t0 = Instant::now();
    let mut health = ListenHealth::default();
    health.set_mics(&[], &["guest"]);
    let gap = SequenceVerdict::Gap {
        missing: 3,
        silence_frames: 768,
    };
    let tallies: Vec<(u64, u64)> = [
        (SequenceVerdict::InOrder, false),
        (gap, false),
        (gap, true),
        (SequenceVerdict::Late, false),
        (SequenceVerdict::Resync, false),
    ]
    .into_iter()
    .map(|(verdict, dropped)| {
        let tally = health.record_packet("guest", seen(t0), verdict, dropped);
        (tally.events, tally.dropped_blocks)
    })
    .collect();
    assert_eq!(tallies, vec![(0, 0), (1, 0), (2, 1), (1, 0), (1, 0)]);
    assert_eq!(health.record_other_sender("guest"), 1);
    assert_eq!(health.record_other_sender("nobody"), 0);
    let mic = &health.snapshot(&[mic("guest", "GUEST_EN", None)], t0).mics[0];
    assert_eq!(
        (
            mic.packets,
            mic.lost_packets,
            mic.late_packets,
            mic.resyncs,
            mic.dropped_blocks,
            mic.other_sender_packets
        ),
        (5, 6, 1, 1, 1, 1)
    );
}

#[tokio::test]
async fn packets_per_second_is_measured_between_ticks() {
    let t0 = Instant::now();
    let mut health = ListenHealth::default();
    health.set_mics(&[], &["guest"]);
    health.on_tick(t0);
    for k in 0..375u64 {
        let at = t0 + Duration::from_millis(k * 2);
        health.record_packet("guest", seen(at), SequenceVerdict::InOrder, false);
    }
    health.on_tick(t0 + Duration::from_secs(2));
    let mics = vec![mic("guest", "GUEST_EN", None)];
    let mic = &health.snapshot(&mics, t0 + Duration::from_secs(2)).mics[0];
    assert_eq!(mic.packets_per_sec, 187.5, "375 packets in 2 s");
    let silent = &health.snapshot(&mics, t0 + Duration::from_secs(4)).mics[0];
    assert_eq!(silent.packets_per_sec, 0.0, "no audio: no rate shown");
}

#[tokio::test]
async fn rejected_senders_are_counted_by_kind_and_keep_the_16_most_recent() {
    let t0 = Instant::now();
    let mut health = ListenHealth::default();
    let ip = addr(OTHER).ip();
    assert_eq!(health.note_reject(ip, VbanReject::NotVban, t0), 1);
    assert_eq!(
        health.note_reject(ip, VbanReject::NonAudio(0x40), t0),
        1,
        "a non-audio packet reads its own count"
    );
    assert_eq!(
        health.note_reject(ip, VbanReject::Corrupt, t0),
        2,
        "the WARN-gate total leaves non-audio out"
    );
    let rejected = &health.snapshot(&[], t0).rejected[0];
    assert_eq!(rejected.sender, "198.51.100.7");
    assert_eq!(
        (
            rejected.not_vban,
            rejected.non_audio,
            rejected.unsupported_codec,
            rejected.unsupported_type,
            rejected.corrupt
        ),
        (1, 1, 0, 0, 1)
    );
    for k in 0..20u8 {
        let other: IpAddr = format!("203.0.113.{k}").parse().unwrap();
        let at = t0 + Duration::from_millis(u64::from(k) + 1);
        health.note_reject(other, VbanReject::NotVban, at);
    }
    assert_eq!(health.snapshot(&[], t0).rejected.len(), RECENT_CAP);
}

#[tokio::test]
async fn a_chain_of_an_older_update_cannot_write_and_a_kept_mics_chain_can() {
    let t0 = Instant::now();
    let mics = vec![mic("guest", "GUEST_EN", None)];
    let mut health = ListenHealth::default();
    let old = health.set_mics(&[], &["guest"]);
    let new = health.set_mics(&[], &["guest"]);
    assert_ne!(old, new);
    health.record_chain("guest", old, 5, Some(-20.0), None);
    health.record_chain("guest", new, 1, Some(-30.0), None);
    assert_eq!(
        health.snapshot(&mics, t0).mics[0].frames_out,
        1,
        "the older chain is ignored"
    );
    health.set_mics(&["guest"], &[]); // a rename: the mic is kept
    health.record_chain("guest", new, 1, None, None);
    assert_eq!(
        health.snapshot(&mics, t0).mics[0].frames_out,
        2,
        "the kept chain keeps counting"
    );
    health.record_packet("guest", seen(t0), SequenceVerdict::InOrder, false);
    let refused = "nepodporovaná vzorkovacia frekvencia 11025 Hz";
    health.record_chain("guest", new, 0, None, Some(refused));
    let mic = &health.snapshot(&mics, t0 + Duration::from_millis(100)).mics[0];
    assert_eq!(
        (mic.state, mic.error.as_deref()),
        (MicState::Error, Some(refused))
    );
    let silent = &health.snapshot(&mics, t0 + Duration::from_secs(3)).mics[0];
    assert_eq!(
        (silent.state, silent.level_dbfs, silent.voiced),
        (MicState::NoAudio, None, false)
    );
}

#[tokio::test]
async fn a_mics_formats_are_counted_for_its_chain_and_go_with_the_session() {
    let mut health = ListenHealth::default();
    let generation = health.set_mics(&[], &["guest"]);
    assert_eq!(health.record_format("guest", generation), 1);
    assert_eq!(health.record_format("guest", generation), 2);
    assert_eq!(
        health.record_format("guest", generation + 1),
        0,
        "another update's chain"
    );
    assert_eq!(health.record_format("nobody", generation), 0);
    health.end_session();
    let next = health.set_mics(&[], &["guest"]);
    assert_eq!(
        health.record_format("guest", next),
        1,
        "the gate starts over with the session"
    );
}

// ---- the hand-over (C1a-3): via handle_datagram, explicit instants ---------
// On the current-thread test runtime a mic's chain task cannot run before the
// test awaits, so `queued` shows exactly what the receive path handed over.

#[tokio::test]
async fn a_counter_gap_inserts_silence_and_counts_the_lost_packets() {
    let (service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    let mut guest = guest_encoder();
    for _ in 0..2 {
        router.handle_datagram(&next_packet(&mut guest), addr(GUEST), t0);
    }
    guest.skip(2);
    router.handle_datagram(&next_packet(&mut guest), addr(GUEST), t0);
    let mic = status_of(&service, "guest", t0);
    assert_eq!(
        (mic.packets, mic.lost_packets, mic.late_packets, mic.resyncs),
        (3, 2, 0, 0)
    );
    assert_eq!(router.queued("guest"), vec![(0, 256), (0, 256), (512, 256)]);
}

#[tokio::test]
async fn a_late_or_duplicate_packet_is_dropped_and_counted() {
    let (service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    let mut guest = guest_encoder();
    let packets: Vec<Vec<u8>> = (0..3).map(|_| next_packet(&mut guest)).collect();
    for packet in packets.iter().chain([&packets[1], &packets[2]]) {
        router.handle_datagram(packet, addr(GUEST), t0);
    }
    let mic = status_of(&service, "guest", t0);
    assert_eq!((mic.packets, mic.late_packets, mic.lost_packets), (5, 2, 0));
    assert_eq!(
        router.queued("guest").len(),
        3,
        "late packets never reach the chain"
    );
}

#[tokio::test]
async fn a_jump_of_more_than_a_second_resyncs_and_counting_goes_on() {
    let (service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    let mut guest = guest_encoder();
    router.handle_datagram(&next_packet(&mut guest), addr(GUEST), t0);
    guest.skip(187); // exactly one second of 256-frame packets
    router.handle_datagram(&next_packet(&mut guest), addr(GUEST), t0);
    guest.skip(188); // one packet more than a second: a sender restart
    router.handle_datagram(&next_packet(&mut guest), addr(GUEST), t0);
    router.handle_datagram(&next_packet(&mut guest), addr(GUEST), t0);
    let mic = status_of(&service, "guest", t0);
    assert_eq!((mic.lost_packets, mic.resyncs, mic.packets), (187, 1, 4));
    let silences: Vec<usize> = router
        .queued("guest")
        .iter()
        .map(|(silence, _)| *silence)
        .collect();
    assert_eq!(
        silences,
        vec![0, 187 * 256, 0, 0],
        "a resync inserts nothing"
    );
}

#[tokio::test]
async fn the_counter_wraps_at_u32_max_without_a_gap() {
    let (service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    let mut guest = guest_encoder().starting_at(u32::MAX - 1);
    for _ in 0..4 {
        router.handle_datagram(&next_packet(&mut guest), addr(GUEST), t0);
    }
    let mic = status_of(&service, "guest", t0);
    assert_eq!(
        (mic.packets, mic.lost_packets, mic.late_packets, mic.resyncs),
        (4, 0, 0, 0)
    );
}

#[tokio::test]
async fn a_full_queue_drops_the_oldest_block_and_counts_it() {
    // The chain task cannot run before this test awaits (current-thread
    // runtime), so the queue fills exactly as on a box whose chain fell
    // behind — and the receive path never waits.
    let (service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    let mut guest = guest_encoder();
    for _ in 0..QUEUE_CAPACITY + 5 {
        router.handle_datagram(&next_packet(&mut guest), addr(GUEST), t0);
    }
    assert_eq!(status_of(&service, "guest", t0).dropped_blocks, 5);
    assert_eq!(router.queued("guest").len(), QUEUE_CAPACITY);
}

#[tokio::test]
async fn a_second_sender_of_the_stream_is_ignored_until_the_first_is_silent_for_3_s() {
    let (service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    let (mut first, mut second) = (guest_encoder(), guest_encoder().starting_at(5_000));
    router.handle_datagram(&next_packet(&mut first), addr(GUEST), t0);
    let t1 = t0 + Duration::from_millis(1_000);
    router.handle_datagram(&next_packet(&mut second), addr(OTHER), t1);
    let mic = status_of(&service, "guest", t1);
    assert_eq!((mic.packets, mic.other_sender_packets), (1, 1));
    assert_eq!(mic.sender.as_deref(), Some(GUEST));
    let t3 = t0 + Duration::from_millis(3_000);
    router.handle_datagram(&next_packet(&mut second), addr(OTHER), t3);
    let mic = status_of(&service, "guest", t3);
    assert_eq!(
        (mic.packets, mic.other_sender_packets, mic.resyncs),
        (2, 1, 0),
        "the new sender starts its own count: no resync"
    );
    assert_eq!(mic.sender.as_deref(), Some(OTHER));
}

#[tokio::test]
async fn lost_packet_warnings_follow_the_power_of_two_gate() {
    let capture = Capture::install();
    let (service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    let mut guest = guest_encoder();
    router.handle_datagram(&next_packet(&mut guest), addr(GUEST), t0);
    for _ in 0..5 {
        guest.skip(1);
        router.handle_datagram(&next_packet(&mut guest), addr(GUEST), t0);
    }
    assert_eq!(status_of(&service, "guest", t0).lost_packets, 5);
    let warnings = capture.events_with_message("mic lost VBAN packets");
    let events: Vec<&str> = warnings.iter().filter_map(|w| w.field("events")).collect();
    assert_eq!(events, vec!["1", "2", "4"]);
}

#[tokio::test]
async fn a_rename_keeps_the_chain_and_a_new_channel_restarts_it() {
    let (service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    let mut guest = guest_encoder();
    for _ in 0..3 {
        router.handle_datagram(&next_packet(&mut guest), addr(GUEST), t0);
    }
    let mut renamed = mic("guest", "GUEST_EN", None);
    renamed.name = "Hosť z Londýna".into();
    router.update(&[renamed]);
    assert_eq!(
        router.queued("guest").len(),
        3,
        "the same chain (and its queue) goes on"
    );
    assert_eq!(status_of(&service, "guest", t0).packets, 3);
    let mut right = mic("guest", "GUEST_EN", None);
    right.channel = MicChannel::Right;
    router.update(&[right]);
    assert!(
        router.queued("guest").is_empty(),
        "another channel: a new chain"
    );
    assert_eq!(status_of(&service, "guest", t0).packets, 0);
}

#[tokio::test]
async fn rejects_are_counted_per_sender_and_kind() {
    let (service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    let good = next_packet(&mut guest_encoder());
    let with = |index: usize, value: u8| {
        let mut bytes = good.clone();
        bytes[index] = value;
        bytes
    };
    router.handle_datagram(b"hello", addr(GUEST), t0);
    router.handle_datagram(&with(4, 0x40 | 3), addr(GUEST), t0); // VBAN-TEXT
    router.handle_datagram(&with(7, 0x10 | 1), addr(GUEST), t0); // VBCA codec
    router.handle_datagram(&with(7, 0x05), addr(GUEST), t0); // FLOAT64
    router.handle_datagram(&good[..good.len() - 2], addr(GUEST), t0); // one sample short
    router.handle_datagram(b"x", addr(OTHER), t0);
    let status = service.with_health(|health| health.snapshot(&[], t0));
    assert_eq!(status.rejected.len(), 2);
    let guest = status
        .rejected
        .iter()
        .find(|r| r.sender == "192.0.2.10")
        .unwrap();
    assert_eq!(
        (
            guest.not_vban,
            guest.non_audio,
            guest.unsupported_codec,
            guest.unsupported_type,
            guest.corrupt
        ),
        (1, 1, 1, 1, 1)
    );
    assert_eq!(status_of(&service, "guest", t0).packets, 0);
}

#[tokio::test]
async fn non_audio_vban_is_counted_but_logged_at_debug_only() {
    let capture = Capture::install();
    let (service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    let mut text = next_packet(&mut guest_encoder());
    text[4] = 0x40 | 3;
    for _ in 0..4 {
        router.handle_datagram(&text, addr(GUEST), t0);
    }
    let warnings: Vec<_> = capture
        .events(MIC_TARGET)
        .into_iter()
        .filter(|event| event.level == tracing::Level::WARN)
        .collect();
    assert!(
        warnings.is_empty(),
        "VB-Matrix's VBAN-TEXT is normal traffic: {warnings:?}"
    );
    let ignored = capture.events_with_message("ignored a non-audio VBAN packet");
    assert_eq!(ignored.len(), 4);
    assert_eq!(ignored[3].field("non_audio"), Some("4"));
    let status = service.with_health(|health| health.snapshot(&[], t0));
    assert_eq!(status.rejected[0].non_audio, 4);
}

#[tokio::test]
async fn non_audio_packets_take_no_slot_of_the_reject_warn_gate() {
    // A VB-Matrix host sends VBAN-TEXT / SERVICE all the time; its rare
    // garbage datagrams still WARN on their own 1st, 2nd, 4th … count.
    let capture = Capture::install();
    let (_service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    let mut text = next_packet(&mut guest_encoder());
    text[4] = 0x40 | 3;
    for _ in 0..3 {
        for _ in 0..5 {
            router.handle_datagram(&text, addr(GUEST), t0);
        }
        router.handle_datagram(b"garbage", addr(GUEST), t0);
    }
    router.handle_datagram(b"x", addr(OTHER), t0);
    let warned = capture.events_with_message("dropped a datagram that is not usable VBAN audio");
    let totals: Vec<(&str, &str)> = warned
        .iter()
        .filter_map(|line| Some((line.field("from")?, line.field("total")?)))
        .collect();
    assert_eq!(
        totals,
        vec![(GUEST, "1"), (GUEST, "2"), (OTHER, "1")],
        "18 rejects of the guest host, 15 of them VBAN-TEXT: its garbage counts 1, 2, 3"
    );
}

#[tokio::test]
async fn a_second_persistent_reject_sender_keeps_its_own_power_of_two_warnings() {
    // Below the 17th sender nothing was evicted yet, so every sender's own
    // count is a true count: a second host sending garbage after the first
    // one logs its 1st, 2nd, 4th, 8th … reject like the first did, instead of
    // being gated by the session total the first host already pushed up.
    const FIRST: &str = "198.51.100.1:6980";
    const SECOND: &str = "198.51.100.2:6980";
    let capture = Capture::install();
    let (_service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    for _ in 0..3 {
        router.handle_datagram(b"garbage", addr(FIRST), t0);
    }
    for _ in 0..8 {
        router.handle_datagram(b"garbage", addr(SECOND), t0);
    }
    let warned = capture.events_with_message("dropped a datagram that is not usable VBAN audio");
    let totals: Vec<(&str, &str)> = warned
        .iter()
        .filter_map(|line| Some((line.field("from")?, line.field("total")?)))
        .collect();
    assert_eq!(
        totals,
        vec![
            (FIRST, "1"),
            (FIRST, "2"),
            (SECOND, "1"),
            (SECOND, "2"),
            (SECOND, "4"),
            (SECOND, "8")
        ],
        "3 rejects of the first host, then 8 of the second: each on its own 1, 2, 4, 8"
    );
}

#[tokio::test]
async fn rejected_senders_rotating_past_the_kept_count_cannot_warn_on_every_datagram() {
    // 40 senders take turns, more than the 16 the reject map keeps: each one is
    // evicted before it returns, so its own count restarts at 1 every time and
    // would pass the per-sender gate on every datagram. The session-wide counts
    // must bound the WARN like they bound the unassigned-stream lines.
    let capture = Capture::install();
    let (_service, mut router) = router_for(vec![mic("guest", "GUEST_EN", None)]);
    let t0 = Instant::now();
    let senders: Vec<SocketAddr> = (1..=40)
        .map(|k| addr(&format!("198.51.100.{k}:6980")))
        .collect();
    let mut sent = 0u64;
    for _ in 0..5 {
        for from in &senders {
            let at = t0 + Duration::from_millis(sent);
            router.handle_datagram(b"garbage", *from, at);
            sent += 1;
        }
    }
    assert_eq!(sent, 200);
    let warned = capture.events_with_message("dropped a datagram that is not usable VBAN audio");
    // Below the 17th counted sender nothing can have been evicted yet, so up to
    // RECENT_CAP senders log their first reject on their own count; from the
    // 17th on each session gate passes at most log2(N) + 1 times in N datagrams.
    let bound = RECENT_CAP as u64 + 2 * (u64::from(sent.ilog2()) + 1);
    let lines = u64::try_from(warned.len()).unwrap();
    assert!(
        (1..=bound).contains(&lines),
        "40 senders rotating through a map of {RECENT_CAP}: {lines} WARN lines for {sent} \
         garbage datagrams (bound {bound})"
    );
    let summaries = capture.events_with_message("rotate through more than the senders kept");
    assert_eq!(
        summaries.len(),
        1,
        "one summary marks the first eviction of a refused sender"
    );
}

#[tokio::test]
async fn real_udp_packets_come_out_as_16_khz_frames_at_the_tone_level() {
    let service = ListenService::for_tests();
    service.apply(vec![mic("guest", "GUEST_EN", Some("127.0.0.1"))]);
    service.start(addr("127.0.0.1:0"));
    let bound = wait_for(&service, "bound", |s| s.socket.state == SocketState::Bound).await;
    let vban: SocketAddr = bound.socket.local_addr.unwrap().parse().unwrap();
    let tx = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut guest = guest_encoder();
    // 75 packets = 19 200 frames = 20 chunks of 20 ms = 6 400 samples = 4
    // frames; the 4th completes only with the 75th packet (the Python mirror
    // of rubato's Fft: the last frame −9.03 dBFS)
    let block = tone(48_000, 1_000.0, 0.5, 0, 75 * 256, 1);
    for (k, chunk) in block.chunks(256).enumerate() {
        tx.send_to(&guest.packet(chunk).unwrap(), vban)
            .await
            .unwrap();
        if k % 4 == 3 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    let status = wait_for(&service, "4 frames counted", |s| s.mics[0].frames_out == 4).await;
    let mic = &status.mics[0];
    assert_eq!(
        (mic.packets, mic.lost_packets, mic.state),
        (75, 0, MicState::Receiving)
    );
    let level = mic.level_dbfs.unwrap();
    assert!(
        (-9.6..=-8.5).contains(&level),
        "1 kHz at half scale ≈ −9.03 dBFS: {level}"
    );
    assert!(mic.voiced);
}
