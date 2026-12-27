//! The Dante mics (#852): the tap's continuity rule and rings, the reframing
//! of dlink-sized blocks into the chain's exact 100 ms frames, dlink's own
//! config check of the device Presenter asks for, and the supervisor driven
//! through a fake device (the only mock: the external `dlink` boundary — the
//! tap, drain, chain, health and frame channel are the real ones).

use std::f32::consts::PI;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use presenter_core::audio::level::rms_dbfs;
use presenter_core::audio::vban::f32_to_int16;
use presenter_core::listen::mics::{
    DanteInput, MicChannel, MicConfig, MicLanguage, MicRole, MicTransport,
};
use presenter_core::listen::status::{DanteState, MicState};

use super::link::{dlink_config, ChannelFlow, DanteBackend, LinkPlan, RunningLink};
use super::tap::{continuity, tap, Continuity, Tap, RING_SAMPLES};
use super::*;
use crate::listen::mic_chain::{Block, MicChain};

/// dlink's app block at 16 kHz on a 48 kHz network: 128 device frames → 42⅔.
const DLINK_BLOCKS: [usize; 3] = [43, 43, 42];

fn tone(samples: usize, offset: usize) -> Vec<f64> {
    (0..samples)
        .map(|i| 0.5 * (2.0 * PI * 1_000.0 * (offset + i) as f32 / 16_000.0).sin() as f64)
        .collect()
}

/// One media-thread call of `tap` on channel 0 = `input`, at media time `start`.
fn feed(tap: &mut Tap, input: &[f64], channels: usize, start: Option<u64>) {
    let frames = input.len();
    let all: Vec<f64> = (0..channels).flat_map(|_| input.iter().copied()).collect();
    let mut out: Vec<f64> = Vec::new();
    let block = dlink::Block::new(frames, &all, &mut out);
    let mut block = match start {
        Some(start) => block.at(start),
        None => block,
    };
    dlink::Process::process(tap, &mut block);
}

#[test]
fn the_continuity_rule_inserts_up_to_one_second_and_resyncs_beyond() {
    assert_eq!(continuity(None, Some(5), 16_000), Continuity::InOrder);
    assert_eq!(continuity(Some(5), None, 16_000), Continuity::InOrder);
    assert_eq!(
        continuity(Some(100), Some(100), 16_000),
        Continuity::InOrder
    );
    assert_eq!(continuity(Some(100), Some(101), 16_000), Continuity::Gap(1));
    assert_eq!(
        continuity(Some(100), Some(16_100), 16_000),
        Continuity::Gap(16_000)
    );
    assert_eq!(
        continuity(Some(100), Some(16_101), 16_000),
        Continuity::Resync
    );
    assert_eq!(
        continuity(Some(100), Some(99), 16_000),
        Continuity::Resync,
        "backwards"
    );
}

#[test]
fn dlink_sized_blocks_become_exact_100_ms_frames_with_nothing_lost() {
    let (mut tap, mut outputs) = tap(1);
    let mut chain = MicChain::new(MicChannel::Left);
    let mut fed: Vec<f32> = Vec::new();
    let mut frames: Vec<Vec<i16>> = Vec::new();
    let mut start = 0u64;
    // 1 s of audio: 375 blocks of 43/43/42 frames, drained every ~20 ms
    // (8 blocks ≈ 341 samples) as the supervisor does.
    for k in 0..375 {
        let size = DLINK_BLOCKS[k % 3];
        let input = tone(size, start as usize);
        fed.extend(input.iter().map(|&x| x as f32));
        feed(&mut tap, &input, 1, Some(start));
        start += size as u64;
        if k % 8 == 7 {
            let samples = outputs.drain(0);
            frames.extend(
                chain
                    .push(&Block {
                        format: DANTE_BLOCK_FORMAT,
                        silence_frames: 0,
                        samples,
                    })
                    .frames,
            );
        }
    }
    frames.extend(
        chain
            .push(&Block {
                format: DANTE_BLOCK_FORMAT,
                silence_frames: 0,
                samples: outputs.drain(0),
            })
            .frames,
    );
    assert_eq!(fed.len(), 16_000, "375 blocks of 42⅔ frames = 1 s");
    assert_eq!(frames.len(), 10, "ten whole 100 ms frames");
    assert!(frames.iter().all(|frame| frame.len() == 1_600));
    let expected: Vec<i16> = fed.iter().copied().map(f32_to_int16).collect();
    assert_eq!(
        frames.concat(),
        expected,
        "16 kHz passes through untouched, in order"
    );
    let level = rms_dbfs(&frames[9]);
    assert!(
        (level - -9.03).abs() < 0.05,
        "a half-scale tone, got {level}"
    );
    let counters = &outputs.counters;
    assert_eq!(counters.overflow_samples.load(Ordering::Relaxed), 0);
    assert_eq!(counters.gaps.load(Ordering::Relaxed), 0);
}

