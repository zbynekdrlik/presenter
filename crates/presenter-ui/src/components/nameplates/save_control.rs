//! The plate saves of one list (#871), pure and host-tested: the general
//! controller of texts on their way to the server ([`Saves`], whose rules these
//! were first) and what only a nameplate has. `NameplateStore` (`mod.rs`) runs
//! what it asks for (a PATCH, a retry timer, a show, a list reload) and the rows
//! read what it settles.
//!
//! - **A plate has two fields and one save.** Each of them settles by itself:
//!   its text is final once the server has it and no save on its way carries
//!   another one.
//! - **Zobraziť on a busy plate** waits for a ticket: it goes on air once the
//!   plate is idle with its newest texts saved, unless the page showed or hid a
//!   plate, or switched output, since. A failed or deleted end drops it.

use std::collections::HashMap;

use crate::api::ApiError;
use crate::state::saves::{self, End, Saves};
pub use crate::state::saves::{Commit, SaveOutcome};

/// The texts of a plate save: (name, role), trimmed.
pub type Texts = (String, String);

/// The toast for typed text whose plate was deleted elsewhere: from the row
/// that leaves the list, and from a save the server answers with 404.
pub const DELETED_UNSAVED: &str = "Menovka bola medzičasom zmazaná — zmena sa neuložila.";

/// The toast for a failed save whose text no field holds any more: its row
/// left the list (an editor output switch).
pub const LOST_UNSAVED: &str = "Zmena menovky sa neuložila — skúste ju zadať znova.";

/// The prefix of a failure toast when a waiting Zobraziť was dropped.
const NOT_SHOWN: &str = "Menovka sa nezobrazila. ";

/// Where the typed text of a failed save is now, for its toast.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextLeft {
    /// Still in its field, marked „neuložené", sent again later.
    InField,
    /// Still in its field, and the Zobraziť that waited for the save did not
    /// put the plate on air.
    InFieldNotShown,
    /// In no field: its row left the list.
    Nowhere,
}

impl TextLeft {
    /// From whether a row still holds the text and whether a waiting
    /// Zobraziť was dropped.
    pub fn of(held: bool, not_shown: bool) -> Self {
        match (held, not_shown) {
            (false, _) => Self::Nowhere,
            (true, true) => Self::InFieldNotShown,
            (true, false) => Self::InField,
        }
    }
}

/// What a toast says of an answer.
impl SaveOutcome {
    /// Whether an answer with this outcome is toasted. `on_its_way` = a
    /// PATCH of the plate is on its way after the answer
    /// ([`Step::on_its_way`]). A failure answered while one is has nothing
    /// to report yet, whether or not a row still holds the text: that
    /// PATCH's answer decides (a save sent beside it as the page hid, or the
    /// desired texts sent again), and reports a failure of its own.
    pub fn is_reported(self, on_its_way: bool) -> bool {
        !(self == Self::Failed && on_its_way)
    }

    /// The toast for a save that came back with `error` (`self` is
    /// [`Self::of_error`] of it); `left` = where its typed text is now,
    /// `timer` = a retry timer is armed (from the 4th failure in a row none
    /// is, so the toast does not promise one).
    pub fn message(self, error: &ApiError, left: TextLeft, timer: bool) -> String {
        match (self, left) {
            (Self::Gone, TextLeft::InFieldNotShown) => format!("{NOT_SHOWN}{DELETED_UNSAVED}"),
            (Self::Gone, _) => DELETED_UNSAVED.to_string(),
            (Self::Failed, TextLeft::Nowhere) => format!("{LOST_UNSAVED} ({error})"),
            (Self::Failed, _) => {
                let not_shown = if left == TextLeft::InFieldNotShown {
                    NOT_SHOWN
                } else {
                    ""
                };
                let login = if is_login_error(error) {
                    " Prihlásenie mohlo vypršať — prihláste sa znova v novej karte."
                } else {
                    ""
                };
                let soon = if timer { "sám o chvíľu, " } else { "" };
                format!(
                    "{not_shown}Uloženie zlyhalo: {error}.{login} Text ostal v poli ako \
                     neuložený — uloží sa znova {soon}po obnovení siete alebo návrate na \
                     stránku, po stlačení Zobraziť alebo keď pole opustíte."
                )
            }
            (Self::Saved | Self::Refused, _) => format!("Uloženie zlyhalo: {error}"),
        }
    }
}

