//! An open sermon follows other devices (spec §7.6): `BibleSlidesChanged` of its
//! presentation reads it again; `Editor::apply` ignores anything older. The
//! line opens with the first sermon, and stays while the page lives.

use leptos::prelude::*;
use presenter_core::LiveEvent;

use super::sermon_state::{open_editor, send_again};
use super::Study;
use crate::live;

fn follow(s: Study, sermon: Option<&str>) {
    if let Some(e) = open_editor(s) {
        if sermon.is_none_or(|id| id.parse() == Ok(e.id())) {
            e.follow();
        }
    }
}

/// Once per page. A sermon's id is its presentation's. Each new line says that
/// the server is back: the texts that wait go out, and the sermon is read again,
/// for nobody told of a change while there was no line.
pub(super) fn listen_live(s: Study) {
    if s.live.with_untracked(Option::is_some) {
        return;
    }
    s.live.set(Some(0));
    s.owner.with_value(|owner| {
        owner.with(|| {
            let line = live::events("study", move |event| {
                if let LiveEvent::BibleSlidesChanged { presentation_id } = event {
                    follow(s, Some(&presentation_id));
                }
            });
            let connects = line.connects();
            Effect::new(move |previous: Option<u32>| {
                let connects = connects.get();
                s.live.set(Some(connects));
                if previous.is_some_and(|seen| seen != connects) {
                    send_again(s);
                    follow(s, None);
                }
                connects
            });
        });
    });
}
