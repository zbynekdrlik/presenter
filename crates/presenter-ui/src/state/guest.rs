//! The guest translation page's pure half (#999 L3), host-tested: the speech
//! frames (s16le → f32, a linear rate change when the phone's audio runs at
//! another rate), the transcript's paragraphs, this device's cost of the day
//! (#999 C1) and the texts of every state and
//! refusal — English: the page is for foreigners (owner, 27.11). The page (`pages::guest`) only wires these to the DOM.

use presenter_core::listen::guest::{
    GuestRefusal, GuestSessionState, GuestStopReason, HOUR_USD_CENTS,
};

/// A new paragraph after this long without text (the preacher paused).
pub const PARAGRAPH_GAP_MS: f64 = 2_500.0;
/// A paragraph this long ends at its next sentence end.
pub const PARAGRAPH_SOFT_CHARS: usize = 160;
/// The newest paragraphs kept on screen.
pub const MAX_PARAGRAPHS: usize = 60;

/// s16le bytes → samples in −1…1 (an odd last byte is ignored).
pub fn pcm_to_f32(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(2)
        .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32_768.0)
        .collect()
}

/// Linear rate change for a phone whose audio context refused 24 kHz (speech,
/// so linear is enough). Same rate → the input unchanged.
pub fn resample(input: &[f32], from: f32, to: f32) -> Vec<f32> {
    if input.is_empty() || from <= 0.0 || to <= 0.0 || (from - to).abs() < f32::EPSILON {
        return input.to_vec();
    }
    let ratio = from / to;
    let out_len = ((input.len() as f32) / ratio).round().max(1.0) as usize;
    let last = input.len() - 1;
    (0..out_len)
        .map(|i| {
            let pos = i as f32 * ratio;
            let left = (pos.floor() as usize).min(last);
            let right = (left + 1).min(last);
            let frac = pos - left as f32;
            input[left] * (1.0 - frac) + input[right] * frac
        })
        .collect()
}

/// One paragraph: the translation and the Slovak original of the same stretch.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Paragraph {
    pub id: u64,
    pub text: String,
    pub original: String,
}

/// The transcript as fragments arrive.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Transcript {
    pub paragraphs: Vec<Paragraph>,
    next_id: u64,
    last_text_ms: Option<f64>,
}

fn ends_sentence(text: &str) -> bool {
    text.trim_end()
        .ends_with(|c: char| matches!(c, '.' | '?' | '!' | '…'))
}

impl Transcript {
    fn open_new(&mut self) {
        self.next_id += 1;
        self.paragraphs.push(Paragraph {
            id: self.next_id,
            ..Paragraph::default()
        });
        if self.paragraphs.len() > MAX_PARAGRAPHS {
            self.paragraphs.remove(0);
        }
    }

    /// Whether a fragment arriving at `now_ms` starts a new paragraph.
    fn breaks_before(&self, now_ms: f64) -> bool {
        let Some(current) = self.paragraphs.last() else {
            return true;
        };
        let paused = self
            .last_text_ms
            .is_some_and(|last| now_ms - last >= PARAGRAPH_GAP_MS);
        let long =
            current.text.chars().count() >= PARAGRAPH_SOFT_CHARS && ends_sentence(&current.text);
        (paused || long) && !current.text.trim().is_empty()
    }

    /// Append a translated fragment (Gemini sends them with their own spaces).
    pub fn push_text(&mut self, fragment: &str, now_ms: f64) {
        if fragment.is_empty() {
            return;
        }
        if self.paragraphs.is_empty() || self.breaks_before(now_ms) {
            self.open_new();
        }
        self.last_text_ms = Some(now_ms);
        if let Some(current) = self.paragraphs.last_mut() {
            let fragment = if current.text.is_empty() {
                fragment.trim_start()
            } else {
                fragment
            };
            current.text.push_str(fragment);
        }
    }

    /// Append a fragment of the Slovak original to the current paragraph.
    pub fn push_original(&mut self, fragment: &str) {
        if self.paragraphs.is_empty() {
            self.open_new();
        }
        if let Some(current) = self.paragraphs.last_mut() {
            let fragment = if current.original.is_empty() {
                fragment.trim_start()
            } else {
                fragment
            };
            current.original.push_str(fragment);
        }
    }

    /// The model ended a turn: the next fragment starts a paragraph.
    pub fn end_turn(&mut self) {
        if self
            .paragraphs
            .last()
            .is_some_and(|p| !p.text.trim().is_empty())
        {
            self.open_new();
        }
    }
}

/// `data-state` + the line shown for a session state.
pub fn state_text(state: &GuestSessionState) -> (&'static str, &'static str) {
    match state {
        GuestSessionState::Connecting => ("connecting", "Connecting…"),
        GuestSessionState::Waiting => ("waiting", "Waiting for the preacher to speak"),
        GuestSessionState::Live => ("live", "Live"),
        GuestSessionState::Reconnecting => ("reconnecting", "Reconnecting…"),
        GuestSessionState::Stopped { reason } => ("stopped", stop_text(*reason)),
    }
}

