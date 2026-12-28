use leptos::prelude::*;

use crate::components::stage::camera_crew::CameraCrew;
use crate::live::display;
use crate::state::on_now::CAMERA_CREW;
use crate::state::stage::StageContext;
use crate::utils::window::set_global;

/// The camera crew's page. It keeps its own layout whatever the displays have,
/// and always shows the song on the stage.
#[component]
pub fn CameraPage() -> impl IntoView {
    if let Some(body) = crate::utils::window::document_body() {
        let _ = body.set_attribute("class", "stage");
        let _ = body.set_attribute("data-layout-code", CAMERA_CREW);
    }
    set_global("__presenterStageLayout", CAMERA_CREW);

    let ctx = StageContext::of_the_camera_crew();
    provide_context(ctx.clone());
    let on_now = ctx.on_now;
    provide_context(display::open(
        ctx.client_id,
        || CAMERA_CREW.to_string(),
        move |event| on_now.take(&event),
    ));

    view! { <CameraCrew /> }
}
