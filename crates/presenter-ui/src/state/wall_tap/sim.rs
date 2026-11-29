//! The REAL server ordering (`WallOrder`) against the REAL page logic
//! (`WallTaps`) in simulated time (#1009): one-way delays, lost messages, a
//! server restart, a sleeping tablet. `scenarios.rs` says what must happen;
//! this file only plays it and knows the true time of everything.

use super::{Attempt, Step, TapAction, WallTaps, ATTEMPT_TIMEOUT_MS};
use presenter_core::bible::wall_order::{applied, TapVerdict, WallOrder};
use presenter_core::bible::wall_tap::{TapAnswer, WallState, WallTap};

const PAGE: &str = "page-a1b2c3d4";
/// The server has been up for an hour when the simulation starts.
const UPTIME: f64 = 3_600_000.0;

/// How long one request takes each way; `None`: that way is lost.
#[derive(Debug, Clone, Copy)]
pub struct Link {
    pub up: Option<f64>,
    pub down: Option<f64>,
}

pub fn link(up: f64, down: f64) -> Link {
    Link {
        up: Some(up),
        down: Some(down),
    }
}

pub const LOST: Link = Link {
    up: None,
    down: None,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Waiting,
    Shown,
    NotShown,
    Replaced,
}

#[derive(Debug, Clone)]
pub struct Tap {
    pub name: String,
    pub at: f64,
    pub seq: u64,
    pub end: End,
    pub ended_at: f64,
}

/// A change of the wall at its true time; `tap`: the tap that made it.
#[derive(Debug, Clone)]
pub struct Change {
    pub at: f64,
    pub tap: Option<u64>,
}

#[derive(Debug, Clone)]
enum Event {
    Tap(TapAction),
    Send(u64),
    /// The request reaches the server.
    Arrive(u64, u32, TapAction, WallTap, Option<f64>),
    /// Its end reaches the page (the first one counts).
    Finish(u64, u32, Attempt),
    OtherChange(Option<f64>),
    News(WallState),
    Stop,
    Start,
}

impl Event {
    /// A sleeping tablet does these when it wakes up.
    fn is_on_the_page(&self) -> bool {
        matches!(
            self,
            Self::Tap(_) | Self::Send(_) | Self::Finish(..) | Self::News(_)
        )
    }
}

pub struct Sim {
    now: f64,
    queue: Vec<(f64, Event)>,
    order: Option<WallOrder>,
    starts: u64,
    page: WallTaps,
    link: Box<dyn FnMut(f64) -> Link>,
    sleep: Option<(f64, f64)>,
    attempts: u32,
    finished: Vec<(u64, u32)>,
    pub wall: Option<String>,
    pub taps: Vec<Tap>,
    pub changes: Vec<Change>,
}

impl Sim {
    /// The page has not heard from the server yet.
    pub fn new_page() -> Self {
        Self {
            now: 0.0,
            queue: Vec::new(),
            order: Some(WallOrder::starting_at(1_000)),
            starts: 1,
            page: WallTaps::new(PAGE.to_string()),
            link: Box::new(|_| link(10.0, 10.0)),
            sleep: None,
            attempts: 0,
            finished: Vec::new(),
            wall: None,
            taps: Vec::new(),
            changes: Vec::new(),
        }
    }

    /// The page read the wall at 0 (the answer took 10 ms).
    pub fn new() -> Self {
        let mut sim = Self::new_page();
        let wall = sim.wall_state(-10.0);
        sim.queue.push((0.0, Event::News(wall)));
        sim
    }

    pub fn link(&mut self, link: impl FnMut(f64) -> Link + 'static) {
        self.link = Box::new(link);
    }

    pub fn tap(&mut self, slide: &str, at: f64) {
        let action = TapAction::Show {
            presentation_id: "p".to_string(),
            slide_id: slide.to_string(),
        };
        self.queue.push((at, Event::Tap(action)));
    }

    pub fn tap_clear(&mut self, at: f64) {
        self.queue.push((at, Event::Tap(TapAction::Clear)));
    }

    /// Another device clears the wall; its live event takes `news` (or is lost).
    pub fn other_clear(&mut self, at: f64, news: Option<f64>) {
        self.queue.push((at, Event::OtherChange(news)));
    }

    pub fn restart(&mut self, stop: f64, start: f64) {
        self.queue.push((stop, Event::Stop));
        self.queue.push((start, Event::Start));
    }

    /// The tablet sleeps: its timers wait, its monotonic clock stands still.
    pub fn sleep(&mut self, from: f64, to: f64) {
        self.sleep = Some((from, to));
    }