fn stop_text(reason: GuestStopReason) -> &'static str {
    match reason {
        GuestStopReason::Key | GuestStopReason::Model => "Translation is not available right now",
        GuestStopReason::DailyCap => "Today's translation time is used up",
    }
}

/// The line shown for a refusal.
pub fn refusal_text(reason: GuestRefusal) -> &'static str {
    match reason {
        GuestRefusal::UnknownLanguage => "This language is not offered",
        GuestRefusal::NoKey => "Translation is not set up here",
        GuestRefusal::NoSource => "The preacher's microphone is not connected",
        GuestRefusal::Full => {
            "At most 4 languages run at once — pick one that is already running (●)"
        }
        GuestRefusal::DailyCap => "Today's translation time is used up",
        GuestRefusal::Busy => "Too many listeners right now — please try again in a minute",
    }
}

/// What the translation cost this device on one local day (#999 C1): the
/// parts of all its connections added up, kept in `localStorage`. In
/// millionths of a dollar, `u32` (≤ US$4294) like the wire.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DayCost {
    /// The local date as a number (`20261130`).
    pub day: u32,
    pub micro_usd: u32,
}

impl DayCost {
    /// The stored form: `20261130 36750`.
    pub fn encode(self) -> String {
        format!("{} {}", self.day, self.micro_usd)
    }

    /// Anything else stored reads as nothing.
    pub fn decode(stored: &str) -> Option<Self> {
        let (day, micro_usd) = stored.split_once(' ')?;
        Some(Self {
            day: day.parse().ok()?,
            micro_usd: micro_usd.parse().ok()?,
        })
    }

    /// The amount of `day`: another day's amount is nothing.
    pub fn on(self, day: u32) -> u32 {
        if self.day == day {
            self.micro_usd
        } else {
            0
        }
    }

    /// `added` more on `day`, on top of the larger of this page's amount and
    /// the stored one: another tab of this device adds to the same stored
    /// amount, and without storage the page's own amount goes on.
    pub fn plus(self, stored: Option<Self>, day: u32, added: u32) -> Self {
        let so_far = self.on(day).max(stored.unwrap_or_default().on(day));
        Self {
            day,
            micro_usd: so_far.saturating_add(added),
        }
    }
}

const MICRO_USD_PER_CENT: u32 = 10_000;

fn usd(cents: u32) -> String {
    format!("US${}.{:02}", cents / 100, cents % 100)
}

/// The line that says the translation costs money, with the language's hour.
fn hour_cost_text() -> String {
    format!(
        "Live translation is not free: this language costs about {} an hour.",
        usd(HOUR_USD_CENTS)
    )
}

/// The line with this device's part of it today.
fn device_cost_text(micro_usd: u32) -> String {
    let amount = if micro_usd > 0 && micro_usd < MICRO_USD_PER_CENT {
        format!("under {} (approximate)", usd(1))
    } else {
        let cents = micro_usd.saturating_add(MICRO_USD_PER_CENT / 2) / MICRO_USD_PER_CENT;
        format!("about {}", usd(cents))
    };
    format!("This device's share today: {amount}")
}

/// Both lines once the server sent a cost (`charged`); before that only this
/// device's, when the day already has an amount (a reload).
pub fn cost_text(charged: bool, micro_usd: u32) -> String {
    if charged {
        hour_cost_text() + "\n" + &device_cost_text(micro_usd)
    } else if micro_usd > 0 {
        device_cost_text(micro_usd)
    } else {
        String::new()
    }
}

