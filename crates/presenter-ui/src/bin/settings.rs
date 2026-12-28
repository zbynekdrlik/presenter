//! `/ui/settings` alone; the operator's program has the same page as a view.

use leptos::prelude::*;
use presenter_ui::pages::settings::SettingsPage;
use presenter_ui::start;
use presenter_ui::utils::window::current_pathname;

fn main() {
    start(Some(current_pathname), || view! { <SettingsPage /> });
}
