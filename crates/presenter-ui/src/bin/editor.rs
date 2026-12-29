//! `/ui/stream`: where the stream's graphics are made.

use leptos::prelude::*;
use presenter_ui::pages::stream_editor::StreamEditorPage;
use presenter_ui::start;
use presenter_ui::state::theme;
use presenter_ui::utils::window::current_pathname;

fn main() {
    theme::put_on();
    start(Some(current_pathname), || view! { <StreamEditorPage /> });
}