#[test]
fn a_skipped_stretch_is_silence_and_a_long_jump_is_a_resync() {
    let (mut tap, mut outputs) = tap(2);
    feed(&mut tap, &[0.25; 43], 2, Some(1_000));
    feed(&mut tap, &[0.25; 43], 2, Some(1_043 + 100));
    for channel in 0..2 {
        let samples = outputs.drain(channel);
        assert_eq!(samples.len(), 43 + 100 + 43, "channel {channel}");
        assert!(
            samples[43..143].iter().all(|&x| x == 0.0),
            "the gap is silence"
        );
        assert!(samples[143..].iter().all(|&x| x == 0.25));
    }
    feed(&mut tap, &[0.25; 43], 2, Some(1_186 + 16_001));
    assert_eq!(
        outputs.drain(0).len(),
        43,
        "a jump over 1 s inserts nothing"
    );
    assert_eq!(outputs.drain(1).len(), 43);
    assert_eq!(outputs.counters.gaps.load(Ordering::Relaxed), 1);
    assert_eq!(outputs.counters.resyncs.load(Ordering::Relaxed), 1);
    dlink::Process::discontinuity(&mut tap);
    assert_eq!(
        outputs.counters.resyncs.load(Ordering::Relaxed),
        2,
        "dlink's own skip signal is counted as a resync"
    );
    feed(&mut tap, &[0.25; 43], 2, Some(5));
    assert_eq!(
        outputs.drain(1).len(),
        43,
        "after a reopen the next block starts over"
    );
}

#[test]
fn a_full_ring_drops_what_does_not_fit_and_counts_it() {
    let (mut tap, mut outputs) = tap(1);
    let mut start = 0;
    while start < RING_SAMPLES as u64 + 430 {
        feed(&mut tap, &[0.1; 43], 1, Some(start));
        start += 43;
    }
    let dropped = outputs.counters.overflow_samples.load(Ordering::Relaxed);
    assert_eq!(outputs.drain(0).len(), RING_SAMPLES);
    assert_eq!(dropped, start - RING_SAMPLES as u64);
}

fn input(channel: &str) -> DanteInput {
    DanteInput {
        channel: channel.to_string(),
    }
}

fn plan(rate: u32, device: &str) -> LinkPlan {
    LinkPlan {
        device: device.to_string(),
        interface: "enp2s0.70".to_string(),
        network_rate: rate,
        state_file: std::env::temp_dir().join("presenter-dante-test.toml"),
        channels: vec![
            input("mic 1"),
            input("mic 2"),
            input("mic 3"),
            input("mic 4"),
        ],
    }
}

#[test]
fn dlink_accepts_the_device_presenter_asks_for() {
    for rate in [96_000, 48_000] {
        let config = dlink_config(&plan(rate, DEFAULT_DEVICE_NAME));
        assert!(config.converts(), "16 kHz app on a {rate} Hz network");
        assert_eq!(config.device_rate(), rate);
        let device = config.device();
        assert!(device.is_ok(), "{rate}: {device:?}");
        let split = config.split().unwrap();
        assert!(split.rx_path_ns <= dlink::REFERENCE_PATH_NS, "{split:?}");
    }
    let refused = dlink_config(&plan(48_000, "bad name!")).device();
    assert!(
        refused.is_err_and(|problems| problems.iter().any(|p| p.contains("name"))),
        "dlink names the problem of a bad device name"
    );
}

#[test]
fn the_rx_flows_take_the_device_slot_ports() {
    // #947 (dstack#264, dlink v0.6.117+): every device binds fixed flow ports
    // from its slot inside dstack's range, which the generic Dante-leg filter
    // accepts on every PC. presenter sets no port base of its own (a fixed
    // base would overlap another slot's block).
    let device = dlink_config(&plan(96_000, DEFAULT_DEVICE_NAME))
        .device()
        .expect("device");
    assert_eq!(device.rx_port_base, None);
}

fn read(variables: &[(&str, &str)]) -> DanteEnv {
    let env = Env::of(variables);
    DanteEnv::read(&env, &Shared::read(&env))
}