/// An expired login (Cloudflare Access answers 401 / 403).
fn is_login_error(error: &ApiError) -> bool {
    matches!(
        error,
        ApiError::Status(401 | 403, _) | ApiError::Refused(401 | 403, _)
    )
}

/// A PATCH to start: its token and the texts it carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    pub token: u64,
    pub texts: Texts,
}

/// Texts the rows may stop holding as drafts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settle {
    /// Each field (`Some`) whose text is final: the server confirmed the
    /// desired text and no save on its way carries another. A field whose
    /// draft is this text drops the draft.
    Fields {
        name: Option<String>,
        role: Option<String>,
    },
    /// The plate is gone (deleted elsewhere): every draft goes.
    Gone,
}

/// What the store does after a controller call. `settled` carries a number
/// that changes with every settle, so a row applies each one once.
#[derive(Debug, Default, PartialEq)]
pub struct Step {
    /// Start this PATCH.
    pub patch: Option<Patch>,
    /// Arm a retry timer: (the failure it is for, delay in ms).
    pub retry_in: Option<(u64, u32)>,
    pub settled: Option<(u64, Settle)>,
    /// Put the plate on air now (a waiting Zobraziť, still current).
    pub show: bool,
    /// A waiting Zobraziť was dropped (the save failed, or the plate is gone).
    pub not_shown: bool,
    /// An answer left nothing of the plate: the list may be reloaded.
    pub idle: bool,
    /// Set by an answer: a PATCH of the plate is on its way after it (still
    /// out, or started now). Its answer decides, so a failure answered now
    /// is not reported ([`SaveOutcome::is_reported`]).
    pub on_its_way: bool,
}

/// The saves of every plate of one list.
#[derive(Default)]
pub struct SaveControl {
    saves: Saves<i64, Texts>,
    /// The waiting Zobraziť of each busy plate: its ticket.
    shows: HashMap<i64, u64>,
    /// Bumped by every show or hide this page asks for.
    show_gen: u64,
    /// The number of the newest settle.
    settles: u64,
}

impl SaveControl {
    /// Whether plate `id` has a save on its way, waiting, failed or a
    /// Zobraziť waiting.
    pub fn is_busy(&self, id: i64) -> bool {
        self.saves.is_busy(id)
    }

    /// The newest committed texts of a busy plate.
    pub fn desired(&self, id: i64) -> Option<Texts> {
        self.saves.newest(id).cloned()
    }

    /// Whether a save of plate `id` failed and its texts are not saved yet.
    pub fn is_unsaved(&self, id: i64) -> bool {
        self.saves.failures(id) > 0
    }

    /// The plates whose failed save waits for a retry.
    pub fn failed(&self) -> Vec<i64> {
        self.saves.waiting()
    }

    /// The page is being hidden or closed: every plate whose desired texts
    /// wait behind a PATCH on its way, and that no row on the page will
    /// commit urgently (`has_row` false: its row left the list, an editor
    /// output switch), sends them now beside it, as an urgent commit does.
    /// One step per plate sent.
    pub fn send_waiting(&mut self, has_row: impl Fn(i64) -> bool) -> Vec<(i64, Step)> {
        let sent = self.saves.send_beside(|id| !has_row(id));
        sent.into_iter()
            .map(|(id, step)| (id, self.step_of(id, step)))
            .collect()
    }

    /// The operator committed `texts` for plate `id`. `saved` = the texts
    /// the page last had from the server (what an idle plate compares
    /// with); `urgent` = the page is being hidden or closed.
    pub fn commit(&mut self, id: i64, texts: Texts, saved: Texts, urgent: bool) -> (Commit, Step) {
        let (commit, step) = self.saves.commit(id, texts, saved, urgent);
        let mut step = self.step_of(id, step);
        // No answer came, so there is nothing new to reload.
        step.idle = false;
        (commit, step)
    }

