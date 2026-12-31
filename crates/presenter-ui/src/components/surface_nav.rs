use leptos::prelude::*;

use crate::components::icon::{icon, OUTSIDE};

/// (data-target, label, href) of every other surface.
const TARGETS: [(&str, &str, &str); 6] = [
    ("Stage", "Pódium", "/stage"),
    ("Camera", "Kamera", "/ui/camera"),
    ("Tablet", "Tablet", "/ui/tablet"),
    ("Timer", "Časovač", "/stream/timer"),
    ("Stream", "Stream", "/ui/stream"),
    ("Study", "Študovanie Biblie", "/ui/study"),
];

/// Links that open the other surfaces in a new browser tab. On a desktop they
/// are the items of the header's Obrazovky menu (#875 H1); on a phone they sit
/// in the "Viac" sheet. Slovak labels in both (#875 H3); `data-target` stays
/// the English name.
#[component]
pub fn SurfaceNav() -> impl IntoView {
    view! {
        <nav data-role="surface-nav" aria-label="Otvoriť ďalšie obrazovky na novej karte">
            {TARGETS.into_iter().map(|(target, label, href)| view! {
                <a
                    class="ws-row"
                    data-role="surface-nav-link"
                    data-target=target
                    href=href
                    target="_blank"
                    rel="noopener"
                >
                    <span>{label}</span>
                    {icon(OUTSIDE)}
                </a>
            }).collect_view()}
        </nav>
    }
}
