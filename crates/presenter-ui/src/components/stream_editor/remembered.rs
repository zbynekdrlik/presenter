//! What this browser remembers of the editor: the last output and the last area.
//! The address says both too (`?output=`, `?tab=`) and goes first.

fn local_storage() -> Option<web_sys::Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
}

/// `None` also when it is empty or the browser keeps nothing.
pub(super) fn read_stored(key: &str) -> Option<String> {
    let stored = local_storage()?.get_item(key).ok().flatten();
    stored.filter(|value| !value.is_empty())
}

pub(super) fn write_stored(key: &str, value: &str) {
    if let Some(storage) = local_storage() {
        let _ = storage.set_item(key, value);
    }
}
