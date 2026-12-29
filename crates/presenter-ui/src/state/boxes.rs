//! The boxes over the operator's page: a dialog, and a question or a name over
//! it. On a phone each has its entry in the history, so the phone's own Back
//! closes the topmost one and leaves the page under it as it is.
//!
//! A step back is not done when the browser is told of it. So nobody counts the
//! steps: whenever the number of the open boxes changes, and whenever the browser
//! has moved, [`Boxes::settle`] brings the entry to what is open.

use leptos::prelude::*;

use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;
use crate::state::page_history::{self, Over, Thing};

#[derive(Clone, Copy)]
pub struct Boxes {
    ctx: AppContext,
    op: OperatorState,
    /// The browser was told to go back and has not moved yet.
    is_going: StoredValue<bool>,
}

impl Boxes {
    pub fn install(ctx: AppContext, op: OperatorState) -> Self {
        let boxes = Self {
            ctx,
            op,
            is_going: StoredValue::new(false),
        };
        let open = Memo::new(move |_| boxes.open());
        // A page loaded again has no box, whatever its entry says.
        Effect::new(move |_| {
            open.get();
            boxes.settle();
        });
        // One dialog can take the place of another.
        Effect::new(move |was: Option<()>| {
            op.dialog.track();
            if was.is_some() {
                ctx.talk.shield.raise();
            }
        });
        boxes
    }

    fn open(self) -> u32 {
        u32::from(self.op.dialog.with(Option::is_some)) + self.ctx.talk.asked()
    }

    fn settle(self) {
        if self.is_going.get_value() {
            return;
        }
        let open = untrack(|| self.open());
        let said = page_history::here().boxes;
        if said > open {
            self.is_going.set_value(true);
            page_history::leave_boxes(said - open);
        } else if self.ctx.phone_shell.get_untracked() {
            for _ in said..open {
                page_history::lay(Thing::Box);
            }
        }
    }

    /// The tab is on an entry of its history that says `over`.
    pub fn went_to(self, over: Over) {
        let was_told = self.is_going.get_value();
        self.is_going.set_value(false);
        if !was_told {
            for _ in over.boxes..untrack(|| self.open()) {
                if !self.ctx.talk.take_back() {
                    self.op.dialog.set(None);
                }
            }
        }
        self.settle();
    }
}
