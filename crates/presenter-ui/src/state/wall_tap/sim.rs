//! The REAL server ordering (`WallOrder`) against the REAL page logic
//! (`WallTaps`) in simulated time (#1009): one-way delays, lost messages, a
//! server restart, a sleeping tablet. `scenarios.rs` says what must happen;
//! this file only plays it and knows the true time of everything.

use super::{
    AttemptEnd, Confirms, Step, TapAction, WallNews, WallTaps, ATTEMPT_PATIENCE_MS, TAP_LIFETIME,
};
use crate::state::server_clock::{Asked, PageTime, CLOCK_SLACK_MS};
use crate::state::test_ids::{self, slide_name};
use presenter_core::bible::wall_order::{TapVerdict, WallOrder};
use presenter_core::bible::wall_tap::{TapAnswer, WallState, WallTap};

const PAGE: &str = "page-a1b2c3d4";
/// The page gives up a read of the wall after this long (`READ_LIMIT_MS`).
const READ_LIMIT: f64 = 8_000.0;
/// The shortest and the longest pause between two reads the page makes
/// because it is in doubt (`wall_sender.rs`).
const READ_PAUSE: (f64, f64) = (1_000.0, 8_000.0);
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
    /// On which start of the server.
    pub server: u64,
}

#[derive(Debug, Clone)]
enum Event {
    Tap(TapAction),
    /// Send the attempt after this one.
    Send(u64, u32),
    Overdue(u64, u32),
    Deadline(u64),
    /// The request reaches the server.
    Arrive(u64, u32, TapAction, WallTap, Option<f64>),
    /// Its end reaches the page (the first one counts).
    Finish(u64, u32, AttemptEnd),
    OtherChange(Option<f64>),
    News(WallState),
    /// The page reads the wall: when it opens and after a reconnect.
    Read,
    ReadArrives(Asked, f64),
    ReadAnswer(Asked, WallState),
    /// The pause after a read made in doubt is over.
    ReadAgain(f64),
    Stop,
    Start,
}

impl Event {
    /// A sleeping tablet does these when it wakes up.
    fn is_on_the_page(&self) -> bool {
        matches!(
            self,
            Self::Tap(_)
                | Self::Send(..)
                | Self::Overdue(..)
                | Self::Deadline(_)
                | Self::Finish(..)
                | Self::News(_)
                | Self::Read
                | Self::ReadAnswer(..)
                | Self::ReadAgain(_)
        )
    }
}

pub struct Sim {
    now: f64,
    queue: Vec<(f64, Event)>,
    order: Option<WallOrder>,
    starts: u64,
    started_at: f64,
    page: WallTaps,
    link: Box<dyn FnMut(f64) -> Link>,
    read_link: Box<dyn FnMut(f64) -> Link>,
    /// A read made in doubt, or the pause after it, is still going on.
    reading: bool,
    /// The page cannot hear what was sent before it opened.
    opened: f64,
    sleep: Option<(f64, f64)>,
    /// The page's clocks run at this rate of true time (0.1 % either way at
    /// most), and the wall clock is set by these amounts at these times.
    rate: f64,
    wall_set: Vec<(f64, f64)>,
    finished: Vec<(u64, u32)>,
    pub wall: Option<String>,
    pub taps: Vec<Tap>,
    pub changes: Vec<Change>,
    /// How many wall states came from a server that had ended.
    pub late: u32,
    /// The attempts still listened to, and the most of one tap at once.
    open: Vec<(u64, u32)>,
    pub most_open: usize,
}

