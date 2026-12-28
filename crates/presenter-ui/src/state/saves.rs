//! Texts on their way to the server: one controller for every kind of them (a
//! song's slide, a nameplate, a saved place, a sermon). It is pure and tested
//! on the host; [`run`] carries out what it asks for, [`page`] tells it when
//! the page is hidden, closed or back.
//!
//! Per thing it holds the newest text somebody wrote, the saves on their way
//! (each has its own token), the text the server is known to have, and how many
//! saves failed in a row. A thing with nothing of that has no entry.
//!
//! - **One save of a thing on its way.** What is written meanwhile only
//!   replaces the newest text, which goes once the answer is here. So the
//!   server never takes an older text after a newer one, and an answer belongs
//!   to its save by the token, never by the text.
//! - **A text being typed** waits for a pause in the typing.
//! - **A page being hidden or closed** may never run again: the newest text
//!   goes at once, beside the save on its way when that one carries another.
//!   The server may take those two in the wrong order; when the older answer
//!   comes last, the newest text goes once more.
//! - **A failed save** keeps the text. It goes again after 2, 5 and 15 s, and
//!   when the network, the page or the server is back, or somebody writes. A
//!   timer belongs to one wait and does nothing once something else happened.
//!   A page with no line to the server hears nothing of its return, so there
//!   the tries go on ([`Saves::trying_every`]). When no field holds the text
//!   any more, the save gives up.
//! - **A failed save may have been taken all the same** (a lost answer), so what
//!   the server has is not known after it, and the newest text goes again even
//!   when it was typed back to what the server had before.
//! - **A text that goes again by itself** may be minutes old, and somebody else
//!   may have written the thing meanwhile. So the page looks at it first
//!   ([`Step::look`]) and sends only over a text of its own. A thing somebody
//!   else wrote stays as it is, until the one who writes here types on. A field
//!   left as it was asks for nothing: a window that comes back to the front gives
//!   the field its focus again, and the next click takes it. What a person asks
//!   for, and what goes as the page is closed, goes with no look.

pub mod page;
pub mod run;

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use crate::api::ApiError;

/// How a save ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    /// The server has the text.
    Saved,
    /// The server will never take this text.
    Refused,
    /// The thing does not exist any more: deleted elsewhere.
    Gone,
    /// Not saved this time: the network, a fault of the server, a login that
    /// ran out. The text is kept and goes again.
    Failed,
}

impl SaveOutcome {
    pub fn of_error(error: &ApiError) -> Self {
        match error {
            ApiError::Status(404, _) | ApiError::Refused(404, _) | ApiError::NotFound(_) => {
                Self::Gone
            }
            ApiError::Status(code, _) | ApiError::Refused(code, _) => {
                if *code >= 500 || matches!(*code, 401 | 403 | 408 | 429) {
                    Self::Failed
                } else {
                    Self::Refused
                }
            }
            // An unreadable success: the text may well be saved, and sending it
            // again is harmless. An aborted request is an error of the network.
            ApiError::Network(_) | ApiError::Deserialize(_) => Self::Failed,
            ApiError::Serialize(_) => Self::Refused,
        }
    }
}

/// The pause before the next try after so many failures in a row; after them
/// the text waits for a sign. A phone that unlocks is "shown" before its Wi-Fi is
/// back, so one try is not enough.
pub fn retry_delay_ms(failures: u32) -> Option<u32> {
    match failures {
        1 => Some(2_000),
        2 => Some(5_000),
        3 => Some(15_000),
        _ => None,
    }
}

/// A save to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sending<V> {
    pub token: u64,
    pub text: V,
}

/// What the page found when it looked at a thing on the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum There<V> {
    Has(V),
    /// The thing was deleted elsewhere.
    Gone,
    /// The server did not answer.
    Unknown,
}

