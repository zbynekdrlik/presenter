//! `/ui/operator`: the songs, the Bible, the timers, the nameplates, the AI and the settings.

use leptos::prelude::*;
use presenter_ui::pages::operator::OperatorPage;
use presenter_ui::start;
use presenter_ui::state::theme;
use presenter_ui::utils::window::current_pathname;

fn main() {
    theme::put_on();
    start(Some(current_pathname), || {
        // `/ui/operator/bible` opens the Bible.
        let address = current_pathname();
        let view = address.strip_prefix("/ui/operator/").unwrap_or_default();
        view! { <OperatorPage initial_view=view.to_string() /> }
    });
}
