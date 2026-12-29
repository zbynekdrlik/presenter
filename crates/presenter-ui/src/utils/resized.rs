//! When an element of the page gets another size.

use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

/// `run` after each change of the element's size, until the caller's owner goes.
pub fn on_resize(element: &web_sys::Element, run: impl Fn() + 'static) {
    let told = Closure::<dyn Fn()>::new(run);
    let Ok(observer) = web_sys::ResizeObserver::new(told.as_ref().unchecked_ref()) else {
        return;
    };
    observer.observe(element);
    let kept = StoredValue::new_local((observer, told));
    on_cleanup(move || kept.with_value(|(observer, _)| observer.disconnect()));
}
