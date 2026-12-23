//! Uploaded-web-font wiring for the stream OUTPUT and EDITOR pages (#778).
//!
//! - [`refresh_font_css`] reads the generated `/stream/fonts.css` into one
//!   `<style>` in `<head>` at runtime (not in `index.html`, so operator/stage
//!   pages never pay for it). The rules alone load nothing. The text is
//!   replaced only when it changed: new rules drop every face already loaded.
//! - [`OutputFonts`] loads the faces an output's definition uses (#1112), never
//!   every uploaded one: SNV has 396, its pages use 1 to 7. Until the first
//!   definition's faces are there (2 s at most) `ready` is false and the page
//!   keeps its text hidden, so a scene take never flashes a fallback font.
//!   `font-display: block` in the generated CSS is the native guard behind it.

use std::collections::BTreeSet;
use std::future::Future;

use futures_util::future::{join_all, select, Either};
use leptos::prelude::*;
use presenter_core::stream::TextStyle;
use presenter_core::StreamOutputDef;
use wasm_bindgen_futures::JsFuture;

/// Marker attribute of the one `<style>` with the generated rules.
const STYLE_ROLE: &str = "stream-fonts-css";
/// A slow or broken face never holds text (or a change) back longer than this.
const FONT_WAIT_MS: u32 = 2000;

/// Bring the generated `@font-face` rules up to date. True when they changed
/// (every loaded face is dropped with the old rules). A failed read keeps the
/// rules that are there.
pub async fn refresh_font_css() -> bool {
    let css = match crate::api::get_text("/stream/fonts.css").await {
        Ok(css) => css,
        Err(e) => {
            leptos::logging::warn!("stream fonts: stylesheet not read: {e}");
            return false;
        }
    };
    let doc = crate::utils::window::document();
    let existing = doc
        .query_selector(&format!("style[data-role='{STYLE_ROLE}']"))
        .ok()
        .flatten();
    if let Some(style) = existing {
        if style.text_content().as_deref() == Some(css.as_str()) {
            return false;
        }
        style.set_text_content(Some(&css));
        return true;
    }
    let (Ok(style), Some(head)) = (doc.create_element("style"), doc.head()) else {
        return false;
    };
    let _ = style.set_attribute("data-role", STYLE_ROLE);
    style.set_text_content(Some(&css));
    head.append_child(&style).is_ok()
}

/// The CSS font (`[italic ]<weight> 1em "<family>"`) `FontFaceSet.load` takes.
/// The browser picks the face as it does for the text itself, so a weight the
/// family has no face for loads the one it will really be drawn in. `italic`
/// is named (#830), or the upright face would be loaded instead. Quotes and
/// backslashes are stripped (upload already rejects them).
fn face_spec(style: &TextStyle) -> String {
    let family = style.font_family.replace(['"', '\\'], "");
    let italic = if style.italic == Some(true) {
        "italic "
    } else {
        ""
    };
    format!("{italic}{} 1em \"{family}\"", style.weight)
}

/// The faces the text of every scene of `def` uses, each once. Scenes that are
/// not on air count too: their faces must be there before a take.
fn used_faces(def: &StreamOutputDef) -> BTreeSet<String> {
    def.scenes
        .iter()
        .flat_map(|scene| &scene.elements)
        .flat_map(|element| element.props.text_styles())
        .map(face_spec)
        .collect()
}

/// The faces of one output page: which are loaded, and whether text may show.
#[derive(Clone, Copy)]
pub struct OutputFonts {
    /// False until the faces of the first definition are loaded.
    pub ready: RwSignal<bool>,
    loaded: StoredValue<BTreeSet<String>>,
}

impl OutputFonts {
    pub fn new() -> Self {
        Self {
            ready: RwSignal::new(false),
            loaded: StoredValue::new(BTreeSet::new()),
        }
    }

    /// Bring the `@font-face` rules up to date. Call it BEFORE the definition is
    /// read: a definition must be shown right after its read, or an activation
    /// that comes in between is undone.
    pub async fn refresh_rules(self) {
        if within_wait(refresh_font_css()).await == Some(true) {
            self.loaded.update_value(BTreeSet::clear);
        }
    }

