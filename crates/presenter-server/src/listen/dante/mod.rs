//! The microphones' Dante device (#852, #933): Presenter's own, embedded
//! in-process through dstack's `dlink`, with the four mono RX channels of core
//! `fixed_mics`. What feeds a channel is Dante patching, never a setting of
//! Presenter: the device subscribes to nothing.
//!
//! [`supervise`] (started by `ListenService::start`) runs one device for as long
//! as the server lives, on a box that names a Dante interface
//! (`PRESENTER_LISTEN_DANTE_IFACE`, a per-site setting like `DANTE_SUBNET`). A
//! failed start or a device that ended by itself is tried again after
//! 1, 2, 4 … 60 s, WARN on power-of-two attempts (#484). Every [`DRAIN`] the
//! samples of each LIVE channel (its `written` count advanced within
//! [`LIVE_WINDOW`]) are cut and go to the mic's readers; those of a silent or
//! unpatched channel are dropped, so such a mic reads "waiting" / "no audio",
//! never "receiving" at −∞ dB.

mod inputs;
mod link;
#[cfg(any(test, feature = "test-helpers"))]
pub(crate) mod played;
mod tap;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use presenter_core::listen::mics::Mic;
use presenter_core::listen::status::{DanteState, DanteStatus};
use presenter_kit::{ticker, worth_a_line, Env};
use tokio::time::{sleep, Instant};
use tracing::{info, warn};

use self::inputs::DanteInputs;
pub(crate) use self::link::{DanteBackend, DlinkBackend};
use self::link::{LinkPlan, RunningLink};
use self::tap::{tap, TapOutputs};
use super::{retry_delay, ListenService, MIC_TARGET};
use crate::config::Shared;
use crate::state::stream_assets::dir_next_to_db;

/// The rate dlink converts every channel to, on the device's clock: what the
/// microphones' readers take.
pub(crate) const APP_RATE_HZ: u32 = 16_000;
/// The box's Dante interface; unset = no Dante device on this box.
pub(crate) const IFACE_ENV: &str = "PRESENTER_LISTEN_DANTE_IFACE";
/// The device's name in Dante Controller.
pub(crate) const NAME_ENV: &str = "PRESENTER_LISTEN_DANTE_NAME";
/// The network's sample rate.
pub(crate) const RATE_ENV: &str = "PRESENTER_LISTEN_DANTE_RATE";
pub(crate) const DEFAULT_DEVICE_NAME: &str = "presenter-listen";
/// dstack #90: the site's Dante network runs at 96 kHz.
pub(crate) const DEFAULT_NETWORK_RATE: u32 = 96_000;
/// The drain's period.
const DRAIN: Duration = Duration::from_millis(20);
/// A channel whose `written` count advanced this recently is live.
pub(crate) const LIVE_WINDOW: Duration = Duration::from_secs(1);
/// A device that ran this long before it ended starts its retry pause at 1 s
/// again.
const HEALTHY_AFTER: Duration = Duration::from_secs(30);
const NO_INTERFACE: &str =
    "Na tomto počítači nie je nastavené rozhranie Dante (PRESENTER_LISTEN_DANTE_IFACE) — kanály „mic 1“ až „mic 4“ tu nie sú.";

/// The box's Dante settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DanteEnv {
    pub(crate) interface: Option<String>,
    pub(crate) device: String,
    pub(crate) network_rate: u32,
    pub(crate) state_file: PathBuf,
}

impl DanteEnv {
    pub(crate) fn read(env: &Env, shared: &Shared) -> Self {
        Self {
            interface: env.text(IFACE_ENV),
            device: env.text_or(NAME_ENV, DEFAULT_DEVICE_NAME),
            network_rate: env.parsed(RATE_ENV).unwrap_or(DEFAULT_NETWORK_RATE),
            state_file: dir_next_to_db(&shared.database_url, "dante-listen.toml"),
        }
    }

    /// The device for `mics`; `None` without an interface.
    fn plan(&self, mics: &[Mic]) -> Option<LinkPlan> {
        Some(LinkPlan {
            device: self.device.clone(),
            interface: self.interface.clone()?,
            network_rate: self.network_rate,
            state_file: self.state_file.clone(),
            channels: mics.iter().map(|mic| mic.channel.clone()).collect(),
        })
    }

    fn status(&self, state: DanteState, error: Option<String>) -> DanteStatus {
        DanteStatus {
            state,
            device: Some(self.device.clone()),
            interface: self.interface.clone(),
            error,
        }
    }
}

/// The Dante task: see the module.
pub(crate) async fn supervise(
    service: ListenService,
    backend: Arc<dyn DanteBackend>,
    env: DanteEnv,
) {
    let show = |state, error| {
        service.with_health(|health| health.dante = env.status(state, error));
    };
    let Some(plan) = env.plan(service.mics()) else {
        show(DanteState::NoInterface, Some(NO_INTERFACE.to_string()));
        return;
    };
    let mut inputs = DanteInputs::new(service.mics());
    let mut failures: u32 = 0;
    loop {
        let error = match start(&backend, &plan).await {
            Ok((link, outputs)) => {
                show(DanteState::Running, None);
                let started = Instant::now();
                inputs.attach(outputs);
                let why = run(&service, &mut inputs, link.as_ref()).await;
                if started.elapsed() >= HEALTHY_AFTER {
                    failures = 0;
                }
                // from a blocking thread: dlink sends its goodbyes
                let _stopped = tokio::task::spawn_blocking(move || link.stop()).await;
                format!("zariadenie Dante skončilo: {why}")
            }
            Err(why) => format!("zariadenie Dante sa nedá spustiť: {why}"),
        };
        failures = failures.saturating_add(1);
        let delay = retry_delay(failures);
        if worth_a_line(failures) {
            warn!(
                target: MIC_TARGET,
                device = plan.device.as_str(),
                interface = plan.interface.as_str(),
                error = error.as_str(),
                attempt = failures,
                retry_in_s = delay.as_secs(),
                "the Dante device is not running — retrying"
            );
        }
        show(DanteState::Retrying, Some(error));
        sleep(delay).await;
    }
}

/// Start the device of `plan` with a fresh tap, from a blocking thread.
async fn start(
    backend: &Arc<dyn DanteBackend>,
    plan: &LinkPlan,
) -> Result<(Box<dyn RunningLink>, TapOutputs), String> {
    let (tap, outputs) = tap(plan.channels.len());
    let backend = Arc::clone(backend);
    let starting = plan.clone();
    let link = tokio::task::spawn_blocking(move || backend.start(&starting, tap))
        .await
        .map_err(|err| err.to_string())??;
    info!(
        target: MIC_TARGET,
        device = plan.device.as_str(),
        interface = plan.interface.as_str(),
        network_rate = plan.network_rate,
        channels = plan.channels.len(),
        "Dante device started"
    );
    Ok((link, outputs))
}

/// Drain the live channels every [`DRAIN`] and count once a second, until the
/// device ends by itself; why it did.
async fn run(service: &ListenService, inputs: &mut DanteInputs, link: &dyn RunningLink) -> String {
    let mut drain = ticker(DRAIN);
    let mut second = ticker(Duration::from_secs(1));
    loop {
        tokio::select! {
            _ = drain.tick() => inputs.drain(service, &link.flows(), Instant::now()),
            _ = second.tick() => {
                let now = Instant::now();
                service.with_health(|health| health.on_tick(now));
                inputs.on_tick(now);
                if let Some(why) = link.ended() {
                    return why;
                }
            }
        }
    }
}