    /// The PATCH `token` of plate `id` came back with `outcome`; `held` =
    /// a row still holds the plate's typed text. A failure no row holds
    /// gives up, unless another PATCH of the plate is still on its way (a
    /// save sent beside it as the page hid): that one's answer decides.
    /// `None` = an answer for a save the controller has forgotten (its
    /// plate was deleted, or its failure gave up): nothing to report.
    pub fn finish(
        &mut self,
        id: i64,
        token: u64,
        outcome: SaveOutcome,
        held: bool,
    ) -> Option<Step> {
        let step = self.saves.finish(id, token, outcome, held)?;
        let mut step = self.step_of(id, step);
        if outcome == SaveOutcome::Saved && step.settled.is_none() {
            step.settled = self.settled_fields(id);
        }
        Some(step)
    }

    /// Send the failed save of plate `id` again (the network or the page is
    /// back, Zobraziť, its row left the list). Nothing when it did not fail
    /// or is on its way.
    pub fn retry(&mut self, id: i64) -> Step {
        let step = self.saves.go(id);
        self.step_of(id, step)
    }

    /// The retry timer armed for failure `epoch` of plate `id` ran out: a
    /// retry, unless a save, a commit or another failure came since.
    pub fn retry_due(&mut self, id: i64, epoch: u64) -> Step {
        let step = self.saves.woken(id, epoch);
        self.step_of(id, step)
    }

    /// Zobraziť on plate `id`: `true` = show it now (idle). A busy plate
    /// waits with a ticket (and a failed save goes again now).
    pub fn show(&mut self, id: i64) -> (bool, Step) {
        if !self.is_busy(id) {
            return (true, Step::default());
        }
        let ticket = self.note_show();
        self.shows.insert(id, ticket);
        (false, self.retry(id))
    }

    /// Forget plate `id`: its row left a list that no longer has it
    /// (deleted elsewhere). A later answer of its saves is dropped.
    pub fn drop_plate(&mut self, id: i64) {
        self.saves.forget(id);
        self.shows.remove(&id);
    }

    /// The page shows or hides a plate: a waiting Zobraziť is stale now.
    pub fn note_show(&mut self) -> u64 {
        self.show_gen += 1;
        self.show_gen
    }

    /// What a step of the general controller means for plate `id`.
    fn step_of(&mut self, id: i64, step: saves::Step<Texts>) -> Step {
        let is_dropped =
            step.waits_after_failure || matches!(step.end, Some(End::Gone | End::Lost));
        let ticket = (is_dropped || step.end.is_some())
            .then(|| self.shows.remove(&id))
            .flatten();
        let settle = match &step.end {
            Some(End::Stored(texts) | End::Refused(texts)) => Some(Settle::both(texts.clone())),
            Some(End::Gone) => Some(Settle::Gone),
            Some(End::Lost) | None => None,
        };
        Step {
            patch: step.send.map(|sent| Patch {
                token: sent.token,
                texts: sent.text,
            }),
            retry_in: step.wake_in,
            settled: settle.map(|settle| self.numbered(settle)),
            show: !is_dropped && ticket == Some(self.show_gen),
            not_shown: is_dropped && ticket.is_some(),
            idle: step.end.is_some(),
            on_its_way: step.on_its_way,
        }
    }

    fn numbered(&mut self, settle: Settle) -> (u64, Settle) {
        self.settles += 1;
        (self.settles, settle)
    }

    /// The fields of busy plate `id` whose text is final: the server has it,
    /// it is the newest one, and no save on its way carries another. None
    /// while the server's texts are unknown.
    fn settled_fields(&mut self, id: i64) -> Option<(u64, Settle)> {
        let (saves, newest) = (&self.saves, self.saves.newest(id)?);
        let on_server = saves.on_server(id)?;
        let is_final = |field: fn(&Texts) -> &String| {
            let text = field(on_server);
            let is_final =
                text == field(newest) && saves.in_flight(id).all(|sent| field(sent) == text);
            is_final.then(|| text.clone())
        };
        let (name, role) = (is_final(|texts| &texts.0), is_final(|texts| &texts.1));
        if name.is_none() && role.is_none() {
            return None;
        }
        Some(self.numbered(Settle::Fields { name, role }))
    }
}

impl Settle {
    /// Both texts are final.
    fn both((name, role): Texts) -> Self {
        Self::Fields {
            name: Some(name),
            role: Some(role),
        }
    }
}

#[cfg(test)]
mod tests;
