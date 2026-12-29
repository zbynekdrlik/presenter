//! Scény, Menovky and Písma, the three areas of the editor (#829). One is shown,
//! and all three stay in the page: what is half typed in one is still there after
//! a look into another, so nothing has to be asked.

use leptos::prelude::*;

use super::remembered::{read_stored, write_stored};
use super::StreamEditorCtx;
use crate::components::icon::{icon, FACES, PLATE, SCENES};
use crate::utils::dom_attr::bool_attr;

/// Where this browser remembers the area.
const STORED_AREA: &str = "stream-editor-tab";

/// One area of the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    /// The scenes of the output, and the one that is open.
    Scenes,
    /// The nameplates of the output.
    Nameplates,
    /// The uploaded fonts of every output.
    Fonts,
}

impl Area {
    /// In the order of the bar.
    pub const ALL: [Area; 3] = [Area::Scenes, Area::Nameplates, Area::Fonts];

    /// As `?tab=`, the browser's memory and `data-tab` have it.
    pub fn id(self) -> &'static str {
        match self {
            Area::Scenes => "scenes",
            Area::Nameplates => "nameplates",
            Area::Fonts => "fonts",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Area::Scenes => "Scény",
            Area::Nameplates => "Menovky",
            Area::Fonts => "Písma",
        }
    }

    fn drawing(self) -> &'static str {
        match self {
            Area::Scenes => SCENES,
            Area::Nameplates => PLATE,
            Area::Fonts => FACES,
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|area| area.id() == id)
    }
}

/// A known `?tab=` goes before a known remembered one; without either, Scény.
fn resolve_area(url: Option<&str>, stored: Option<&str>) -> Area {
    url.and_then(Area::from_id)
        .or_else(|| stored.and_then(Area::from_id))
        .unwrap_or(Area::Scenes)
}

/// The area to open as the page is loaded.
pub fn initial_area() -> Area {
    let url = crate::utils::window::url_param("tab");
    let stored = read_stored(STORED_AREA);
    resolve_area(url.as_deref(), stored.as_deref())
}

impl StreamEditorCtx {
    pub fn select_area(self, area: Area) {
        self.area.set(area);
        write_stored(STORED_AREA, area.id());
    }
}

/// The names of the areas: in the bar of a computer, at the bottom of a phone
/// with a drawing over each.
#[component]
pub fn AreaKeys(ctx: StreamEditorCtx, #[prop(optional)] at_bottom: bool) -> impl IntoView {
    let key = move |area: Area| {
        let is_shown = move || ctx.area.get() == area;
        view! {
            <button
                type="button"
                data-role="stream-editor-tab"
                data-tab=area.id()
                data-active=move || bool_attr(is_shown())
                aria-current=move || is_shown().then_some("page")
                on:click=move |_| {
                    // Once more on a phone: from the open scene to the lists.
                    if at_bottom && ctx.area.get_untracked() == area {
                        ctx.leave_scene();
                    }
                    ctx.select_area(area);
                }
            >
                {at_bottom.then(|| icon(area.drawing()))}
                <span>{area.label()}</span>
            </button>
        }
    };
    let place = if at_bottom {
        "phone-tabs"
    } else {
        "bar-sections"
    };
    view! {
        <nav class=place data-role="stream-editor-tabs" aria-label="Časti editora">
            {Area::ALL.map(key).collect_view()}
        </nav>
    }
}

/// What belongs to one area.
#[component]
pub fn AreaPanel(
    ctx: StreamEditorCtx,
    area: Area,
    class: &'static str,
    children: Children,
) -> impl IntoView {
    view! {
        <section
            class=class
            data-role="stream-tab-panel"
            data-tab=area.id()
            data-active=move || bool_attr(ctx.area.get() == area)
            aria-label=area.label()
        >
            {children()}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_id_round_trips() {
        for t in Area::ALL {
            assert_eq!(Area::from_id(t.id()), Some(t));
        }
        assert_eq!(Area::from_id("menovky"), None);
        assert_eq!(Area::from_id(""), None);
    }

    #[test]
    fn the_url_wins_over_the_remembered_tab() {
        assert_eq!(resolve_area(Some("fonts"), Some("nameplates")), Area::Fonts);
    }

    #[test]
    fn the_remembered_area_is_used_without_a_url_param() {
        assert_eq!(resolve_area(None, Some("nameplates")), Area::Nameplates);
        // An unknown URL value falls through to the remembered tab.
        assert_eq!(resolve_area(Some("bogus"), Some("fonts")), Area::Fonts);
    }

    #[test]
    fn scenes_is_the_default() {
        assert_eq!(resolve_area(None, None), Area::Scenes);
        assert_eq!(resolve_area(Some("bogus"), Some("bogus")), Area::Scenes);
    }
}