impl Sim {
    /// The page has not heard from the server yet.
    pub fn new_page() -> Self {
        Self {
            now: 0.0,
            queue: Vec::new(),
            order: Some(WallOrder::new("server-1".to_string())),
            starts: 1,
            started_at: -UPTIME,
            page: WallTaps::new(PAGE.to_string()),
            link: Box::new(|_| link(10.0, 10.0)),
            read_link: Box::new(|_| link(10.0, 10.0)),
            reading: false,
            opened: 0.0,
            sleep: None,
            rate: 1.0,
            wall_set: Vec::new(),
            finished: Vec::new(),
            wall: None,
            taps: Vec::new(),
            changes: Vec::new(),
            late: 0,
            open: Vec::new(),
            most_open: 0,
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

    /// The same for the reads of the wall.
    pub fn read_link(&mut self, link: impl FnMut(f64) -> Link + 'static) {
        self.read_link = Box::new(link);
    }

    /// The page opens at `at` and reads the wall.
    pub fn open(&mut self, at: f64) {
        self.opened = at;
        self.queue
            .retain(|(_, event)| !matches!(event, Event::News(_)));
        self.queue.push((at, Event::Read));
    }

    /// The page reads the wall at `at` (its socket has reconnected).
    pub fn read(&mut self, at: f64) {
        self.queue.push((at, Event::Read));
    }

    pub fn tap(&mut self, slide: &str, at: f64) {
        let action = TapAction::Show {
            presentation_id: test_ids::presentation("p"),
            slide_id: test_ids::slide(slide),
            is_empty: false,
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

    /// The page's clocks run `rate` times as fast as true time.
    pub fn drift(&mut self, rate: f64) {
        assert!((rate - 1.0).abs() <= 0.001 + 1e-12, "{rate}");
        self.rate = rate;
    }

    /// Someone sets the tablet's clock (`Date.now()`) by `by` at `at`.
    pub fn set_wall_clock(&mut self, at: f64, by: f64) {
        self.wall_set.push((at, by));
    }

    /// The wall clock was set back: from then on the page has no measure
    /// of how much time passed until it hears the server again.
    pub fn wall_clock_set_back(&self) -> bool {
        self.wall_set.iter().any(|(_, by)| *by < 0.0)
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
            self.ask_in_doubt();
            self.check_the_proof();
        }
    }

    /// The page knows the running server and waits for nothing more.
    pub fn knows_the_server(&self) -> bool {
        self.page.clock.server_id() == self.server_id() && !self.page.in_doubt()
    }

    /// The simulation knows when the tap was really made. Whatever the
    /// network and the clocks did, that is between the page's two bounds
    /// (a few changes in one millisecond move the server's time ahead).
    fn check_the_proof(&self) {
        let Some((seq, server_id, after, before)) = self.page.proven() else {
            return;
        };
        let tap = self.taps.iter().find(|tap| tap.seq == seq);
        let (Some(tap), true) = (tap, server_id == self.server_id()) else {
            return;
        };
        let truth = tap.at - self.started_at;
        assert!(
            after as f64 <= truth + CLOCK_SLACK_MS && truth <= before,
            "at {}: tap {seq} was made at {truth}, not in {after}..={before}",
            self.now
        );
    }

    fn server_id(&self) -> String {
        format!("server-{}", self.starts)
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

    /// The page's clocks: the monotonic one stands still while the tablet
    /// sleeps, the wall clock may be set; both may drift.
    fn page_time(&self) -> PageTime {
        let slept = self
            .sleep
            .map_or(0.0, |(from, to)| (self.now.min(to) - from).max(0.0));
        let set: f64 = self
            .wall_set
            .iter()
            .filter(|(at, _)| *at <= self.now)
            .map(|(_, by)| by)
            .sum();
        PageTime {
            monotonic: 5_000.0 + (self.now - slept) * self.rate,
            wall: 1.8e12 + self.now * self.rate + set,
        }
    }

    /// The server's own clock, in whole milliseconds.
    fn uptime(&self, at: f64) -> u64 {
        (at - self.started_at) as u64
    }

    fn wall_state(&self, at: f64) -> WallState {
        match &self.order {
            Some(order) => order.state(self.uptime(at)),
            None => unreachable!("the server is down"),
        }
    }

    fn play(&mut self, event: Event) {
        match event {
            Event::Tap(action) => {
                let name = action.slide_id().map_or("clear".to_string(), slide_name);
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
                self.after(0.0, Event::Send(seq, 0));
                self.after(TAP_LIFETIME, Event::Deadline(seq));
            }
            Event::Send(seq, after) => self.send(seq, after),
            Event::Overdue(seq, number) => {
                let step = self.page.overdue(seq, number, self.page_time());
                self.follow(seq, step);
            }
            Event::Deadline(seq) => {
                if self.page.time_left(seq, self.page_time()).is_some() {
                    let step = self.page.check(self.page_time());
                    self.follow(seq, step);
                }
            }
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
                self.open.retain(|open| *open != (seq, number));
                let step = self.page.finish(seq, number, attempt, self.page_time());
                self.follow(seq, step);
            }
            Event::OtherChange(news) => {
                let uptime = self.uptime(self.now);
                let Some(order) = &mut self.order else {
                    return;
                };
                let wall = order.record(None, uptime);
                self.wall = None;
                self.changes.push(Change {
                    at: self.now,
                    tap: None,
                    server: self.starts,
                });
                if let Some(delay) = news.filter(|_| self.now >= self.opened) {
                    self.after(delay, Event::News(wall));
                }
            }
            Event::News(wall) => {
                let news = self.page.wall_news(&wall, self.page_time());
                self.hear(&wall, &news);
            }
            Event::ReadAnswer(asked, wall) => {
                let news = self.page.wall_read(&wall, &asked, self.page_time());
                self.hear(&wall, &news);
            }
            Event::Read if self.now < self.opened => {}
            Event::Read => self.read_wall(None),
            Event::ReadArrives(asked, down) => {
                if self.order.is_some() {
                    let wall = self.wall_state(self.now);
                    self.after(down, Event::ReadAnswer(asked, wall));
                }
            }
            Event::ReadAgain(pause) => {
                self.reading = self.page.in_doubt();
                if self.reading {
                    self.read_wall(Some(pause));
                }
            }
            Event::Stop => {
                self.order = None;
                self.wall = None;
            }
            Event::Start => {
                self.starts += 1;
                self.started_at = self.now;
                self.order = Some(WallOrder::new(self.server_id()));
                // The page's socket reconnects.
                self.after(480.0, Event::Read);
            }
        }
    }

    /// Like `WallSender::settle`: one read at a time, with growing pauses.
    fn ask_in_doubt(&mut self) {
        if self.page.in_doubt() && !self.reading {
            self.reading = true;
            self.read_wall(Some(READ_PAUSE.0));
        }
    }

    /// `pause`: the read was made in doubt, so this pause follows its end.
    fn read_wall(&mut self, pause: Option<f64>) {
        let asked = self.page.asking();
        let Link { up, down } = (self.read_link)(self.now);
        let mut end = READ_LIMIT;
        if let (Some(up), Some(down)) = (up, down) {
            if up + down <= READ_LIMIT {
                self.after(up, Event::ReadArrives(asked, down));
                end = up + down;
            }
        }
        if let Some(pause) = pause {
            let next = (pause * 2.0).min(READ_PAUSE.1);
            self.after(end + pause, Event::ReadAgain(next));
        }
    }

    /// The live event of the page's own tap confirms it like an answer.
    fn hear(&mut self, wall: &WallState, news: &WallNews) {
        self.late += u32::from(wall.server_id != self.server_id());
        self.show(wall, news);
        let last = self.taps.last().map_or(0, |tap| tap.seq);
        let step = self.page.check(self.page_time());
        self.follow(last, step);
    }

    fn show(&mut self, wall: &WallState, news: &WallNews) {
        let WallNews::Own { confirms, .. } = news else {
            return;
        };
        if *confirms == Confirms::Nothing {
            return;
        }
        let seq = wall.source.as_ref().map(|source| source.seq);
        if let Some(tap) = self.taps.iter_mut().find(|tap| Some(tap.seq) == seq) {
            tap.end = End::Shown;
            tap.ended_at = self.now;
        }
    }

    fn send(&mut self, seq: u64, after: u32) {
        let Some(attempt) = self.page.attempt(seq, after, self.page_time()) else {
            return;
        };
        let number = attempt.number;
        self.open.push((seq, number));
        let open = self.open.iter().filter(|(open, _)| *open == seq).count();
        self.most_open = self.most_open.max(open);
        let Link { up, down } = (self.link)(self.now);
        if let Some(up) = up {
            let (action, tap) = (attempt.action, attempt.tap);
            self.after(up, Event::Arrive(seq, number, action, tap, down));
        }
        let limit = f64::from(attempt.limit_ms);
        self.after(limit, Event::Finish(seq, number, AttemptEnd::Lost));
        let patience = f64::from(ATTEMPT_PATIENCE_MS);
        self.after(patience, Event::Overdue(seq, number));
    }

    fn serve(&mut self, action: &TapAction, tap: &WallTap) -> AttemptEnd {
        let uptime = self.uptime(self.now);
        let Some(order) = &mut self.order else {
            return AttemptEnd::Lost;
        };
        let answer: TapAnswer = match order.judge(tap, uptime) {
            TapVerdict::Answer(answer) => answer,
            TapVerdict::Apply => {
                order.record(Some(tap.source()), uptime);
                self.wall = action.slide_id().map(slide_name);
                self.changes.push(Change {
                    at: self.now,
                    tap: Some(tap.seq),
                    server: self.starts,
                });
                order.applied(tap, uptime)
            }
        };
        AttemptEnd::Answered(answer)
    }

    fn follow(&mut self, seq: u64, step: Step) {
        let end = match step {
            Step::Nothing => return,
            Step::Send { after, wait_ms } => {
                self.after(f64::from(wait_ms), Event::Send(seq, after));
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
