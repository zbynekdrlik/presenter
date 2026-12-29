//! What lies over the editor on a phone: the open scene over the lists, a sheet
//! over both, a dialog over all. The phone's own Back closes them one by one
//! (`state::page_history`).

use leptos::prelude::*;

use super::areas::Area;
use super::StreamEditorCtx;
use crate::state::page_history::{self, Page, Thing};
use crate::utils::window::window;

impl StreamEditorCtx {
    /// A scene, or the picture of the stream, is there in place of the lists.
    pub fn scene_is_over(self) -> bool {
        self.selected_scene.get().is_some() || self.watches.get()
    }

    /// How many of the editor's own dialogs are open.
    fn own_dialogs(self) -> usize {
        let is_naming = self.output_form.naming.with(Option::is_some);
        usize::from(is_naming) + usize::from(self.picks_image.get())
    }
}

impl Page for StreamEditorCtx {
    /// Which output and which area are shown is only written into the address: a
    /// Back that went to another output would be a surprise.
    const SECTIONS_ARE_STEPS: bool = false;

    fn address(self) -> String {
        let area = self.area.get().id();
        self.output_slug
            .with(|output| format!("/ui/stream?output={output}&tab={area}"))
    }

    fn address_here() -> String {
        let at = window().location();
        let path = at.pathname().unwrap_or_default();
        path + &at.search().unwrap_or_default()
    }

    fn over(self) -> Vec<Thing> {
        let mut over = Vec::new();
        if !self.phone.get() {
            return over;
        }
        if self.area.get() == Area::Scenes && self.scene_is_over() {
            over.push(Thing::Scene);
        }
        if self.sheet.with(Option::is_some) {
            over.push(Thing::Sheet);
        }
        over.extend(std::iter::repeat_n(Thing::Box, self.boxes()));
        over
    }

    fn boxes(self) -> usize {
        self.own_dialogs() + self.talk.asked() as usize
    }

    fn go_to(self, _address: &str) {}

    fn close(self, thing: Thing) {
        match thing {
            // With values that nobody saved it asks first, and stays until the
            // answer.
            Thing::Scene => self.leave_scene(),
            Thing::Sheet => self.sheet.set(None),
            Thing::Box if self.talk.take_back() => {}
            Thing::Box => {
                self.output_form.close();
                self.picks_image.set(false);
            }
            Thing::Song | Thing::Prepared => {}
        }
    }

    /// Which scene was open nobody remembers after the page is loaded again.
    fn open(self, _thing: Thing) {}
}

pub fn install(ctx: StreamEditorCtx) {
    page_history::follow(ctx, ctx.talk.shield);
    // A sheet of the phone is a menu on a computer: it does not come back when the
    // window is narrow again.
    Effect::new(move |_| {
        if !ctx.phone.get() && ctx.sheet.with_untracked(Option::is_some) {
            ctx.sheet.set(None);
        }
    });
}
