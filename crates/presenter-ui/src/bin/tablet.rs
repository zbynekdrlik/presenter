//! `/ui/tablet`: the preacher's verses, also on an iPad with iOS 12.

use leptos::prelude::*;
use presenter_ui::pages::tablet::TabletPage;
use presenter_ui::start;
use presenter_ui::utils::window::current_pathname;

fn main() {
    start(Some(current_pathname), || view! { <TabletPage /> });
}