/// The reconnect pause after `failures` closed sockets: 1, 2, 4, 8, 10 s.
pub fn reconnect_delay_ms(failures: u32) -> u32 {
    let shift = failures.saturating_sub(1).min(4);
    (1_000_u32 << shift).min(10_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_becomes_float_and_the_rate_changes_linearly() {
        assert_eq!(
            pcm_to_f32(&[0, 0x80, 0xFF, 0x7F, 0x00, 0x40, 7]),
            vec![-1.0, 32_767.0 / 32_768.0, 0.5]
        );
        let same = resample(&[0.1, 0.2], 24_000.0, 24_000.0);
        assert_eq!(same, vec![0.1, 0.2]);
        let up = resample(&[0.0, 1.0, 0.0, -1.0], 24_000.0, 48_000.0);
        assert_eq!(up.len(), 8);
        assert!((up[1] - 0.5).abs() < 1e-6, "{up:?}");
        assert!((up[2] - 1.0).abs() < 1e-6, "{up:?}");
        let down = resample(&vec![0.25; 2_400], 24_000.0, 44_100.0);
        assert_eq!(down.len(), 4_410);
        assert!(down.iter().all(|s| (s - 0.25).abs() < 1e-6));
        assert!(resample(&[], 24_000.0, 48_000.0).is_empty());
    }

    #[test]
    fn fragments_join_and_a_pause_starts_a_paragraph() {
        let mut t = Transcript::default();
        t.push_text(" They had it promised,", 0.0);
        t.push_text(" they crossed the Red", 400.0);
        t.push_original("mali to zasľúbené,");
        t.push_text(" Sea.", 900.0);
        assert_eq!(t.paragraphs.len(), 1);
        assert_eq!(
            t.paragraphs[0].text,
            "They had it promised, they crossed the Red Sea."
        );
        assert_eq!(t.paragraphs[0].original, "mali to zasľúbené,");
        t.push_text(" And then", 900.0 + PARAGRAPH_GAP_MS);
        assert_eq!(t.paragraphs.len(), 2);
        assert_eq!(t.paragraphs[1].text, "And then");
        assert_ne!(t.paragraphs[0].id, t.paragraphs[1].id);
        t.end_turn();
        t.push_text(" next", 3_500.0);
        assert_eq!(t.paragraphs.len(), 3);
    }

    #[test]
    fn a_long_paragraph_ends_at_a_sentence_end_and_old_ones_go() {
        let mut t = Transcript::default();
        let mut now = 0.0;
        for _ in 0..40 {
            t.push_text(" word", now);
            now += 100.0;
        }
        assert_eq!(t.paragraphs.len(), 1, "no sentence end yet");
        t.push_text(" end.", now);
        t.push_text(" Next", now + 100.0);
        assert_eq!(t.paragraphs.len(), 2);
        for i in 0..(MAX_PARAGRAPHS * 2) {
            t.push_text(" x", 10_000.0 * (i as f64 + 1.0));
        }
        assert_eq!(t.paragraphs.len(), MAX_PARAGRAPHS);
    }

    #[test]
    fn the_days_cost_adds_up_and_a_new_day_starts_at_zero() {
        let (today, tomorrow) = (20_261_130, 20_261_201);
        let first = DayCost::default().plus(None, today, 0);
        assert_eq!(
            first,
            DayCost {
                day: today,
                micro_usd: 0
            }
        );
        let grown = first.plus(Some(first), today, 100);
        // a reload: the page starts from what is stored
        let stored = DayCost::decode(&grown.encode());
        assert_eq!(stored, Some(grown));
        let reloaded = stored.unwrap_or_default().plus(stored, today, 50);
        assert_eq!(reloaded.on(today), 150);
        // another tab stored more meanwhile: this tab adds on top of it
        let other_tab = Some(DayCost {
            day: today,
            micro_usd: 500,
        });
        assert_eq!(reloaded.plus(other_tab, today, 10).on(today), 510);
        // storage blocked, or a write that failed: the page goes on alone
        assert_eq!(reloaded.plus(None, today, 10).on(today), 160);
        assert_eq!(reloaded.plus(stored, today, 10).on(today), 160);
        // midnight
        assert_eq!(reloaded.on(tomorrow), 0);
        let next_day = reloaded.plus(stored, tomorrow, 7);
        assert_eq!((next_day.on(tomorrow), next_day.on(today)), (7, 0));
        assert_eq!(next_day.plus(None, tomorrow, u32::MAX).micro_usd, u32::MAX);
    }

    #[test]
    fn a_damaged_stored_cost_reads_as_nothing() {
        for stored in ["", "20261130", "20261130 x", "x 5", "20261130 -5", "1 2 3"] {
            assert_eq!(DayCost::decode(stored), None, "{stored:?}");
        }
    }

    #[test]
    fn the_cost_lines_are_marked_approximate_and_in_us_dollars() {
        assert_eq!(
            hour_cost_text(),
            "Live translation is not free: this language costs about US$2.20 an hour."
        );
        for (micro_usd, amount) in [
            (0, "about US$0.00"),
            (1, "under US$0.01 (approximate)"),
            (9_999, "under US$0.01 (approximate)"),
            (10_000, "about US$0.01"),
            (36_750, "about US$0.04"),
            (1_234_000, "about US$1.23"),
            (12_005_000, "about US$12.01"),
        ] {
            assert_eq!(
                device_cost_text(micro_usd),
                format!("This device's share today: {amount}")
            );
        }
        assert!(
            device_cost_text(u32::MAX).contains("US$"),
            "never overflows"
        );
        assert_eq!(cost_text(false, 0), "", "a server without costs");
        assert_eq!(cost_text(false, 36_750), device_cost_text(36_750));
        assert_eq!(
            cost_text(true, 0),
            format!("{}\n{}", hour_cost_text(), device_cost_text(0))
        );
    }

    #[test]
    fn every_state_and_refusal_has_its_text() {
        assert_eq!(state_text(&GuestSessionState::Live), ("live", "Live"));
        assert_eq!(state_text(&GuestSessionState::Waiting).0, "waiting");
        let stopped = GuestSessionState::Stopped {
            reason: GuestStopReason::DailyCap,
        };
        assert_eq!(
            state_text(&stopped),
            ("stopped", "Today's translation time is used up")
        );
        assert!(refusal_text(GuestRefusal::Full).contains("4 languages"));
        assert_eq!(
            refusal_text(GuestRefusal::NoSource),
            "The preacher's microphone is not connected"
        );
        let delays: Vec<u32> = (1..=6).map(reconnect_delay_ms).collect();
        assert_eq!(delays, vec![1_000, 2_000, 4_000, 8_000, 10_000, 10_000]);
    }
}
