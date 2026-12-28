//! What is only looked at: the stage displays, the stream's graphics in OBS and
//! the camera crew's page.

use leptos::prelude::*;
use presenter_ui::pages::camera::CameraPage;
use presenter_ui::pages::stage::StagePage;
use presenter_ui::pages::stream_output::StreamOutputPage;
use presenter_ui::utils::window::current_pathname;
use presenter_ui::{not_found, start};

fn main() {
    start(Some(current_pathname), || {
        let address = current_pathname();
        match address.as_str() {
            "/stage" => view! { <StagePage /> }.into_any(),
            "/ui/camera" => view! { <CameraPage /> }.into_any(),
            other => match other.strip_prefix("/stream/") {
                Some(slug) => view! { <StreamOutputPage slug=slug.to_string() /> }.into_any(),
                None => not_found(),
            },
        }
    });
}