impl<V> There<V> {
    pub fn of(answer: Result<Option<V>, &ApiError>) -> Self {
        match answer {
            Ok(Some(text)) => Self::Has(text),
            Ok(None) => Self::Gone,
            Err(error) if SaveOutcome::of_error(error) == SaveOutcome::Gone => Self::Gone,
            Err(_) => Self::Unknown,
        }
    }
}

/// What a commit did, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Commit {
    /// Its save starts now.
    Sent,
    /// Waits for the save on its way.
    Waits,
    /// A save on its way carries this text already.
    OnItsWay,
    /// The server has this text.
    Unchanged,
    /// It failed before and nobody typed since: [`Saves::left`].
    NothingNew,
}

/// How the last of a thing's saves ended: nothing of it is left here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End<V> {
    /// The server has the newest text, this one.
    Stored(V),
    /// The server will not take the newest text, this one.
    Refused(V),
    /// The thing was deleted elsewhere.
    Gone,
    /// The save failed and no field holds the text any more.
    Lost,
}

/// What is to be done after a call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step<V> {
    pub send: Option<Sending<V>>,
    /// Call [`Saves::woken`] with this number in so many milliseconds.
    pub wake_in: Option<(u64, u32)>,
    /// Look what the server has now, and call [`Saves::looked`] with this
    /// number.
    pub look: Option<u64>,
    /// A save failed, and the text waits for another try.
    pub waits_after_failure: bool,
    /// Somebody else wrote the thing meanwhile, so the text does not go by
    /// itself any more.
    pub is_overtaken: bool,
    pub end: Option<End<V>>,
    /// Set by an answer: a save of the thing is on its way after it. That one's
    /// answer decides, so a failure answered now is no news yet.
    pub on_its_way: bool,
}

// Not derived: a derive would ask for `V: Default`.
impl<V> Default for Step<V> {
    fn default() -> Self {
        Self {
            send: None,
            wake_in: None,
            look: None,
            waits_after_failure: false,
            is_overtaken: false,
            end: None,
            on_its_way: false,
        }
    }
}

impl<V> Step<V> {
    fn sending(send: Option<Sending<V>>) -> Self {
        Self {
            send,
            ..Self::default()
        }
    }

    fn ended(end: End<V>) -> Self {
        Self {
            end: Some(end),
            ..Self::default()
        }
    }
}

/// What a text waits for while no save of it is on its way. The number is that
/// of the timer or of the look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wait {
    /// A pause in the typing.
    Typing(u64),
    /// Another try: its timer, or a sign.
    Retry(u64),
    /// The page looks what the server has.
    Look(u64),
    /// Somebody else wrote the thing: for the one who writes here.
    Overtaken,
}

/// So many of a thing's own texts are remembered; the older ones are forgotten.
const MOST_OURS: usize = 20;

/// One thing with a text the server is not known to have.
struct Slot<V> {
    /// Slots are listed in the order in which they came to be.
    since: u64,
    newest: V,
    /// One, or more after a page was hidden.
    in_flight: Vec<Sending<V>>,
    /// `None` = not known, after a failure.
    on_server: Option<V>,
    /// What the server may have when nobody else wrote the thing: the text it
    /// was last known to have, and those sent since.
    ours: Vec<V>,
    failures: u32,
    wait: Option<Wait>,
}

/// The saves of one kind of things.
pub struct Saves<K, V> {
    slots: HashMap<K, Slot<V>>,
    /// Another write of these things is on its way; their texts wait for it.
    held: HashSet<K>,
    /// After the first tries the text is tried again every so many
    /// milliseconds. `None` = it waits for a sign.
    then_every_ms: Option<u32>,
    /// The last number given to a save, a wait or a slot.
    last: u64,
}

impl<K, V> Default for Saves<K, V> {
    fn default() -> Self {
        Self {
            slots: HashMap::new(),
            held: HashSet::new(),
            then_every_ms: None,
            last: 0,
        }
    }
}

