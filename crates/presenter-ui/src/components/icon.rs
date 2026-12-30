//! The pictures on the keys of every page: one line each, drawn with the colour
//! of the words beside them (`.icon` in `frame.css`; `ws-button`, `ws-row` and
//! `ws-field` have a size of their own).

use crate::state::section::Section;
use leptos::prelude::*;

pub const CARET: &str = "M6 9l6 6 6-6";
pub const SEARCH: &str = "M4.5 11a6.5 6.5 0 1 0 13 0a6.5 6.5 0 1 0-13 0M16 16l4 4";
pub const PLUS: &str = "M6 12h12M12 6v12";
pub const MINUS: &str = "M6 12h12";
pub const CROSS: &str = "M7 7l10 10M17 7L7 17";
/// In the list on the left; filled when it is (`.star` in `dialogs.css`).
pub const STAR: &str = "M12 4.5l2.3 4.8 5.2.7-3.8 3.6 1 5.2-4.7-2.6-4.7 2.6 1-5.2L4.5 10l5.2-.7z";
pub const BACK: &str = "M15 5l-7 7 7 7";
pub const FORWARD: &str = "M9 5l7 7-7 7";
pub const MORE: &str = "M4 7h16M4 12h16M4 17h16";
pub const DOTS: &str = "M4 12a1 1 0 1 0 2 0a1 1 0 1 0-2 0M11 12a1 1 0 1 0 2 0a1 1 0 1 0-2 0M18 12a1 1 0 1 0 2 0a1 1 0 1 0-2 0";
pub const DOTS_DOWN: &str = "M11 5a1 1 0 1 0 2 0a1 1 0 1 0-2 0M11 12a1 1 0 1 0 2 0a1 1 0 1 0-2 0M11 19a1 1 0 1 0 2 0a1 1 0 1 0-2 0";
pub const PENCIL: &str = "M5 19h4L19 9l-4-4L5 15zM13 7l4 4";
pub const BIN: &str = "M5 7h14M10 7V5h4v2M7 7l1 12h8l1-12";
pub const TWO: &str = "M9 9h10v10H9zM5 15V5h10";
pub const HANDLE: &str = "M8 6a1 1 0 1 0 2 0a1 1 0 1 0-2 0M14 6a1 1 0 1 0 2 0a1 1 0 1 0-2 0M8 12a1 1 0 1 0 2 0a1 1 0 1 0-2 0M14 12a1 1 0 1 0 2 0a1 1 0 1 0-2 0M8 18a1 1 0 1 0 2 0a1 1 0 1 0-2 0M14 18a1 1 0 1 0 2 0a1 1 0 1 0-2 0";
/// A line that is too long.
pub const LONG: &str = "M3 12h18M7 8l-4 4 4 4M17 8l4 4-4 4";
pub const SCREEN: &str = "M4 5h16v11H4zM9 20h6";
pub const OUTSIDE: &str = "M8 6h10v10M18 6L6 18";
pub const SETTINGS: &str = "M4 7h9M17 7h3M4 17h3M11 17h9M13 7a2 2 0 1 0 4 0a2 2 0 1 0-4 0M7 17a2 2 0 1 0 4 0a2 2 0 1 0-4 0";
pub const UP: &str = "M12 19V5M6 11l6-6 6 6";
pub const DOWN: &str = "M12 5v14M6 13l6 6 6-6";
pub const PAUSE: &str = "M9 5v14M15 5v14";
pub const STOP: &str = "M7 7h10v10H7z";
pub const PLAY: &str = "M8 5l11 7-11 7z";
pub const PICTURE: &str = "M3 5h18v14H3zM3 16l5-5 5 5 3-3 5 4";
pub const COLOUR: &str = "M4 4h16v16H4z";
pub const LEFT: &str = "M4 6h16M4 12h10M4 18h13";
pub const MIDDLE: &str = "M4 6h16M7 12h10M5 18h14";
pub const RIGHT: &str = "M4 6h16M10 12h10M7 18h13";
/// The areas of the stream's editor.
pub const SCENES: &str = "M3 5h18v12H3zM8 21h8";
pub const FACES: &str = "M5 19l6-14 6 14M7.5 14h7";
pub const SONGS: &str =
    "M9 18V6l10-2v12M4 18a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0M14 16a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0";
pub const BOOK: &str =
    "M12 6c-2-1.6-5-2-8-2v14c3 0 6 .4 8 2 2-1.6 5-2 8-2V4c-3 0-6 .4-8 2zM12 6v14";
/// The study: saved places, all the screen, what the signs mean, once more, the older text.
pub const MARK: &str = "M6.5 4h11v16L12 15.8 6.5 20z";
pub const WHOLE: &str = "M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5";
pub const ABOUT: &str = "M4 12a8 8 0 1 0 16 0a8 8 0 1 0-16 0M12 11v5M12 8v.1";
pub const AGAIN: &str = "M19 12a7 7 0 1 1-2.2-5.1M19 4v4h-4";
pub const UNDO: &str = "M5 12a7 7 0 1 0 2.2-5.1M5 4v4h4";
/// Two texts beside each other.
pub const BESIDE: &str = "M4 5h7v14H4zM13 5h7v14h-7z";
/// Other places that say it.
pub const LINKS: &str = "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1";
pub const CLOCK: &str = "M4.5 13a7.5 7.5 0 1 0 15 0a7.5 7.5 0 1 0-15 0M12 9v4l2.5 2M10 3h4";
const TALK: &str = "M4 5h16v11H11l-4 4v-4H4z";
pub const PLATE: &str = "M4 7h16v10H4zM8 11h5M8 14h8";

/// The picture of a section.
pub fn of_section(section: Section) -> &'static str {
    match section {
        Section::Songs => SONGS,
        Section::Bible => BOOK,
        Section::Timers => CLOCK,
        Section::Assistant => TALK,
        Section::Nameplates => PLATE,
        Section::Settings => SETTINGS,
    }
}

pub fn icon(line: &'static str) -> impl IntoView {
    view! {
        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
            <path d=line />
        </svg>
    }
}