    pub fn run(&mut self) {
        while let Some(next) = self.take_next() {
            let (at, event) = next;
            if let Some((from, to)) = self.sleep {
                if event.is_on_the_page() && at >= from && at < to {
                    self.queue.push((to, event));
                    continue;
                }
            }
            self.now = at;
            self.play(event);
        }
    }

    /// The first of the earliest events (equal times keep their order).
    fn take_next(&mut self) -> Option<(f64, Event)> {
        let mut next = 0;
        for n in 1..self.queue.len() {
            if self.queue[n].0 < self.queue[next].0 {
                next = n;
            }
        }
        (!self.queue.is_empty()).then(|| self.queue.remove(next))
    }

    fn after(&mut self, ms: f64, event: Event) {
        self.queue.push((self.now + ms, event));
    }

    /// The page's clock: it stands still while the tablet sleeps.
    fn page_time(&self) -> f64 {
        let slept = self
            .sleep
            .map_or(0.0, |(from, to)| (self.now.min(to) - from).max(0.0));
        UPTIME + self.now - slept
    }

    fn wall_state(&self, _at: f64) -> WallState {
        match &self.order {
            Some(order) => order.newest().clone(),
            None => unreachable!("the server is down"),
        }
    }

    fn play(&mut self, event: Event) {
        match event {
            Event::Tap(action) => {
                let name = action.slide_id().unwrap_or("clear").to_string();
                if let Some(last) = self.taps.last_mut().filter(|tap| tap.end == End::Waiting) {
                    last.end = End::Replaced;
                    last.ended_at = self.now;
                }
                let seq = self.page.begin(action, self.page_time());
                self.taps.push(Tap {
                    name,
                    at: self.now,
                    seq,
                    end: End::Waiting,
                    ended_at: f64::INFINITY,
                });
                self.after(0.0, Event::Send(seq));
            }
            Event::Send(seq) => self.send(seq),
            Event::Arrive(seq, number, action, tap, down) => {
                let attempt = self.serve(&action, &tap);
                if let Some(down) = down {
                    self.after(down, Event::Finish(seq, number, attempt));
                }
            }
            Event::Finish(seq, number, attempt) => {
                if self.finished.contains(&(seq, number)) {
                    return;
                }
                self.finished.push((seq, number));
                let step = self.page.finish(seq, attempt, self.page_time());
                self.follow(seq, step);
            }
            Event::OtherChange(news) => {
                let Some(order) = &mut self.order else {
                    return;
                };
                let wall = order.record(None);
                self.wall = None;
                self.changes.push(Change {
                    at: self.now,
                    tap: None,
                });
                if let Some(delay) = news {
                    self.after(delay, Event::News(wall));
                }
            }
            Event::News(wall) => {
                self.page.wall_news(&wall, self.page_time());
            }
            Event::Stop => {
                self.order = None;
                self.wall = None;
            }
            Event::Start => {
                self.starts += 1;
                self.order = Some(WallOrder::starting_at(self.starts * 1_000_000));
                let wall = self.wall_state(self.now);
                self.after(500.0, Event::News(wall));
            }
        }
    }

    fn send(&mut self, seq: u64) {
        let Some((action, tap, _)) = self.page.attempt(seq) else {
            return;
        };
        self.attempts += 1;
        let number = self.attempts;
        let Link { up, down } = (self.link)(self.now);
        if let Some(up) = up {
            self.after(up, Event::Arrive(seq, number, action, tap, down));
        }
        let limit = f64::from(ATTEMPT_TIMEOUT_MS);
        self.after(limit, Event::Finish(seq, number, Attempt::Lost));
    }

    fn serve(&mut self, action: &TapAction, tap: &WallTap) -> Attempt {
        let Some(order) = &mut self.order else {
            return Attempt::Lost;
        };
        let answer: TapAnswer = match order.judge(tap) {
            TapVerdict::Answer(answer) => answer,
            TapVerdict::Apply => {
                let wall = order.record(Some(tap.source()));
                self.wall = action.slide_id().map(str::to_string);
                self.changes.push(Change {
                    at: self.now,
                    tap: Some(tap.seq),
                });
                applied(wall.revision)
            }
        };
        Attempt::Answered(answer)
    }

    fn follow(&mut self, seq: u64, step: Step) {
        let end = match step {
            Step::Stale => return,
            Step::SendAfter(pause) => {
                self.after(f64::from(pause), Event::Send(seq));
                return;
            }
            Step::Confirmed { .. } => End::Shown,
            Step::Failed { .. } => End::NotShown,
        };
        if let Some(tap) = self.taps.iter_mut().find(|tap| tap.seq == seq) {
            tap.end = end;
            tap.ended_at = self.now;
        }
    }
}