impl<K: Copy + Eq + Hash, V: Clone + PartialEq> Saves<K, V> {
    /// Nothing will tell this page that the server is back.
    pub fn trying_every(pause_ms: u32) -> Self {
        Self {
            then_every_ms: Some(pause_ms),
            ..Self::default()
        }
    }

    fn next(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    /// Whether the server is not known to have the newest text of `key`.
    pub fn is_busy(&self, key: K) -> bool {
        self.slots.contains_key(&key)
    }

    /// Whether there is anything the server is not known to have.
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// The newest text written for a busy thing.
    pub fn newest(&self, key: K) -> Option<&V> {
        self.slots.get(&key).map(|slot| &slot.newest)
    }

    /// The text the server is known to have of a busy thing.
    pub fn on_server(&self, key: K) -> Option<&V> {
        self.slots.get(&key)?.on_server.as_ref()
    }

    /// The texts of a busy thing's saves that have no answer yet.
    pub fn in_flight(&self, key: K) -> impl Iterator<Item = &V> {
        let sent = self.slots.get(&key).map(|slot| slot.in_flight.as_slice());
        sent.unwrap_or_default().iter().map(|sent| &sent.text)
    }

    /// How many saves of `key` failed in a row; its newest text is not saved.
    pub fn failures(&self, key: K) -> u32 {
        self.slots.get(&key).map_or(0, |slot| slot.failures)
    }

    /// Whether any save has no answer yet.
    pub fn is_any_in_flight(&self) -> bool {
        self.slots.values().any(|slot| !slot.in_flight.is_empty())
    }

    /// The things whose text would go by itself: no save of it is on its way
    /// and nobody else wrote it. The longest waiting first.
    pub fn waiting(&self) -> Vec<K> {
        self.listed(Slot::may_go)
    }

    fn listed(&self, which: impl Fn(&Slot<V>) -> bool) -> Vec<K> {
        let which = |(_, slot): &(&K, &Slot<V>)| which(slot);
        let mut found: Vec<(u64, K)> = self
            .slots
            .iter()
            .filter(which)
            .map(|(key, slot)| (slot.since, *key))
            .collect();
        found.sort_unstable_by_key(|(since, _)| *since);
        found.into_iter().map(|(_, key)| key).collect()
    }

    /// Somebody is typing: `text` goes out once nothing was typed for
    /// `pause_ms`. `saved` is what the server is known to have.
    pub fn typed(&mut self, key: K, text: V, saved: Option<V>, pause_ms: u32) -> Step<V> {
        let pause = self.next();
        self.write(key, text, saved).wait = Some(Wait::Typing(pause));
        Step {
            wake_in: Some((pause, pause_ms)),
            ..Step::default()
        }
    }

    /// Somebody finished `text`. `saved` is what the server is known to have.
    /// The text that failed already, not a new one, only had its field left.
    pub fn commit(&mut self, key: K, text: V, saved: Option<V>) -> (Commit, Step<V>) {
        if self.failures(key) > 0 && self.newest(key) == Some(&text) {
            return (Commit::NothingNew, self.left(key));
        }
        self.write(key, text, saved).wait = None;
        self.send_newest(key)
    }

    /// The field of `key` goes away and the page stays; `text` is what somebody
    /// typed in it. Nobody would see what a look finds, so the text goes as from
    /// a page being closed ([`Self::leave`]): now, and not over somebody else's.
    pub fn field_gone(&mut self, key: K, text: Option<V>, saved: Option<V>) -> (Commit, Step<V>) {
        if let Some(text) = text {
            self.hand_over(key, text, saved);
        }
        match self.slots.get_mut(&key) {
            None => return (Commit::Unchanged, Step::default()),
            Some(slot) if slot.wait == Some(Wait::Overtaken) => {
                return (Commit::NothingNew, Step::default());
            }
            Some(slot) => slot.wait = None,
        }
        self.send_newest(key)
    }

    fn send_newest(&mut self, key: K) -> (Commit, Step<V>) {
        let slot = self.slots.get(&key);
        if slot.is_some_and(Slot::is_newest_on_its_way) {
            return (Commit::OnItsWay, Step::default());
        }
        let step = self.advance(key);
        let commit = match (&step.send, &step.end) {
            (Some(_), _) => Commit::Sent,
            (None, Some(_)) => Commit::Unchanged,
            (None, None) => Commit::Waits,
        };
        (commit, step)
    }

    /// The field of `key` was left as it was: nobody asked for anything. A text
    /// that failed is tried again as it is by itself, with a look first, and one
    /// that somebody else wrote over still waits for [`Self::touched`].
    pub fn left(&mut self, key: K) -> Step<V> {
        match self.slots.get(&key).and_then(|slot| slot.wait) {
            Some(Wait::Retry(_)) => self.again(key),
            Some(Wait::Look(_) | Wait::Overtaken) => Step::default(),
            Some(Wait::Typing(_)) | None => self.go(key),
        }
    }

    /// Somebody types in the field of `key`: what he leaves there goes, also
    /// over the text somebody else wrote.
    pub fn touched(&mut self, key: K) {
        let overtaken = |slot: &&mut Slot<V>| slot.wait == Some(Wait::Overtaken);
        if let Some(slot) = self.slots.get_mut(&key).filter(overtaken) {
            slot.wait = None;
        }
    }

    /// `text` stands in a field nobody left, and the page is being hidden or
    /// closed: [`Self::leave`] sends it. A text that is here already waits for
    /// what it waited for.
    pub fn hand_over(&mut self, key: K, text: V, saved: Option<V>) {
        if self.newest(key) != Some(&text) {
            self.write(key, text, saved).wait = None;
        }
    }

    fn write(&mut self, key: K, text: V, saved: Option<V>) -> &mut Slot<V> {
        let since = self.next();
        let slot = self.slots.entry(key).or_insert_with(|| Slot {
            since,
            newest: text.clone(),
            in_flight: Vec::new(),
            ours: saved.iter().cloned().collect(),
            on_server: saved,
            failures: 0,
            wait: None,
        });
        slot.newest = text;
        slot
    }

    /// Somebody asks for it: the text of `key` goes now if it only waits.
    pub fn go(&mut self, key: K) -> Step<V> {
        if let Some(slot) = self.slots.get_mut(&key) {
            slot.wait = None;
        }
        self.advance(key)
    }

    /// The text of `key` goes by itself: its timer ran out, or the network, the
    /// page or the server is back. After a failure the page looks first
    /// whether somebody else wrote the thing.
    pub fn again(&mut self, key: K) -> Step<V> {
        let number = self.next();
        let is_held = self.held.contains(&key);
        let Some(slot) = self.slots.get_mut(&key).filter(|slot| slot.may_go()) else {
            return Step::default();
        };
        // Typed since the failure, or never failed: somebody writes it now.
        let is_fresh = slot.failures == 0 || matches!(slot.wait, Some(Wait::Typing(_)));
        if is_fresh || is_held {
            return self.go(key);
        }
        slot.wait = Some(Wait::Look(number));
        Step {
            look: Some(number),
            ..Step::default()
        }
    }

    /// The timer `number` ran out.
    pub fn woken(&mut self, key: K, number: u64) -> Step<V> {
        match self.slots.get(&key).and_then(|slot| slot.wait) {
            Some(Wait::Typing(pause)) if pause == number => self.go(key),
            Some(Wait::Retry(pause)) if pause == number => self.again(key),
            _ => Step::default(),
        }
    }

    /// The look `number` found `there`; `held` = a field still holds the text.
    pub fn looked(&mut self, key: K, number: u64, there: There<V>, held: bool) -> Step<V> {
        let slot = self.slots.get_mut(&key);
        let Some(slot) = slot.filter(|slot| slot.wait == Some(Wait::Look(number))) else {
            return Step::default();
        };
        let text = match there {
            There::Has(text) => text,
            There::Gone => return self.end(key, End::Gone),
            There::Unknown if !held => return self.end(key, End::Lost),
            There::Unknown => {
                slot.failures += 1;
                return self.wait_for_a_retry(key);
            }
        };
        slot.on_server = Some(text.clone());
        if text == slot.newest || slot.ours.contains(&text) {
            return self.go(key);
        }
        // Whoever writes here now writes over a text he may know of.
        slot.is_ours(text);
        slot.wait = Some(Wait::Overtaken);
        Step {
            is_overtaken: true,
            ..Step::default()
        }
    }

    /// The page is being hidden or closed and may never run again: every text
    /// goes at once, with no look, and where the server takes it
    /// (`may_go_beside`) also beside an older one on its way.
    pub fn leave(&mut self, may_go_beside: bool) -> Vec<(K, Step<V>)> {
        let is_behind = |slot: &Slot<V>| {
            may_go_beside && !slot.in_flight.is_empty() && !slot.is_newest_on_its_way()
        };
        let mut steps = Vec::new();
        for key in self.listed(|slot| slot.may_go() || is_behind(slot)) {
            let step = if self.slots.get(&key).is_some_and(is_behind) {
                Step::sending(self.send(key))
            } else {
                self.go(key)
            };
            steps.push((key, step));
        }
        steps
    }

    /// The save `token` of `key` ended with `outcome`; `held` = a field still
    /// holds the text. `None` = nothing is known of that save any more.
    pub fn finish(
        &mut self,
        key: K,
        token: u64,
        outcome: SaveOutcome,
        held: bool,
    ) -> Option<Step<V>> {
        let slot = self.slots.get_mut(&key)?;
        let sent = slot.answered(token)?;
        match outcome {
            SaveOutcome::Gone => return Some(self.end(key, End::Gone)),
            SaveOutcome::Failed if !held && slot.in_flight.is_empty() => {
                return Some(self.end(key, End::Lost));
            }
            SaveOutcome::Refused if sent.text == slot.newest => {
                return Some(self.end(key, End::Refused(sent.text)));
            }
            SaveOutcome::Refused => slot.failures = 0,
            SaveOutcome::Saved => {
                slot.failures = 0;
                slot.has(sent.text);
            }
            SaveOutcome::Failed => {
                slot.failures += 1;
                if slot.on_server.as_ref() != Some(&sent.text) {
                    slot.on_server = None;
                }
                // A reading may have said meanwhile that the server has it.
                let is_there = slot.on_server.as_ref() == Some(&slot.newest);
                let newest_failed = slot.newest == sent.text && !is_there;
                if newest_failed && slot.in_flight.is_empty() && slot.wait.is_none() {
                    return Some(self.wait_for_a_retry(key));
                }
            }
        }
        Some(self.after_an_answer(key))
    }

    /// The save `token` of `key` was answered with a text of the server's own:
    /// it has `on_server`, and `newest` is what somebody wants now (what two
    /// devices wrote, put together).
    pub fn merged(&mut self, key: K, token: u64, on_server: V, newest: V) -> Option<Step<V>> {
        let slot = self.slots.get_mut(&key)?;
        slot.answered(token)?;
        slot.failures = 0;
        slot.has(on_server);
        slot.newest = newest;
        Some(self.after_an_answer(key))
    }

    /// The page read what the server has of `key`: `on_server`, and `newest` is
    /// what somebody wants now. The server answers, so a text that waits for
    /// another try goes. A thing that is not busy stays so.
    pub fn read(&mut self, key: K, on_server: V, newest: V) -> Step<V> {
        let Some(slot) = self.slots.get_mut(&key) else {
            return Step::default();
        };
        let is_there = on_server == newest;
        slot.has(on_server);
        slot.newest = newest;
        if is_there || slot.failures > 0 {
            return self.go(key);
        }
        Step::default()
    }

    /// Another write of `key` starts: its texts wait until [`Self::free`].
    pub fn hold(&mut self, key: K) {
        self.held.insert(key);
    }

    pub fn is_held(&self, key: K) -> bool {
        self.held.contains(&key)
    }

    pub fn free(&mut self, key: K) -> Step<V> {
        self.held.remove(&key);
        let is_waiting = |slot: &Slot<V>| slot.wait.is_some();
        if self.slots.get(&key).is_some_and(is_waiting) {
            return Step::default();
        }
        self.advance(key)
    }

    /// Forget `key`; an answer still to come is nobody's.
    pub fn forget(&mut self, key: K) {
        self.slots.remove(&key);
    }

    fn after_an_answer(&mut self, key: K) -> Step<V> {
        let still = |slot: &Slot<V>| (slot.in_flight.is_empty(), slot.wait.is_some());
        match self.slots.get(&key).map(still) {
            Some((false, _)) => Step {
                on_its_way: true,
                ..Step::default()
            },
            // Typed on since: its own pause sends it.
            Some((true, true)) | None => Step::default(),
            Some((true, false)) => {
                let mut step = self.advance(key);
                step.on_its_way = step.send.is_some();
                step
            }
        }
    }

    /// The newest text of `key` goes, unless something of it is on its way; or
    /// the server has it and nothing is left to do.
    fn advance(&mut self, key: K) -> Step<V> {
        if self.held.contains(&key) {
            return Step::default();
        }
        match self.slots.get(&key) {
            None => Step::default(),
            Some(slot) if !slot.in_flight.is_empty() => Step::default(),
            Some(slot) if slot.on_server.as_ref() == Some(&slot.newest) => {
                let stored = End::Stored(slot.newest.clone());
                self.end(key, stored)
            }
            Some(_) => Step::sending(self.send(key)),
        }
    }

    fn send(&mut self, key: K) -> Option<Sending<V>> {
        let token = self.next();
        let slot = self.slots.get_mut(&key)?;
        slot.wait = None;
        slot.is_ours(slot.newest.clone());
        let sending = Sending {
            token,
            text: slot.newest.clone(),
        };
        slot.in_flight.push(sending.clone());
        Some(sending)
    }

    fn wait_for_a_retry(&mut self, key: K) -> Step<V> {
        let pause = self.next();
        let then_every_ms = self.then_every_ms;
        let delay = self.slots.get_mut(&key).and_then(|slot| {
            slot.wait = Some(Wait::Retry(pause));
            retry_delay_ms(slot.failures).or(then_every_ms)
        });
        Step {
            wake_in: delay.map(|delay| (pause, delay)),
            waits_after_failure: true,
            ..Step::default()
        }
    }

    fn end(&mut self, key: K, end: End<V>) -> Step<V> {
        self.slots.remove(&key);
        Step::ended(end)
    }
}

impl<V: Clone + PartialEq> Slot<V> {
    /// No save is on its way, and nobody else wrote the thing.
    fn may_go(&self) -> bool {
        self.in_flight.is_empty() && self.wait != Some(Wait::Overtaken)
    }

    /// The server has `text`, and after it whatever is on its way.
    fn has(&mut self, text: V) {
        self.ours = vec![text.clone()];
        self.on_server = Some(text);
        for sent in 0..self.in_flight.len() {
            self.is_ours(self.in_flight[sent].text.clone());
        }
    }

    fn is_ours(&mut self, text: V) {
        if self.ours.contains(&text) {
            return;
        }
        if self.ours.len() == MOST_OURS {
            self.ours.remove(0);
        }
        self.ours.push(text);
    }

    /// Take the save `token` off those with no answer.
    fn answered(&mut self, token: u64) -> Option<Sending<V>> {
        let at = self.in_flight.iter().position(|sent| sent.token == token)?;
        Some(self.in_flight.remove(at))
    }

    fn is_newest_on_its_way(&self) -> bool {
        self.in_flight.iter().any(|sent| sent.text == self.newest)
    }
}

#[cfg(test)]
mod tests;
