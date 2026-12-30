//! What a page knows from asking the same thing again and again: how the AI,
//! AbleSet, the cameras and the microphones are. Whoever asks, every answer
//! goes through here: an older one never replaces a newer one (#819), and
//! nothing is shown for longer than it is known (#546).

use gloo_timers::callback::Interval;
use leptos::prelude::*;
use presenter_api::Endpoint;

use super::newest::Newest;
use crate::api::call::call_within;
use crate::api::ApiError;

/// So many questions in a row without an answer, and the page says that it does
/// not know. One is a blip: a page that goes away stops its request, a server that
/// gets a new version is back in a few seconds.
const LOST_AFTER: u32 = 2;
/// A question nobody answers would hold the next ones back.
const ANSWER_WITHIN_MS: u32 = 10_000;

/// What an answer, or its failure, says.
#[derive(Debug, PartialEq, Eq)]
enum Heard {
    /// A newer one was here first.
    TooLate,
    Known,
    Blip,
    /// `now`: with this very question.
    Lost {
        now: bool,
    },
}

#[derive(Debug, Clone, Copy, Default)]
struct Turns {
    answers: Newest,
    /// Asked and not answered yet.
    open: u32,
    failures: u32,
}

impl Turns {
    fn ask(&mut self) -> u64 {
        self.open += 1;
        self.answers.ask()
    }

    /// After a change: what was asked before it is no news.
    fn ask_anew(&mut self) -> u64 {
        self.answers.outdate();
        self.ask()
    }

    fn heard(&mut self, number: u64, answered: bool) -> Heard {
        self.open = self.open.saturating_sub(1);
        if !self.answers.is_newest(number) {
            return Heard::TooLate;
        }
        if answered {
            self.failures = 0;
            return Heard::Known;
        }
        self.failures = self.failures.saturating_add(1);
        if self.failures < LOST_AFTER {
            return Heard::Blip;
        }
        let now = self.failures == LOST_AFTER;
        Heard::Lost { now }
    }

    fn forget(&mut self) {
        self.answers.outdate();
        self.failures = 0;
    }
}

/// A request that asks for nothing special: how something is now.
pub trait StateOf: Endpoint<At = (), Ask = (), Answer: Sync> {}

impl<E: Endpoint<At = (), Ask = (), Answer: Sync>> StateOf for E {}

pub struct Poll<S: StateOf> {
    question: S,
    /// What is known now: nothing before the first answer, and nothing when it is
    /// lost.
    pub known: RwSignal<Option<S::Answer>>,
    turns: StoredValue<Turns>,
}

impl<S: StateOf> Clone for Poll<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S: StateOf> Copy for Poll<S> {}

impl<S: StateOf> Poll<S> {
    pub fn of(question: S) -> Self {
        Self {
            question,
            known: RwSignal::new(None),
            turns: StoredValue::new(Turns::default()),
        }
    }

    /// Asks now and every `ms`, until the part of the page that asks is gone.
    pub fn every(self, ms: u32) {
        self.every_while(ms, || true);
    }

    /// [`Self::every`], but only while it is `looked_at`. What was known is
    /// forgotten then: nobody who comes back finds an old state.
    pub fn every_while(self, ms: u32, looked_at: impl Fn() -> bool + 'static) {
        self.ask();
        let tick = move || {
            if !looked_at() {
                self.forget();
            } else if self.turns.try_with_value(|turns| turns.open) == Some(0) {
                self.ask();
            }
        };
        StoredValue::new_local(Interval::new(ms, tick));
    }

    /// Asks at once, as after a change.
    pub fn ask(self) {
        leptos::task::spawn_local(async move {
            let _ = self.read().await;
        });
    }

    /// [`Self::ask`], and says how it went.
    pub async fn read(self) -> Result<(), ApiError> {
        let Some(number) = self.turns.try_update_value(Turns::ask_anew) else {
            return Ok(());
        };
        let answer = call_within(self.question, (), (), ANSWER_WITHIN_MS).await;
        let answered = answer.is_ok();
        // The part of the page may be gone by now.
        let heard = self
            .turns
            .try_update_value(|turns| turns.heard(number, answered));
        let (known, told) = match answer {
            Ok(answer) => (Some(answer), Ok(())),
            Err(err) => (None, Err(err)),
        };
        match heard {
            Some(Heard::Known) => {
                self.known.try_set(known);
            }
            Some(Heard::Lost { now }) => {
                if now {
                    leptos::logging::log!("{}: no answer, shown as unknown: {told:?}", S::PATH);
                }
                self.known.try_set(None);
            }
            Some(Heard::Blip | Heard::TooLate) | None => {}
        }
        told
    }

    /// Another request brought how it is now.
    pub fn told(self, answer: S::Answer) {
        self.turns.try_update_value(Turns::forget);
        self.known.try_set(Some(answer));
    }

    fn forget(self) {
        self.turns.try_update_value(Turns::forget);
        if self.known.try_with_untracked(Option::is_some) == Some(true) {
            self.known.set(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The state after questions that were answered (`true`) or not, one after
    /// another.
    fn after(answers: &[bool]) -> (Turns, Heard) {
        let mut turns = Turns::default();
        let mut last = Heard::Known;
        for answered in answers {
            let number = turns.ask();
            last = turns.heard(number, *answered);
        }
        (turns, last)
    }

    #[test]
    fn one_question_without_an_answer_is_a_blip_two_in_a_row_are_not() {
        assert_eq!(after(&[true]).1, Heard::Known);
        assert_eq!(after(&[true, false]).1, Heard::Blip);
        assert_eq!(after(&[false]).1, Heard::Blip);
        assert_eq!(after(&[true, false, false]).1, Heard::Lost { now: true });
        assert_eq!(after(&[false; 5]).1, Heard::Lost { now: false });
        assert_eq!(after(&[false, false, true]).1, Heard::Known);
        assert_eq!(after(&[false, true, false]).1, Heard::Blip);
    }

    #[test]
    fn an_answer_a_newer_one_overtook_says_nothing() {
        for answered in [true, false] {
            let mut turns = Turns::default();
            let (before_the_change, after_it) = (turns.ask(), turns.ask());
            assert_eq!(turns.heard(after_it, true), Heard::Known);
            assert_eq!(turns.heard(before_the_change, answered), Heard::TooLate);
            assert_eq!(turns.failures, 0);
        }
    }

    #[test]
    fn what_was_asked_before_a_change_is_no_news() {
        for answered in [true, false] {
            let mut turns = Turns::default();
            let before = turns.ask();
            let after = turns.ask_anew();
            assert_eq!(turns.heard(before, answered), Heard::TooLate);
            assert_eq!(turns.heard(after, true), Heard::Known);
        }
    }

    #[test]
    fn what_is_forgotten_does_not_come_back_with_a_late_answer() {
        let (mut turns, _) = after(&[true, false]);
        let on_its_way = turns.ask();
        turns.forget();
        assert_eq!(turns.heard(on_its_way, true), Heard::TooLate);
        let number = turns.ask();
        assert_eq!(turns.heard(number, false), Heard::Blip, "counted anew");
    }

    #[test]
    fn a_question_is_open_until_it_is_answered_or_not() {
        let mut turns = Turns::default();
        let (first, second) = (turns.ask(), turns.ask());
        assert_eq!(turns.open, 2);
        turns.heard(second, false);
        turns.heard(first, true);
        assert_eq!(turns.open, 0);
    }
}