#[test]
fn the_env_settings_default_and_place_the_state_file_next_to_the_database() {
    let env = read(&[
        (IFACE_ENV, "  "),
        ("PRESENTER_DB_URL", "sqlite:///opt/presenter/presenter.db"),
    ]);
    assert_eq!(env.interface, None, "blank = no Dante on this box");
    assert_eq!(env.device, "presenter-listen");
    assert_eq!(env.network_rate, 96_000);
    assert_eq!(
        env.state_file,
        std::path::Path::new("/opt/presenter/dante-listen.toml")
    );
    let env = read(&[
        (IFACE_ENV, " enp2s0.70 "),
        (NAME_ENV, "snv-listen"),
        (RATE_ENV, "48000"),
    ]);
    assert_eq!(
        (
            env.interface.as_deref(),
            env.device.as_str(),
            env.network_rate
        ),
        (Some("enp2s0.70"), "snv-listen", 48_000)
    );
    assert_eq!(read(&[(RATE_ENV, "fast")]).network_rate, 96_000);
}

// ---- the supervisor, through a fake device -------------------------------

#[derive(Default)]
struct FakeDevice {
    starts: Mutex<Vec<LinkPlan>>,
    stops: AtomicUsize,
    tap: Mutex<Option<Tap>>,
    flows: Mutex<Vec<ChannelFlow>>,
    ended: Mutex<Option<String>>,
    refuse: Mutex<Option<String>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

struct FakeBackend(Arc<FakeDevice>);
struct FakeLink(Arc<FakeDevice>);

impl DanteBackend for FakeBackend {
    fn start(&self, plan: &LinkPlan, tap: Tap) -> Result<Box<dyn RunningLink>, String> {
        if let Some(error) = lock(&self.0.refuse).clone() {
            return Err(error);
        }
        lock(&self.0.starts).push(plan.clone());
        *lock(&self.0.tap) = Some(tap);
        *lock(&self.0.flows) = vec![ChannelFlow::default(); plan.channels.len()];
        *lock(&self.0.ended) = None;
        Ok(Box::new(FakeLink(Arc::clone(&self.0))))
    }
}

impl RunningLink for FakeLink {
    fn flows(&self) -> Vec<ChannelFlow> {
        lock(&self.0.flows).clone()
    }
    fn ended(&self) -> Option<String> {
        lock(&self.0.ended).clone()
    }
    fn stop(self: Box<Self>) {
        self.0.stops.fetch_add(1, Ordering::SeqCst);
    }
}

fn dante(id: &str, name: &str, channel: &str) -> MicConfig {
    MicConfig {
        id: id.to_string(),
        name: name.to_string(),
        stream_name: String::new(),
        sender_ip: None,
        channel: MicChannel::Left,
        language: MicLanguage::En,
        role: MicRole::Guest,
        transport: MicTransport::Dante,
        dante: Some(DanteInput {
            channel: channel.to_string(),
        }),
    }
}

fn env(interface: Option<&str>) -> DanteEnv {
    read(&[(IFACE_ENV, interface.unwrap_or("")), (RATE_ENV, "48000")])
}

fn started(device: &FakeDevice) -> usize {
    lock(&device.starts).len()
}

async fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting until {what}");
}

/// The fake device's media thread: `blocks` dlink-sized blocks of a tone into
/// channel 0, its `written` count advanced like dlink's RX does.
fn play(device: &FakeDevice, start: &mut u64, blocks: usize) {
    let mut tap = lock(&device.tap);
    let Some(tap) = tap.as_mut() else { return };
    let channels = lock(&device.flows).len();
    for k in 0..blocks {
        let input = tone(DLINK_BLOCKS[k % 3], *start as usize);
        feed(tap, &input, channels, Some(*start));
        *start += input.len() as u64;
    }
    for flow in lock(&device.flows).iter_mut() {
        flow.written = *start * 3;
        flow.source = Some("Mic 1@stagebox-1 (prijíma)".into());
    }
}

/// A VBAN mic of a saved list.
fn vban(id: &str, stream: &str) -> MicConfig {
    MicConfig {
        transport: MicTransport::Vban,
        dante: None,
        stream_name: stream.to_string(),
        ..dante(id, id, "x")
    }
}