    /// Load the faces `def` uses that are not loaded yet, for 2 s at most, then
    /// let the text show. False when there was nothing to load: it did not wait,
    /// and `def` is as fresh as it was.
    pub async fn load_for(self, def: &StreamOutputDef) -> bool {
        let used = used_faces(def);
        let missing: Vec<String> = self
            .loaded
            .with_value(|loaded| used.difference(loaded).cloned().collect());
        let waited = !missing.is_empty();
        if waited {
            within_wait(self.load(missing)).await;
        }
        self.ready.set(true);
        waited
    }

    async fn load(self, missing: Vec<String>) {
        let faces = crate::utils::window::document().fonts();
        let loads = missing
            .iter()
            .map(|spec| JsFuture::from(faces.load(spec)))
            .collect::<Vec<_>>();
        let results = join_all(loads).await;
        for (spec, result) in missing.into_iter().zip(results) {
            match result {
                Ok(_) => self.loaded.update_value(|loaded| {
                    loaded.insert(spec);
                }),
                Err(e) => leptos::logging::warn!("stream fonts: {spec} not loaded: {e:?}"),
            }
        }
    }
}

/// `work`'s answer, or `None` when it takes longer than [`FONT_WAIT_MS`].
async fn within_wait<T>(work: impl Future<Output = T>) -> Option<T> {
    let limit = Box::pin(gloo_timers::future::TimeoutFuture::new(FONT_WAIT_MS));
    match select(Box::pin(work), limit).await {
        Either::Left((answer, _)) => Some(answer),
        Either::Right(_) => {
            leptos::logging::warn!("stream fonts: no answer in {FONT_WAIT_MS} ms");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn style(family: &str, weight: u16, italic: bool) -> Value {
        json!({
            "fontFamily": family, "sizePct": 5.0, "color": "#ffffff", "weight": weight,
            "align": "center", "lineHeight": 1.2, "italic": italic,
        })
    }

    fn scene(id: i64, props: Vec<Value>) -> Value {
        let elements: Vec<Value> = props
            .into_iter()
            .enumerate()
            .map(|(i, props)| json!({ "id": id * 10 + i as i64, "zOrder": i, "props": props }))
            .collect();
        json!({
            "id": id, "name": "S", "kind": "base", "position": id, "isActive": id == 1,
            "elements": elements,
        })
    }

    #[test]
    fn an_output_uses_the_faces_of_all_its_scenes_each_once() {
        let frame = json!({ "xPct": 0.0, "yPct": 0.0, "wPct": 100.0, "hPct": 10.0 });
        let verse = json!({
            "kind": "verse", "show_secondary": true, "frame": frame,
            "text_style": style("Roboto", 700, false),
            "secondary_style": style("Roboto", 300, true),
            "reference_style": style("Roboto", 700, false),
        });
        let countdown = json!({
            "kind": "countdown", "timer_id": 1, "frame": frame,
            "style": style("Nexa", 850, false),
        });
        let fill = json!({ "kind": "color", "color": "#000000", "opacity": 1.0, "frame": frame });
        let def: StreamOutputDef = serde_json::from_value(json!({
            "id": 1, "slug": "stream", "name": "Strih", "defaultTransitionMs": 400,
            "activeSceneId": 1, "configRevision": 3,
            "scenes": [scene(1, vec![fill, verse]), scene(2, vec![countdown])],
        }))
        .expect("a definition");

        let used: Vec<String> = used_faces(&def).into_iter().collect();
        assert_eq!(
            used,
            [
                "700 1em \"Roboto\"",
                "850 1em \"Nexa\"",
                "italic 300 1em \"Roboto\"",
            ]
        );
    }

    #[test]
    fn a_family_name_cannot_break_out_of_the_font_text() {
        let style: TextStyle =
            serde_json::from_value(style("A\"b\\c", 400, false)).expect("a style");
        assert_eq!(face_spec(&style), "400 1em \"Abc\"");
    }
}
