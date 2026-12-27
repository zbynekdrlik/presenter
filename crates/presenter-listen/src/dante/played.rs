//! A Dante device for tests: it plays what a test hands it into its channels at
//! the speed of sound, through the real tap, cutter and health. Only a test
//! build has it, on a box whose interface is called [`INTERFACE`]; the browser
//! tests and a replayed recording reach it by `POST /test/listen/{mic}`.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use dlink::Process;

use super::link::{ChannelFlow, DanteBackend, LinkPlan, RunningLink};
use super::tap::Tap;
use super::APP_RATE_HZ;

/// The interface name that asks for this device.
pub(crate) const INTERFACE: &str = "test";
/// How often the device hands sound over.
const EVERY: Duration = Duration::from_millis(10);
const FULL_SCALE: f64 = 32_767.0;

/// What one channel plays: the sound, round and round, and where it is in it.
#[derive(Debug, Default)]
struct Playing {
    sound: Vec<i16>,
    at: usize,
    written: u64,
}

impl Playing {
    /// The next `frames` samples; a channel with nothing to play writes none.
    fn next(&mut self, frames: usize) -> Vec<f64> {
        if self.sound.is_empty() {
            return vec![0.0; frames];
        }
        let from = self.at;
        self.at = (from + frames) % self.sound.len();
        self.written += frames as u64;
        let round = self.sound.iter().cycle().skip(from).take(frames);
        round
            .map(|&sample| f64::from(sample) / FULL_SCALE)
            .collect()
    }
}

/// What the device plays, shared with whoever hands it sound.
#[derive(Clone, Default)]
pub(crate) struct Player {
    channels: Arc<Mutex<Vec<Playing>>>,
}

impl Player {
    fn channels(&self) -> std::sync::MutexGuard<'_, Vec<Playing>> {
        self.channels.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Play `sound` (16 kHz) into `channel` round and round, in place of what it
    /// played; an empty one stops it. `false` = the device has no such channel.
    pub(crate) fn play(&self, channel: usize, sound: Vec<i16>) -> bool {
        match self.channels().get_mut(channel) {
            Some(playing) => {
                playing.sound = sound;
                playing.at = 0;
                true
            }
            None => false,
        }
    }

    /// `frames` more samples on every channel, at media time `start`.
    fn hand_over(&self, tap: &mut Tap, start: u64, frames: usize) {
        let input: Vec<f64> = self
            .channels()
            .iter_mut()
            .flat_map(|playing| playing.next(frames))
            .collect();
        let mut no_output: Vec<f64> = Vec::new();
        tap.process(&mut dlink::Block::new(frames, &input, &mut no_output).at(start));
    }
}

impl DanteBackend for Player {
    fn start(&self, plan: &LinkPlan, mut tap: Tap) -> Result<Box<dyn RunningLink>, String> {
        self.channels()
            .resize_with(plan.channels.len(), Playing::default);
        let (stop, stopped) = mpsc::channel::<()>();
        let player = self.clone();
        std::thread::Builder::new()
            .name("dante-played".into())
            .spawn(move || {
                let began = Instant::now();
                let mut done = 0;
                while stopped.recv_timeout(EVERY) == Err(RecvTimeoutError::Timeout) {
                    let due = began.elapsed().as_millis() as u64 * u64::from(APP_RATE_HZ) / 1_000;
                    player.hand_over(&mut tap, done, (due - done) as usize);
                    done = due;
                }
            })
            .map_err(|err| err.to_string())?;
        Ok(Box::new(PlayedLink {
            player: self.clone(),
            _stop: stop,
        }))
    }
}

/// The running device; its thread ends when this is dropped.
struct PlayedLink {
    player: Player,
    _stop: mpsc::Sender<()>,
}

impl RunningLink for PlayedLink {
    fn flows(&self) -> Vec<ChannelFlow> {
        let channels = self.player.channels();
        (1..)
            .zip(channels.iter())
            .map(|(number, playing)| ChannelFlow {
                written: playing.written,
                source: (playing.written > 0).then(|| format!("{number}@test (prijíma)")),
            })
            .collect()
    }

    fn ended(&self) -> Option<String> {
        None
    }

    fn stop(self: Box<Self>) {}
}