/// The published mics' ids, in order.
fn mic_ids(service: &ListenService) -> Vec<String> {
    service
        .status()
        .mics
        .into_iter()
        .map(|mic| mic.config.id)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_device_starts_with_its_four_fixed_channels_and_no_saved_mic() {
    let service = ListenService::for_tests();
    let device = Arc::new(FakeDevice::default());
    let backend: Arc<dyn DanteBackend> = Arc::new(FakeBackend(Arc::clone(&device)));
    let mut frames = service.subscribe_frames("dante-mic-1");
    let mut frames_2 = service.subscribe_frames("dante-mic-2");
    tokio::spawn(supervise(service.clone(), backend, env(Some("enp2s0.70"))));
    // #933: the saved list stays empty, the device starts anyway
    wait_until("the device starts", || started(&device) == 1).await;
    let plan = lock(&device.starts)[0].clone();
    assert_eq!(
        plan.channels,
        vec![
            input("mic 1"),
            input("mic 2"),
            input("mic 3"),
            input("mic 4")
        ]
    );
    assert_eq!(
        (plan.interface.as_str(), plan.network_rate),
        ("enp2s0.70", 48_000)
    );
    assert_eq!(
        mic_ids(&service),
        ["dante-mic-1", "dante-mic-2", "dante-mic-3", "dante-mic-4"]
    );
    wait_until("running", || {
        service.status().dante.state == DanteState::Running
    })
    .await;
    let status = service.status();
    assert!(status.mics.iter().all(|mic| mic.config.is_dante()
        && mic.config.role == MicRole::Moderator
        && mic.state == MicState::Waiting));
    assert_eq!(
        status.recorder.mics.len(),
        4,
        "the recorder counts every fixed mic"
    );

    let mut start = 0;
    let mut got = (Vec::new(), Vec::new());
    for _ in 0..200 {
        play(&device, &mut start, 9);
        tokio::time::sleep(Duration::from_millis(15)).await;
        while let Ok(frame) = frames.try_recv() {
            got.0.push(frame);
        }
        while let Ok(frame) = frames_2.try_recv() {
            got.1.push(frame);
        }
        if got.0.len() >= 3 && got.1.len() >= 3 {
            break;
        }
    }
    assert!(
        got.0.len() >= 3 && got.1.len() >= 3,
        "both channels feed their own mic: {} / {}",
        got.0.len(),
        got.1.len()
    );
    assert!(got.0.iter().chain(&got.1).all(|frame| frame.len() == 1_600));
    let status = service.status();
    let mic = &status.mics[0];
    assert_eq!(mic.state, MicState::Receiving);
    assert_eq!(mic.sender.as_deref(), Some("Mic 1@stagebox-1 (prijíma)"));
    assert_eq!(mic.format, Some(DANTE_BLOCK_FORMAT));
    assert!(mic.frames_out >= 3 && mic.packets > 0, "{mic:?}");
    assert!(
        mic.level_dbfs.is_some_and(|l| (l - -9.03).abs() < 0.1),
        "{mic:?}"
    );

    // a saved VBAN list comes first and touches neither the device nor the
    // Dante mics' counters; a Dante mic in a list is never taken
    service.apply(vec![
        vban("guest", "GUEST_EN"),
        dante("interp", "Tlmočník", "Host EN"),
    ]);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        mic_ids(&service),
        [
            "guest",
            "dante-mic-1",
            "dante-mic-2",
            "dante-mic-3",
            "dante-mic-4"
        ]
    );
    assert_eq!(started(&device), 1, "the device keeps running");
    assert!(service.status().mics[1].frames_out >= mic.frames_out);
    service.apply(Vec::new());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        mic_ids(&service),
        ["dante-mic-1", "dante-mic-2", "dante-mic-3", "dante-mic-4"]
    );
    assert_eq!(
        (started(&device), device.stops.load(Ordering::SeqCst)),
        (1, 0),
        "an empty saved list never stops the device"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_silent_channel_never_reads_as_receiving() {
    let service = ListenService::for_tests();
    let device = Arc::new(FakeDevice::default());
    tokio::spawn(supervise(
        service.clone(),
        Arc::new(FakeBackend(Arc::clone(&device))),
        env(Some("enp2s0.70")),
    ));
    wait_until("the device starts", || started(&device) == 1).await;
    // the pump runs without a flow: blocks arrive, `written` never advances
    let mut start = 0;
    for _ in 0..20 {
        let flows_before = lock(&device.flows).clone();
        play(&device, &mut start, 9);
        *lock(&device.flows) = flows_before;
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    let mic = &service.status().mics[0];
    assert_eq!(
        (mic.state, mic.packets, mic.frames_out),
        (MicState::Waiting, 0, 0)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_dante_interface_there_is_no_device_and_no_dante_mic() {
    let service = ListenService::for_tests();
    let device = Arc::new(FakeDevice::default());
    tokio::spawn(supervise(
        service.clone(),
        Arc::new(FakeBackend(Arc::clone(&device))),
        env(None),
    ));
    service.apply(vec![vban("guest", "GUEST_EN")]);
    wait_until("no interface", || {
        service.status().dante.state == DanteState::NoInterface
    })
    .await;
    let status = service.status();
    assert!(status
        .dante
        .error
        .as_deref()
        .is_some_and(|e| e.contains("PRESENTER_LISTEN_DANTE_IFACE")));
    assert_eq!(mic_ids(&service), ["guest"], "only the saved VBAN mic");
    assert_eq!(started(&device), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_start_is_retried_and_shown() {
    let service = ListenService::for_tests();
    let device = Arc::new(FakeDevice::default());
    *lock(&device.refuse) = Some("no such interface".into());
    tokio::spawn(supervise(
        service.clone(),
        Arc::new(FakeBackend(Arc::clone(&device))),
        env(Some("eth9")),
    ));
    wait_until("retrying", || {
        service.status().dante.state == DanteState::Retrying
    })
    .await;
    let status = service.status();
    assert!(status
        .dante
        .error
        .as_deref()
        .is_some_and(|e| e.contains("no such interface")));
    assert!(status.mics[0]
        .error
        .as_deref()
        .is_some_and(|e| e.contains("no such interface")));
    *lock(&device.refuse) = None;
    wait_until("the retry after 1 s starts it", || started(&device) == 1).await;
    wait_until("running", || {
        service.status().dante.state == DanteState::Running
    })
    .await;
    assert_eq!(service.status().mics[0].error, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_vban_mic_beside_a_dante_mic_keeps_both_counters() {
    let service = ListenService::for_tests();
    let device = Arc::new(FakeDevice::default());
    tokio::spawn(supervise(
        service.clone(),
        Arc::new(FakeBackend(Arc::clone(&device))),
        env(Some("enp2s0.70")),
    ));
    // the REAL VBAN socket task beside it, on a loopback port
    tokio::spawn(crate::listen::vban_rx::supervise(
        service.clone(),
        "127.0.0.1:0".parse().unwrap(),
    ));
    let vban = vban("interp", "INTERP_SK");
    service.apply(vec![vban.clone()]);
    wait_until("the device starts", || started(&device) == 1).await;
    assert_eq!(
        lock(&device.starts)[0].channels.len(),
        4,
        "only the fixed four are channels"
    );
    wait_until("the VBAN socket binds", || {
        service.status().socket.state == presenter_core::listen::status::SocketState::Bound
    })
    .await;
    let mut start = 0;
    wait_until_frames(&service, &device, &mut start).await;
    let frames_of = |service: &ListenService, id: &str| {
        service
            .status()
            .mics
            .into_iter()
            .find(|m| m.config.id == id)
            .map(|m| m.frames_out)
    };
    let before = frames_of(&service, "dante-mic-1").unwrap_or(0);
    assert!(before > 0);
    // the VBAN mic goes: its socket closes and ends its session
    service.apply(Vec::new());
    wait_until("the VBAN socket closes", || {
        service.status().socket.state == presenter_core::listen::status::SocketState::Idle
    })
    .await;
    assert!(
        frames_of(&service, "dante-mic-1").is_some_and(|n| n >= before),
        "a closed VBAN socket keeps the Dante mic's counters"
    );
    assert_eq!(started(&device), 1, "and the Dante device runs on");
    // the VBAN mic comes back beside the Dante mic: the device is not touched
    service.apply(vec![vban]);
    wait_until("the VBAN socket binds again", || {
        service.status().socket.state == presenter_core::listen::status::SocketState::Bound
    })
    .await;
    assert!(frames_of(&service, "dante-mic-1").is_some_and(|n| n >= before));
    assert_eq!(frames_of(&service, "interp"), Some(0));
    assert_eq!(started(&device), 1);
}

#[test]
fn one_mic_id_switching_transport_is_owned_by_one_receiver_at_a_time() {
    use crate::listen::health::ListenHealth;
    for vban_first in [true, false] {
        let mut health = ListenHealth::default();
        let dante_gen = health.set_transport_mics(MicTransport::Dante, &[], &["guest"]);
        health.record_dante_block("guest", 43, None, false, Instant::now());
        // the save makes it a VBAN mic: each receiver applies its own list
        let apply_vban = |h: &mut ListenHealth| h.set_mics(&[], &["guest"]);
        let apply_dante =
            |h: &mut ListenHealth| h.set_transport_mics(MicTransport::Dante, &[], &[]);
        let vban_gen = if vban_first {
            let g = apply_vban(&mut health);
            apply_dante(&mut health);
            g
        } else {
            apply_dante(&mut health);
            apply_vban(&mut health)
        };
        assert!(
            !health.record_chain("guest", dante_gen, 1, None, None),
            "the old Dante chain can no longer write ({vban_first})"
        );
        assert!(health.record_chain("guest", vban_gen, 1, None, None));
        health.record_dante_block("guest", 43, None, false, Instant::now());
        let status = health.snapshot(&[dante("guest", "Hosť", "x")], Instant::now());
        assert_eq!(status.mics[0].packets, 0, "a VBAN mic takes no Dante block");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_that_ends_by_itself_is_restarted_and_a_new_device_starts_silent() {
    let service = ListenService::for_tests();
    let device = Arc::new(FakeDevice::default());
    tokio::spawn(supervise(
        service.clone(),
        Arc::new(FakeBackend(Arc::clone(&device))),
        env(Some("enp2s0.70")),
    ));
    wait_until("the device starts", || started(&device) == 1).await;
    let mut start = 0;
    wait_until_frames(&service, &device, &mut start).await;
    *lock(&device.ended) = Some("the interface went away".into());
    wait_until("retrying", || {
        service.status().dante.state == DanteState::Retrying
    })
    .await;
    assert!(service
        .status()
        .dante
        .error
        .is_some_and(|e| e.contains("the interface went away")));
    assert_eq!(device.stops.load(Ordering::SeqCst), 1);
    wait_until("the retry starts a new device", || started(&device) == 2).await;
    wait_until("running", || {
        service.status().dante.state == DanteState::Running
    })
    .await;
    // the new device's pump runs without a flow: its silence is never audio,
    // even within a second of the old device's last live block
    let packets = service.status().mics[0].packets;
    for _ in 0..10 {
        if let Some(tap) = lock(&device.tap).as_mut() {
            feed(tap, &tone(43, 0), 1, None);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(service.status().mics[0].packets, packets);
}

/// Plays until the chain of `dante-mic-1` wrote frames. Every mic is fed and has a
/// chain of its own, so "any mic" could be mic 2 while mic 1 still had none.
async fn wait_until_frames(service: &ListenService, device: &FakeDevice, start: &mut u64) {
    for _ in 0..300 {
        play(device, start, 9);
        tokio::time::sleep(Duration::from_millis(15)).await;
        let mics = service.status().mics;
        if mics
            .iter()
            .any(|m| m.config.id == "dante-mic-1" && m.frames_out > 0)
        {
            return;
        }
    }
    panic!("no frames");
}

#[test]
fn the_real_device_refuses_an_interface_the_box_does_not_have() {
    // the path the E2E server takes (settings-listen-dante.spec.ts): dlink itself
    // refuses at once, so the supervisor shows `retrying` with dlink's reason
    let dir = std::env::temp_dir().join(format!("presenter-dante-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut plan = plan(48_000, DEFAULT_DEVICE_NAME);
    plan.interface = "e2e-no-dante".to_string();
    plan.state_file = dir.join("dante-listen.toml");
    let (tap, _outputs) = tap(plan.channels.len());
    let started = std::time::Instant::now();
    let refused = DlinkBackend.start(&plan, tap).err();
    assert!(refused.is_some(), "a missing interface cannot start");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "refused without waiting for the start timeout"
    );
    let _removed = std::fs::remove_dir_all(&dir);
}

/// dstack#381, #1124: presenter-listen advertises a 4 ms Dante latency (1 ms
/// network latency + 3 ms receive buffer) at both network rates, the least dlink
/// takes for an RX-only device in its normal profile. The worst
/// arrival of two service days was 1.26 ms.
#[test]
fn the_device_advertises_a_4_ms_dante_latency() {
    for rate in [96_000, 48_000] {
        let split = dlink_config(&plan(rate, DEFAULT_DEVICE_NAME))
            .split()
            .unwrap();
        assert_eq!(split.latency_ns, 4_000_000, "{rate}: {split:?}");
        assert_eq!(split.network_latency_ns, 1_000_000, "{rate}: {split:?}");
    }
}
