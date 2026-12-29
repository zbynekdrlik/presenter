//! `/ui/study`, and `/` at the study's own address (#1114).

use leptos::prelude::*;
use presenter_ui::pages::study::StudyPage;
use presenter_ui::start;
use presenter_ui::state::study::PATH;
use presenter_ui::state::theme;

fn main() {
    theme::put_on();
    // One name in the usage log, at both addresses.
    start(Some(|| PATH.to_string()), || view! { <StudyPage /> });
}
