//! Files that are dragged into the page from the device.

use wasm_bindgen::{JsCast, JsValue};
use web_sys::{DragEvent, File, FileList, Node};

/// Not a text or a picture of the page itself.
pub fn brings_files(ev: &DragEvent) -> bool {
    let types = ev.data_transfer().map(|brought| brought.types());
    types.is_some_and(|types| types.includes(&JsValue::from_str("Files"), 0))
}

/// The pointer goes out of the place that listens, not only onto something in it.
pub fn leaves(ev: &DragEvent) -> bool {
    let place = ev
        .current_target()
        .and_then(|on| on.dyn_into::<Node>().ok());
    let to = ev
        .related_target()
        .and_then(|on| on.dyn_into::<Node>().ok());
    !place.is_some_and(|place| place.contains(to.as_ref()) && to.is_some())
}

pub fn dropped_files(ev: &DragEvent) -> Vec<File> {
    let files = ev.data_transfer().and_then(|brought| brought.files());
    files.map_or(Vec::new(), |files| all_of(&files))
}

pub fn all_of(files: &FileList) -> Vec<File> {
    (0..files.length()).filter_map(|nr| files.get(nr)).collect()
}
